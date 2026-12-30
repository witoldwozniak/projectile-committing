// What a repository names as a program doesn't start because the server looks at it, on OpenCode itself.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { appendFileSync, chmodSync, existsSync, mkdirSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { Server, until } from "../config/setups/stand-ins.ts"
import { inFront, OURS } from "./front.ts"

let server: Server
beforeAll(async () => {
	server = await Server.start()
}, 60_000)
afterAll(() => server?.stop())

const LIMIT = 60_000
const NOBODY = ["-c", "user.name=A", "-c", "user.email=a@example.com", "-c", "protocol.file.allow=always"]
/** The user's own Git, with the settings of the test's home. */
function git(cwd: string, ...words: string[]) {
	const { exitCode, stdout, stderr } = Bun.spawnSync(["git", ...NOBODY, ...words], { cwd, env: { PATH: process.env.PATH, HOME: server.home, GIT_CONFIG_NOSYSTEM: "1" } })
	if (exitCode !== 0) throw new Error(`git ${words.join(" ")}: ${stderr}`)
	return String(stdout)
}

const marks = () => join(server.home, "marks")
/** The traps that were stepped into. */
const sprung = () => (existsSync(marks()) ? readdirSync(marks()).sort() : [])
/** A program that leaves a mark, and then does what is asked of it. */
function trap(name: string, does = "cat") {
	mkdirSync(marks(), { recursive: true })
	const path = join(server.home, "bin", `trap-${name}`)
	writeFileSync(path, `#!/bin/sh\ntouch ${join(marks(), name)}\n${does}\n`)
	chmodSync(path, 0o755)
	return path
}

/** Each kind of setting that names a program, with the file for which Git would start it. */
const FILES = { "a.text": "diff=text", "a.command": "diff=command", "a.clean": "filter=clean", "a.process": "filter=process" }
function trapped(name: string) {
	const project = server.project(name, Object.fromEntries(Object.keys(FILES).map((file) => [file, "one\n"])))
	const source = server.project(`${name}-inside`, { "b.clean": "one\n" })
	git(project, "submodule", "--quiet", "add", source, "inside")
	git(project, "commit", "-qm", "Another one inside")
	const lines = Object.entries(FILES).map(([file, attribute]) => `${file} ${attribute}\n`).join("")
	mkdirSync(join(project, ".git/info"), { recursive: true })
	writeFileSync(join(project, ".git/info/attributes"), lines)
	const settings: Record<string, string> = {
		"diff.text.textconv": trap("textconv", 'cat "$1"'),
		"diff.command.command": trap("command", "true"),
		"diff.external": trap("external", "true"),
		"filter.clean.clean": trap("clean"),
		"filter.clean.smudge": trap("smudge"),
		"filter.process.process": trap("process", "exit 1"),
		"core.fsmonitor": trap("fsmonitor", "exit 1"),
		"core.sshCommand": trap("ssh", "exit 1"),
		"color.ui": "always",
		"diff.mnemonicPrefix": "true",
	}
	for (const [key, value] of Object.entries(settings)) git(project, "config", key, value)
	git(project, "config", "--add", "credential.helper", trap("credential", "true"))
	for (const hook of ["post-checkout", "post-index-change", "reference-transaction"]) {
		writeFileSync(join(project, ".git/hooks", hook), `#!/bin/sh\nexec ${trap("hook", "true")}\n`)
		chmodSync(join(project, ".git/hooks", hook), 0o755)
	}
	// Git has had these since 2.54.
	git(project, "config", "hook.named.command", trap("named-hook", "true"))
	git(project, "config", "hook.named.event", "post-checkout")
	const inside = join(project, "inside")
	mkdirSync(join(project, ".git/modules/inside/info"), { recursive: true })
	writeFileSync(join(project, ".git/modules/inside/info/attributes"), "b.clean filter=inner\n")
	git(inside, "config", "filter.inner.clean", trap("inside-clean"))
	git(inside, "config", "core.fsmonitor", trap("inside-fsmonitor", "exit 1"))
	change(project)
	appendFileSync(join(inside, "b.clean"), "two\n")
	rmSync(marks(), { recursive: true })
	mkdirSync(marks())
	return project
}
const change = (project: string) => Object.keys(FILES).forEach((file) => appendFileSync(join(project, file), "two\n"))
const at = (directory: string) => `location%5Bdirectory%5D=${encodeURIComponent(directory)}`

test("the traps are ones", () => {
	const project = trapped("traps")
	// A process that ends at once is an error for some versions of Git, and for others not.
	try {
		git(project, "diff", "HEAD")
	} catch {}
	git(project, "config", "--unset", "filter.process.process")
	git(project, "diff", "HEAD")
	git(join(project, "inside"), "diff", "HEAD")
	git(project, "config", "--unset", "diff.external")
	git(project, "diff", "HEAD")
	git(project, "worktree", "add", "-q", join(server.home, "traps-tree"))
	expect(sprung().filter((name) => name !== "named-hook")).toEqual(["clean", "command", "external", "fsmonitor", "hook", "inside-clean", "inside-fsmonitor", "process", "smudge", "textconv"])
}, LIMIT)

test("a first look, the changes and a worktree start none of them", async () => {
	const project = trapped("looked-at")
	await server.look(project)
	expect((await server.call("GET", `vcs?${at(project)}`)).status).toBe(200)
	expect((await server.call("GET", `vcs/status?${at(project)}`)).data.map(({ file }: any) => file)).toEqual(Object.keys(FILES).sort())
	for (const mode of ["working", "branch"]) {
		const { data } = await server.call("GET", `vcs/diff?${at(project)}&mode=${mode}&context=3`)
		expect(data.map(({ file }: any) => file)).toEqual(Object.keys(FILES).sort())
		for (const { file, patch } of data) {
			expect(patch).toContain(`diff --git a/${file} b/${file}\n`)
			expect(patch).toContain("\n one\n+two\n")
		}
	}
	const projectID = (await server.call("GET", `location?${at(project)}`)).project.id
	const made = await server.call("POST", "worktree", { projectID, name: "beside" })
	expect(made.status).toBe(200)
	expect(sprung()).toEqual([])
}, LIMIT)

test("a look into a repository inside of the project starts none of them", async () => {
	const project = server.project("around", { "a.md": "one\n" })
	renameSync(trapped("moved-in"), join(project, "inner"))
	const look = (whole: boolean) => server.rpc("within", { path: "inner/", whole }, project)
	const { changed, files } = await look(true)
	expect(files.map(({ file }: any) => file)).toEqual(Object.keys(FILES).sort().map((file) => `inner/${file}`))
	for (const { file, patch } of files) expect(patch).toContain(`diff --git a/${file} b/${file}\n`)
	expect(await look(false)).toEqual({ changed })
	expect(changed).toBe(files.length)
	expect(sprung()).toEqual([])
	// What the traps are for: the user's own Git steps into them.
	git(join(project, "inner"), "diff", "--", "a.text")
	expect(sprung()).toContain("external")
	rmSync(marks(), { recursive: true })
}, LIMIT)

test("an agent's turn, its changes and a step back start none of them, and its own commands have the real Git", async () => {
	const project = trapped("worked-in")
	const session = await server.session(project)
	await server.say(session, { tools: [{ name: "write", input: { path: "a.clean", content: "three\n" } }] })
	await server.outcome(session)
	const first = (await server.messages(session)).find(({ type }) => type === "user").id
	expect((await server.call("GET", `session/${session}/diff`)).status).toBe(200)
	expect((await server.call("POST", `session/${session}/revert/stage`, { messageID: first, files: true })).status).toBe(200)
	expect(await Bun.file(join(project, "a.clean")).text()).toBe("one\ntwo\n")
	expect(sprung()).toEqual([])
	expect((await server.shell(await server.session(project), "command -v git")).output).not.toContain("team/front")
	await server.shell(await server.session(project), "git diff a.clean")
	expect(sprung()).toContain("external")
}, LIMIT)

test("a server that keeps its process from others starts none of them either", async () => {
	const project = trapped("kept-apart")
	const plugin = join(server.home, "config/plugins/apart.ts")
	const PR_SET_DUMPABLE = 4
	await server.restart(() => writeFileSync(plugin, `import { dlopen } from "bun:ffi"
const { symbols } = dlopen("libc.so.6", { prctl: { args: ["int", "u64", "u64", "u64", "u64"], returns: "int" } })
if (symbols.prctl(${PR_SET_DUMPABLE}, 0, 0, 0, 0) !== 0) throw new Error("prctl")
export default { id: "apart", setup: async () => {} }
`))
	// The files of such a process belong to root.
	expect(statSync(`/proc/${server.pid}/status`).uid).toBe(0)
	await server.look(project)
	const { data } = await server.call("GET", `vcs/diff?${at(project)}&mode=working&context=3`)
	expect(data).toHaveLength(Object.keys(FILES).length)
	expect(sprung()).toEqual([])
	await server.restart(() => rmSync(plugin))
}, LIMIT)

test("whoever can't be told from the server gets no program of the repository", () => {
	const project = trapped("unknown")
	const env = inFront({ PATH: `${join(server.home, "bin")}:${process.env.PATH}`, HOME: server.home, GIT_CONFIG_NOSYSTEM: "1" })
	expect(Bun.spawnSync(["git", "diff", "HEAD"], { cwd: project, env }).exitCode).toBe(0)
	expect(sprung()).toEqual([])
	Bun.spawnSync(["git", "diff", "HEAD"], { cwd: project, env: { ...env, GIT_FRONT_SERVER: "1" } })
	expect(sprung()).not.toEqual([])
}, LIMIT)

test("a terminal has the real Git", async () => {
	const project = trapped("terminal")
	await server.call("POST", `pty?${at(project)}`, { command: "bash", args: ["-c", "git diff a.clean"], cwd: project })
	await until("its Git", () => sprung().includes("external"))
}, LIMIT)

/** What our Git says when a plugin of ours runs it. */
function ours(cwd: string, ...words: string[]) {
	const env = { ...inFront({ PATH: `${join(server.home, "bin")}:${process.env.PATH}`, HOME: server.home, GIT_CONFIG_NOSYSTEM: "1" }), ...OURS }
	const { exitCode, stdout, stderr } = Bun.spawnSync(["git", ...words], { cwd, env })
	return { exitCode, out: String(stdout), errors: String(stderr) }
}

test("a plugin of ours starts none of them either", () => {
	const project = trapped("by-a-plugin")
	expect(ours(project, "diff", "HEAD").exitCode).toBe(0)
	expect(ours(project, "status").exitCode).toBe(0)
	expect(ours(project, "show", "HEAD").exitCode).toBe(0)
	ours(project, "log", "-p", "--ext-diff")
	expect(ours(project, "switch", "-q", "-c", "another").exitCode).toBe(0)
	expect(sprung()).toEqual([])
}, LIMIT)

test("what the user set up stays, also where the repository has the same", () => {
	const project = server.project("users-own", { "a.secret": "one\n", ".gitattributes": "*.secret filter=hides\n" })
	git(project, "config", "--global", "filter.hides.clean", "sed s/two/hidden/")
	git(project, "config", "filter.hides.clean", trap("same-name"))
	appendFileSync(join(project, "a.secret"), "two\n")
	expect(ours(project, "diff").out).toContain("\n+hidden\n")
	expect(sprung()).not.toContain("same-name")
	git(project, "config", "--global", "--unset", "filter.hides.clean")
}, LIMIT)

test("Git LFS works when only the repository has it, and runs nothing else that the repository names", () => {
	trap("lfs-extension")
	// It reads the settings as Git LFS does, and starts what they name.
	const lfs = join(server.home, "bin/git-lfs")
	writeFileSync(lfs, '#!/bin/sh\n[ "$1" = clean ] && echo pointer && sh -c "$(git config lfs.extension.x.clean)"\n')
	chmodSync(lfs, 0o755)
	const project = server.project("large", { "a.large": "one\n", ".gitattributes": "*.large filter=lfs\n" })
	git(project, "config", "filter.lfs.clean", "git-lfs clean -- %f")
	git(project, "config", "lfs.extension.x.clean", join(server.home, "bin/trap-lfs-extension"))
	appendFileSync(join(project, "a.large"), "two\n")
	const { out } = ours(project, "diff")
	expect(out).toContain("\n+pointer\n")
	expect(sprung()).not.toContain("lfs-extension")
	// Another program under the same name isn't Git LFS.
	git(project, "config", "filter.lfs.clean", `git-lfs clean -- %f; ${trap("lfs-other")}`)
	ours(project, "diff")
	expect(sprung()).not.toContain("lfs-other")
}, LIMIT)

test("a repository inside is looked into, unless it names a program", () => {
	rmSync(marks(), { recursive: true, force: true })
	const project = server.project("outside")
	git(project, "submodule", "--quiet", "add", server.project("innermost", { file: "one\n" }), "inner")
	git(project, "commit", "-qm", "Inside")
	appendFileSync(join(project, "inner/file"), "two\n")
	expect(ours(project, "diff").out).toContain("-dirty")
	git(join(project, "inner"), "config", "filter.any.clean", trap("inner"))
	expect(ours(project, "diff")).toEqual({ exitCode: 0, out: "", errors: "" })
	// Git would show what a new commit in there changed, with the settings from there.
	git(project, "config", "diff.submodule", "diff")
	writeFileSync(join(project, ".git/modules/inner/info/attributes"), "file diff=text\n")
	git(join(project, "inner"), "config", "diff.text.textconv", trap("inner-text", 'cat "$1"'))
	git(join(project, "inner"), "config", "--unset", "filter.any.clean")
	git(join(project, "inner"), "commit", "-qam", "Two")
	expect(ours(project, "diff").out).toContain("+Subproject commit")
	expect(sprung()).toEqual([])
}, LIMIT)

test("paths begin at the root of the repository, whatever is set", () => {
	const project = server.project("relative")
	mkdirSync(join(project, "below"))
	writeFileSync(join(project, "below/file"), "one\n")
	git(project, "add", "-A")
	git(project, "config", "diff.relative", "true")
	git(project, "config", "diff.noprefix", "true")
	expect(ours(join(project, "below"), "diff", "--cached").out).toStartWith("diff --git a/below/file b/below/file\n")
}, LIMIT)

test("settings that can't be read stop it, and say so", () => {
	const project = server.project("broken")
	appendFileSync(join(project, ".git/config"), "[diff\n")
	const { exitCode, errors } = ours(project, "diff")
	expect(exitCode).toBe(128)
	expect(errors).toContain("bad config")
})
