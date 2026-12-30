import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { NotWithin, within } from "./within.ts"

let home: string
let project: string
beforeAll(() => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-within-")))
	project = join(home, "lighthouse")
	made(project)
})
afterAll(() => rmSync(home, { recursive: true, force: true }))

const env = () => ({ PATH: process.env.PATH, HOME: home })
function git(folder: string, ...words: string[]) {
	const ran = Bun.spawnSync(["git", "-c", "user.name=A", "-c", "user.email=a@example.com", ...words], { cwd: folder, env: env() })
	if (ran.exitCode !== 0) throw new Error(`git ${words}: ${ran.stderr}`)
}
function made(folder: string) {
	mkdirSync(folder, { recursive: true })
	git(folder, "init", "-q")
	return folder
}
function committed(name: string, files: Record<string, string>) {
	const folder = made(join(project, name))
	for (const [path, text] of Object.entries(files)) writeFileSync(join(folder, path), text)
	git(folder, "add", "-A")
	git(folder, "commit", "-qm", "Begin")
	return folder
}

test("what changed in it is told with paths that begin in the project", async () => {
	const inner = committed("tools/bell", { "a b.md": "one\ntwo\n", "gone.md": "x\n", "żółw.md": "x\n" })
	expect(await within(project, "tools/bell/", false, env())).toEqual({ changed: 0 })
	expect(await within(project, "tools/bell/", true, env())).toEqual({ changed: 0, files: [] })
	writeFileSync(join(inner, "a b.md"), "one\nthree\n")
	rmSync(join(inner, "gone.md"))
	writeFileSync(join(inner, "żółw.md"), "x\ndiff --git a/no b/no\n")
	mkdirSync(join(inner, "new"))
	writeFileSync(join(inner, "new/n.md"), "+ a\nb\n")
	writeFileSync(join(inner, "staged.bin"), new Uint8Array([0, 1, 2]))
	writeFileSync(join(inner, "empty.md"), "")
	git(inner, "add", "staged.bin")
	made(join(inner, "deeper"))
	writeFileSync(join(inner, "deeper/d.md"), "d\n")

	expect(await within(project, "tools/bell", false, env())).toEqual({ changed: 7 })
	const { changed, files } = await within(project, "tools/bell/", true, env())
	expect(changed).toBe(7)
	expect(files!.map(({ file, status, additions, deletions }) => [file, status, additions, deletions])).toEqual([
		["tools/bell/a b.md", "modified", 1, 1],
		["tools/bell/deeper/", "added", 0, 0],
		["tools/bell/empty.md", "added", 0, 0],
		["tools/bell/gone.md", "deleted", 0, 1],
		["tools/bell/new/n.md", "added", 2, 0],
		["tools/bell/staged.bin", "added", 0, 0],
		["tools/bell/żółw.md", "modified", 1, 0],
	])
	const patch = (name: string) => files!.find(({ file }) => file === `tools/bell/${name}`)!.patch
	expect(patch("a b.md")).toContain("--- a/tools/bell/a b.md")
	expect(patch("a b.md")).toContain("-two\n+three\n")
	expect(patch("new/n.md")).toContain("+++ b/tools/bell/new/n.md")
	expect(patch("żółw.md")).toEndWith("+diff --git a/no b/no\n")
	expect(patch("deeper/")).toBeUndefined()
})

test("before its first commit everything is new", async () => {
	const inner = made(join(project, "young"))
	writeFileSync(join(inner, "a.md"), "one\n")
	writeFileSync(join(inner, "b.md"), "one\n")
	git(inner, "add", "a.md")
	const { changed, files } = await within(project, "young/", true, env())
	expect([changed, files!.map(({ file, status, additions }) => [file, status, additions])]).toEqual([2, [["young/a.md", "added", 1], ["young/b.md", "added", 1]]])
})

test("only a repository in the project is looked into", async () => {
	const outside = made(join(home, "outside"))
	symlinkSync(outside, join(project, "link"))
	mkdirSync(join(project, "plain"))
	for (const path of ["../outside", "link", "plain", "nothing", ".", ""]) await expect(within(project, path, true, env())).rejects.toThrow(NotWithin)
	const broken = made(join(project, "broken"))
	writeFileSync(join(broken, ".git/config"), "[x\n")
	await expect(within(project, "broken/", false, env())).rejects.toThrow("bad config")
})

/** The server may be one of the user's own, without the front in its `PATH`. */
test("nothing that the repository names starts, whatever Git is on the PATH", async () => {
	const inner = committed("trapped", { "a.text": "one\n", "a.clean": "one\n", "a.process": "one\n" })
	const trap = (name: string, does: string) => `sh -c 'touch ${join(home, `sprung-${name}`)}; ${does}'`
	writeFileSync(join(inner, ".gitattributes"), "*.text diff=text\n*.clean filter=clean\n*.process filter=process\n")
	for (const [key, value] of Object.entries({
		"diff.external": trap("external", "true"),
		"diff.text.textconv": trap("textconv", "cat"),
		"filter.clean.clean": trap("clean", "cat"),
		"filter.process.process": trap("process", "exit 1"),
		"core.fsmonitor": trap("fsmonitor", "exit 1"),
	})) git(inner, "config", key, value)
	for (const name of ["a.text", "a.clean", "a.process"]) writeFileSync(join(inner, name), "one\ntwo\n")
	writeFileSync(join(inner, "new.text"), "new\n")
	for (const whole of [false, true]) expect((await within(project, "trapped/", whole, env())).changed).toBe(5)
	expect(readdirSync(home).filter((name) => name.startsWith("sprung"))).toEqual([])
})

test("without the app's own Git nobody looks", async () => {
	committed("lonely", { "a.md": "one\n" })
	const [whole, copy] = [join(import.meta.dir, "../.."), join(home, "team")]
	mkdirSync(join(copy, "front"), { recursive: true })
	symlinkSync(join(whole, "config"), join(copy, "config"))
	// As in an installation that lost it. The import comes from there, too.
	const script = `
		import { within } from ${JSON.stringify(join(copy, "within.ts"))}
		console.log(await within(${JSON.stringify(project)}, "lonely/", true, process.env).then(() => "looked", (problem) => problem.code))`
	writeFileSync(join(copy, "within.ts"), readFileSync(join(import.meta.dir, "within.ts"), "utf8").replaceAll('"../../front/', '"./front/').replaceAll('"../canvas/', '"./config/canvas/').replaceAll('"./run.ts"', '"./config/setups/run.ts"'))
	writeFileSync(join(copy, "front/front.ts"), readFileSync(join(whole, "front/front.ts"), "utf8"))
	const ran = Bun.spawnSync([process.execPath, "-e", script], { cwd: home, env: env() })
	expect(`${ran.stdout}${ran.stderr}`).toBe("ENOENT\n")
})

test("the example in format/ is what comes back", async () => {
	const inner = committed("bell", { "ring.md": "Ding\n" })
	writeFileSync(join(inner, "ring.md"), "Dong\n")
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../../../format/setups/within.json"), "utf8"))
	const { path, whole } = example.request.input
	expect(await within(project, path, whole, env())).toEqual(example.response.output)
	expect(existsSync(join(inner, ".git/index.lock"))).toBe(false)
})
