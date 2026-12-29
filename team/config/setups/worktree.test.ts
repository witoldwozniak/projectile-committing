// Several worktrees of one repository at the same moment, also by several programs.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { alone, LOCK } from "./turns.ts"
import { worktrees } from "./worktree.ts"

let home: string
let repository: string
const git = (cwd: string, ...words: string[]) => {
	const { exitCode, stdout, stderr } = Bun.spawnSync(["git", "-c", "user.name=Test", "-c", "user.email=test@example.com", ...words], { cwd })
	if (exitCode !== 0) throw new Error(String(stderr))
	return String(stdout).trim()
}
const trees = worktrees({ commands: () => [], run: async () => Promise.reject(new Error("There is none.")) })
const never = { signal: new AbortController().signal } as any
const make = (name: string) => trees.create({ sourceDirectory: repository, directory: join(home, name) } as any, never)
beforeAll(() => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-trees-")))
	repository = join(home, "repository")
	mkdirSync(repository)
	git(repository, "init", "-q")
	writeFileSync(join(repository, "file"), "x")
	git(repository, "add", "-A")
	git(repository, "commit", "-qm", "Begin")
})
afterAll(() => rmSync(home, { recursive: true, force: true }))

/** What another `git worktree add` leaves for a moment before it is through. */
function half(name: string) {
	const entry = join(repository, ".git/worktrees", name)
	mkdirSync(entry, { recursive: true })
	writeFileSync(join(entry, "locked"), "initializing")
	writeFileSync(join(entry, "gitdir"), join(home, name, ".git"))
	writeFileSync(join(entry, "commondir"), "")
	return entry
}

test("many are made and removed at once", async () => {
	const names = Array.from({ length: 24 }, (_, at) => `many${at}`)
	expect((await Promise.all(names.map(make))).map(({ directory }: any) => directory)).toEqual(names.map((name) => join(home, name)))
	await Promise.all([...names.map((name) => trees.remove({ directory: join(home, name), force: false } as any, never)), ...names.map((name) => make(`${name}again`))])
	expect(git(repository, "worktree", "list", "--porcelain").match(/^worktree /gm)).toHaveLength(names.length + 1)
}, 60_000)

test("one waits for another program that makes one", async () => {
	const other = Bun.spawn(["flock", join(repository, ".git", LOCK), "sh", "-c", "echo; sleep 1"], { stdout: "pipe" })
	await other.stdout.getReader().read()
	const begun = Date.now()
	await make("waits")
	expect(Date.now() - begun).toBeGreaterThan(700)
	// When that one is killed, nobody waits for ever.
	const killed = Bun.spawn(["flock", join(repository, ".git", LOCK), "sleep", "60"], { detached: true })
	await Bun.sleep(200)
	setTimeout(() => process.kill(-killed.pid, "SIGKILL"), 300)
	await make("after a kill")
}, 20_000)

test("one that somebody else has half made is waited for, and named when it stays like that", async () => {
	const entry = half("half")
	// Git itself can't do it then. Otherwise this shows nothing.
	expect(() => git(repository, "worktree", "add", "--detach", join(home, "fails"))).toThrow("commondir")
	setTimeout(() => rmSync(entry, { recursive: true }), 400)
	const [, listed] = await Promise.all([make("beside the half one"), trees.list(repository as any, never)])
	expect(listed[0]).toEqual({ directory: repository, type: "root" } as any)
	expect(existsSync(join(home, "beside the half one/file"))).toBe(true)
	const stays = half("stays")
	const failed = await Promise.resolve(make("never")).catch((problem) => problem as Error)
	expect(String(failed)).toContain(stays.slice(repository.length + 1))
	expect(String(failed)).toContain("git worktree prune")
	expect(existsSync(join(home, "never"))).toBe(false)
	rmSync(stays, { recursive: true })
	await make("never")
}, 20_000)

test("a branch is made and removed beside a half made one too", async () => {
	const { directory } = (await make("branches")) as { directory: string }
	const options = { cwd: directory, env: { ...process.env, LC_ALL: "pl_PL.UTF-8" } }
	for (const words of [["switch", "--quiet", "-C", "one"], ["switch", "--quiet", "--detach"], ["branch", "-D", "one"], ["fetch", "--quiet", "."]]) {
		const entry = half("passing")
		const timer = setTimeout(() => rmSync(entry, { recursive: true }), 300)
		expect([words, (await alone(words, options)).exit]).toEqual([words, 0])
		// Not every version of Git minds it in each of these.
		clearTimeout(timer)
		rmSync(entry, { recursive: true, force: true })
	}
	// Other faults are said at once, and by Git.
	const begun = Date.now()
	expect((await alone(["branch", "-D", "none"], options)).errors).toContain("none")
	expect(Date.now() - begun).toBeLessThan(1000)
	expect((await alone(["branch"], { ...options, cwd: home })).errors).toContain("fatal")
}, 20_000)

test("without the program for the lock nothing is made, and it says so", async () => {
	const answer = await alone(["worktree", "add", "--detach", join(home, "unlocked")], { cwd: repository, env: { ...process.env, PATH: join(home, "nothing") } })
	expect(answer.exit).toBeUndefined()
	expect(answer.errors).toContain("`flock` isn't there")
	expect(existsSync(join(home, "unlocked"))).toBe(false)
})

test("what a hook leaves running keeps nobody from their turn", async () => {
	const [hook, pid] = [join(repository, ".git/hooks/post-checkout"), join(home, "pid")]
	mkdirSync(join(repository, ".git/hooks"), { recursive: true })
	writeFileSync(hook, `#!/bin/sh\nsleep 60 >/dev/null 2>&1 </dev/null &\necho $! >> ${pid}\n`)
	chmodSync(hook, 0o755)
	try {
		const begun = Date.now()
		await make("hooked")
		await make("hooked too")
		await trees.remove({ directory: join(home, "hooked"), force: true } as any, never)
		expect(Date.now() - begun).toBeLessThan(5000)
		// They do run on. Otherwise this shows nothing.
		for (const one of readFileSync(pid, "utf8").trim().split("\n")) expect(existsSync(`/proc/${one}`)).toBe(true)
	} finally {
		rmSync(hook)
		for (const one of readFileSync(pid, "utf8").trim().split("\n")) process.kill(Number(one))
	}
}, 20_000)

test("whoever waits too long says for what", async () => {
	const lock = join(repository, ".git", LOCK)
	const other = Bun.spawn(["flock", lock, "sh", "-c", "echo; exec sleep 60"], { stdout: "pipe", detached: true })
	await other.stdout.getReader().read()
	const options = { cwd: repository, env: process.env }
	try {
		for (const answer of [await alone(["worktree", "add", "--detach", join(home, "late")], options, 1), await alone(["worktree", "add", "--detach", join(home, "late")], { ...options, limit: 500 })]) {
			expect(answer.exit).not.toBe(0)
			expect(answer.errors).toContain(lock)
		}
		expect(existsSync(join(home, "late"))).toBe(false)
	} finally {
		process.kill(-other.pid, "SIGKILL")
	}
}, 20_000)

test("when only the lock's own program is killed, others still get theirs", async () => {
	const hook = join(repository, ".git/hooks/post-checkout")
	writeFileSync(hook, "#!/bin/sh\nsleep 1\n")
	chmodSync(hook, 0o755)
	try {
		const first = alone(["worktree", "add", "--detach", join(home, "orphan")], { cwd: repository, env: process.env })
		const holds = () => readdirSync("/proc").find((pid) => /^\d+$/.test(pid) && existsSync(`/proc/${pid}/cmdline`) && readFileSync(`/proc/${pid}/cmdline`, "utf8").startsWith("flock\0") && readFileSync(`/proc/${pid}/cmdline`, "utf8").includes(join(home, "orphan")))
		for (let tries = 0; !existsSync(join(home, "orphan/.git")) && tries < 100; tries++) await Bun.sleep(20)
		process.kill(Number(holds()), "SIGKILL")
		await make("beside the orphan")
		// Nobody knows how that one ended, so it doesn't count as made.
		expect((await first).exit).not.toBe(0)
		expect(git(repository, "worktree", "list")).toContain("beside the orphan")
	} finally {
		rmSync(hook)
	}
}, 20_000)
