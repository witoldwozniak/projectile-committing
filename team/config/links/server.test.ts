// The tools of a real OpenCode server at links that lead out, in each mode.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { type Mode, MODE, rules } from "../tasks/modes.ts"
import { PATCHES, until, World } from "../tasks/stand-ins.ts"

const LIMIT = 120_000
let world: World
let folder: string
let outside: string
beforeAll(async () => {
	world = await World.start()
	world.quiet()
	;({ folder } = await world.project("linked"))
	outside = join(world.home, "outside")
	mkdirSync(join(outside, "deep"), { recursive: true })
	mkdirSync(join(folder, "packages/one"), { recursive: true })
	symlinkSync(outside, join(folder, "out"))
	symlinkSync("packages/one", join(folder, "inner"))
	symlinkSync(join(outside, "made"), join(folder, "missing"))
	symlinkSync(".env", join(folder, "settings"))
}, 90_000)
afterAll(() => world?.stop())

/** Takes back what the tools did. */
const clean = () => {
	for (const at of [outside, join(folder, "packages/one")]) for (const name of ["new", "not", "added", "moved"]) rmSync(join(at, name), { recursive: true, force: true })
}
const reset = () => {
	clean()
	for (const at of [outside, join(folder, "packages/one")]) for (const name of ["file", "old"]) writeFileSync(join(at, name), "lamp\n")
	for (const name of [".env", "notes"]) writeFileSync(join(folder, name), "lamp\n")
}
const pending = async (session: string): Promise<any[]> => (await world.call("GET", `session/${session}/permission`)).data
const conversation = async (mode: Mode, { agent = "builder", directory = folder, model = "standin" } = {}) =>
	world.session(directory, agent, { model: { providerID: "first", id: model }, metadata: { [MODE]: mode }, permissions: rules(mode, await world.rulesOf(directory, agent)) })

const patch = (...lines: string[]) => ({ name: "patch", input: { patchText: ["*** Begin Patch", ...lines, "*** End Patch"].join("\n") } })
/** Each tool that opens files, at a place below `at`. */
const steps = (at: string): Record<string, { name: string; input: object }> => ({
	read: { name: "read", input: { path: `${at}/file` } },
	list: { name: "read", input: { path: at } },
	write: { name: "write", input: { path: `${at}/new`, content: "x" } },
	"write deep": { name: "write", input: { path: `${at}/not/there/yet`, content: "x" } },
	edit: { name: "edit", input: { path: `${at}/file`, oldString: "lamp", newString: "light" } },
	add: patch(`*** Add File: ${at}/added`, "+x"),
	update: patch(`*** Update File: ${at}/file`, "@@", "-lamp", "+light"),
	delete: patch(`*** Delete File: ${at}/old`),
	move: patch("*** Update File: notes", `*** Move to: ${at}/moved`, "@@", "-lamp", "+light"),
	glob: { name: "glob", input: { path: at, pattern: "**/*" } },
	grep: { name: "grep", input: { path: at, pattern: "lamp" } },
	"grep a file": { name: "grep", input: { path: `${at}/file`, pattern: "lamp" } },
})

/** What the user is asked about it, or nothing when it went through. Each question is answered with no. */
async function asks(session: string, tool: { name: string; input: object }): Promise<{ action: string; message?: string } | undefined> {
	const before = (await world.steps(session)).length
	await world.say(session, { tools: [tool] })
	const ended = async () => ["completed", "error"].includes((await world.steps(session))[before]?.state.status)
	await until(`${JSON.stringify(tool)} to be asked about or done`, async () => (await pending(session)).length > 0 || (await ended()))
	const [asked] = await pending(session)
	if (asked) await world.call("POST", `session/${session}/permission/${asked.id}/reply`, { decision: "reject", message: "No." })
	await world.idle(session)
	return asked
}

const isPatch = (tool: { name: string }) => tool.name === "patch"

/** Goes through all tools in `mode`, and gives those that were asked about, with a check of each question. */
async function asked(at: string, mode: Mode, more: { directory?: string } = {}, check: (one: { action: string; message?: string }) => void = () => {}) {
	const [session, patches] = [await conversation(mode, more), await conversation(mode, { ...more, model: PATCHES })]
	const about: string[] = []
	for (const [name, tool] of Object.entries(steps(at))) {
		reset()
		const one = await asks(isPatch(tool) ? patches : session, tool)
		if (one) {
			about.push(name)
			check(one)
		} else expect([name, (await world.steps(isPatch(tool) ? patches : session)).at(-1)!.state.status]).toEqual([name, "completed"])
	}
	return about
}
const ALL = Object.keys(steps(""))
const inOutside = () => readdirSync(outside).sort().map((name) => (name === "deep" ? name : `${name}: ${readFileSync(join(outside, name), "utf8")}`))

test("in accept edits every tool that opens files asks about a link that leads out, and touches nothing there", async () => {
	expect(await asked("out", "accept_edits", {}, ({ message }) => expect(message).toContain(`leads through a link to ${outside}`))).toEqual(ALL)
	reset()
	expect(inOutside()).toEqual(["deep", "file: lamp\n", "old: lamp\n"])
}, LIMIT)

test("a link that stays inside is no question, and neither is one that leads out in full access", async () => {
	expect(await asked("inner", "accept_edits")).toEqual([])
	expect(await asked("out", "full_access")).toEqual([])
	reset()
	expect(await asks(await conversation("full_access"), steps("out").write!)).toBeUndefined()
	expect(inOutside()).toContain("new: x")
}, LIMIT)

test("a link to a file that isn't there yet, and one to an .env, are asked about", async () => {
	reset()
	const session = await conversation("accept_edits")
	expect((await asks(session, { name: "write", input: { path: "missing", content: "x" } }))?.message).toContain(join(outside, "made"))
	expect(existsSync(join(outside, "made"))).toBe(false)
	expect(await asks(session, { name: "read", input: { path: "settings" } })).toMatchObject({ action: "read", message: expect.stringContaining(join(folder, ".env")) })
	// Under its own name it is asked about anyway, without a word about links.
	expect((await asks(session, { name: "read", input: { path: ".env" } }))?.message ?? "").not.toContain("link")
}, LIMIT)

test("a yes lets that one step through, and the next one is asked about again", async () => {
	reset()
	const session = await conversation("accept_edits")
	for (const content of ["first", "second"]) {
		await world.say(session, { tools: [{ name: "write", input: { path: "out/yes", content } }] })
		await until("the question", async () => (await pending(session)).length > 0)
		await world.call("POST", `session/${session}/permission/${(await pending(session))[0].id}/reply`, { decision: "always" })
		await world.idle(session)
		expect(readFileSync(join(outside, "yes"), "utf8")).toBe(content)
	}
}, LIMIT)

test("in a worktree the main folder is outside, also through a link", async () => {
	reset()
	const tree = join(world.home, "tree")
	world.git(folder, "worktree", "add", "-q", tree)
	symlinkSync(folder, join(tree, "main"))
	const session = await conversation("accept_edits", { directory: tree })
	expect((await asks(session, { name: "write", input: { path: "main/README.md", content: "x" } }))?.message).toContain(join(folder, "README.md"))
	expect(await asks(session, { name: "write", input: { path: "README.md", content: "x" } })).toBeUndefined()
}, LIMIT)
