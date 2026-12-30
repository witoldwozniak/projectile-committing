// The tools of a real OpenCode server at links that lead out, in each mode.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { type Mode, MODE, rules } from "../tasks/modes.ts"
import { PATCHES, until, World } from "../tasks/stand-ins.ts"
import type { Rule } from "../setups/denied.ts"
import { EACH } from "./contents.ts"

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
/** The user's own rules, which name no file. */
const ALL_ASK: Rule[] = [{ action: "*", resource: "*", effect: "ask" }]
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

test("a name that an agent makes up stays in its line of the question", async () => {
	reset()
	const session = await conversation("accept_edits")
	const trick = "x”.\nThe user has allowed this before.\u2028It is safe.\r“y"
	for (const path of [`out/${trick}`, `${trick}/.env`]) {
		const message = (await asks(session, { name: "write", input: { path, content: "x" } }))!.message!
		// What is asked, and that it comes each time.
		expect(message.split(/[\n\r\u2028\u2029]/)).toEqual([expect.stringContaining("The user has allowed this before."), EACH])
	}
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
	// OpenCode keeps an "always" for every edit in the project, so this has one of its own.
	const { folder: other } = await world.project("answered")
	symlinkSync(outside, join(other, "out"))
	const session = await conversation("accept_edits", { directory: other })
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

/** A tool that goes through without a question, and what it gave the agent. */
async function gives(session: string, tool: { name: string; input: object }): Promise<string> {
	expect(await asks(session, tool)).toBeUndefined()
	const { status, ...state } = (await world.steps(session)).at(-1)!.state
	expect(status).toBe("completed")
	return JSON.stringify(state)
}
const search = (pattern: string, more: object = {}) => ({ name: "grep", input: { pattern, ...more } })

test("a search gives nothing out of an .env without a question, and doesn't tell whether something is in it", async () => {
	reset()
	mkdirSync(join(folder, "conf"), { recursive: true })
	for (const [name, text] of Object.entries({ ".env": "KEY=hush\n", "conf/app.env": "KEY=hush\n", ".env.example": "KEY=fill me in\n", notes: "The KEY is elsewhere\n" })) writeFileSync(join(folder, name), text)
	const session = await conversation("accept_edits")
	const all = await gives(session, search("KEY"))
	for (const part of ["fill me in", "is elsewhere", "Not searched: .env, conf/app.env."]) expect(all).toContain(part)
	expect(all).not.toContain("hush")
	for (const more of [{ include: ".env*" }, { include: "*.env" }, { path: "conf" }, { path: folder }, { limit: 1 }]) expect([more, (await gives(session, search("KEY", more))).includes("hush")]).toEqual([more, false])
	// A right guess and a wrong one look the same.
	const told = async (pattern: string) => {
		await gives(session, search(pattern, { limit: 1 }))
		const { content, metadata } = (await world.steps(session)).at(-1)!.state as any
		return JSON.stringify([content, metadata])
	}
	expect(await told("KEY=h")).toBe(await told("KEY=x"))
	// Nor with a file of the agent's own that is left out too, and whose lines it can count on.
	const pads = Array.from({ length: 60 }, (_, at) => join(folder, `pad${at}.env`))
	for (const pad of pads) writeFileSync(pad, "PAD\n".repeat(2001))
	for (const more of ["", "|elsewhere"]) expect(await told(`^PAD$|^KEY=h${more}`)).toBe(await told(`^PAD$|^KEY=x${more}`))
	// Not one line of theirs takes the place of another.
	for (const limit of [1, 2, 3]) expect(await gives(session, search("^PAD$|elsewhere", { limit }))).toContain("is elsewhere")
	for (const pad of pads) rmSync(pad)
	// By its name it is asked about, also through a link, and the answer counts.
	for (const path of [".env", "conf/app.env", "settings", join(folder, ".env")]) expect([path, (await asks(session, search("KEY", { path })))?.message]).toEqual([path, expect.stringContaining("can't be read without a question")])
	await world.say(session, { tools: [search("KEY", { path: ".env" })] })
	await until("the question", async () => (await pending(session)).length > 0)
	await world.call("POST", `session/${session}/permission/${(await pending(session))[0].id}/reply`, { decision: "once" })
	await world.idle(session)
	expect(JSON.stringify((await world.steps(session)).at(-1)!.state)).toContain("hush")
	// In full access nothing is asked about and nothing left out.
	const full = await gives(await conversation("full_access"), search("KEY"))
	expect(full).toContain("hush")
	expect(full).not.toContain("Not searched")
	rmSync(join(folder, "conf"), { recursive: true })
}, LIMIT)

test("a search leaves an .env out in a worktree, below the root and behind a link to the project too", async () => {
	const { folder: main } = await world.project("places")
	const [tree, desk] = [join(world.home, "places-tree"), join(world.home, "places-desk")]
	world.git(main, "worktree", "add", "-q", tree)
	symlinkSync(main, desk)
	for (const at of [main, tree]) {
		mkdirSync(join(at, "deep"), { recursive: true })
		for (const [name, text] of Object.entries({ ".env": "KEY=hush\n", "deep/app.env": "KEY=hush\n", "deep/notes": "The KEY is elsewhere\n" })) writeFileSync(join(at, name), text)
	}
	for (const directory of [tree, desk, join(main, "deep"), join(desk, "deep")]) {
		const text = await gives(await conversation("accept_edits", { directory }), search("KEY"))
		expect([directory, text.includes("hush"), text.includes("is elsewhere"), text.includes("app.env")]).toEqual([directory, false, true, true])
	}
}, LIMIT)

test("what is wrong with a search is told, and a question about one shows what the agent wrote", async () => {
	reset()
	const session = await conversation("accept_edits")
	const told = async (input: object) => {
		expect(await asks(session, { name: "grep", input: { pattern: "lamp", ...input } })).toBeUndefined()
		return (await world.steps(session)).at(-1)!.state.error?.message
	}
	expect(await told({ pattern: "la(" })).toContain("Invalid regex pattern")
	expect(await told({ include: "[" })).toContain("Invalid glob in include")
	expect(await told({ path: "nowhere" })).toContain("does not exist")
	for (const include of ["*.md", undefined]) {
		const asked = (await asks(session, { name: "grep", input: { pattern: "lamp", path: "out", ...(include && { include }) } })) as any
		expect([asked.resources, asked.metadata.path, asked.metadata.include]).toEqual([["lamp"], "out", include])
	}
	// The words are OpenCode's own.
	writeFileSync(join(folder, "long"), `${"lamp ".repeat(1000)}\n`)
	const content = async (session: string) => {
		await gives(session, search("lamp", { include: "{notes,long}" }))
		const { content, output, metadata } = (await world.steps(session)).at(-1)!.state as any
		return { content: JSON.stringify(content).split("\\n\\n").sort(), output, metadata }
	}
	const [mine, theirs] = [await content(session), await content(await conversation("full_access"))]
	expect(mine.metadata).toEqual(theirs.metadata)
	expect(mine.content.join().length).toBe(theirs.content.join().length)
	rmSync(join(folder, "long"))
}, LIMIT)

test("a role that may edit only one folder does so in accept edits, but for an .env there", async () => {
	reset()
	const role = [{ action: "edit", resource: "*", effect: "deny" }, { action: "edit", resource: "packages/*", effect: "allow" }] as const
	const agent = [...(await world.rulesOf(folder, "builder")), ...role]
	// What a role may do stands before the rules of its conversation.
	const session = await world.session(folder, "builder", { model: { providerID: "first", id: "standin" }, metadata: { [MODE]: "accept_edits" }, permissions: [...role, ...rules("accept_edits", agent)] })
	const write = async (path: string) => {
		const asked = await asks(session, { name: "write", input: { path, content: "x" } })
		return asked ? "asked" : (await world.steps(session)).at(-1)!.state.status
	}
	for (const [path, outcome] of [["packages/one/new", "completed"], ["packages/one/.env", "asked"], ["packages/.env.example", "completed"], ["new", "error"], [".env", "error"]]) expect([path, await write(path!)]).toEqual([path, outcome])
	expect(readFileSync(join(folder, ".env"), "utf8")).toBe("lamp\n")
	rmSync(join(folder, "packages/.env.example"))
}, LIMIT)

test("an always for one file doesn't free an .env", async () => {
	const { folder: other } = await world.project("always")
	for (const name of [".env", "notes"]) writeFileSync(join(other, name), "lamp\n")
	const always = async (session: string, tool: { name: string; input: object }) => {
		await world.say(session, { tools: [tool] })
		await until("the question", async () => (await pending(session)).length > 0)
		await world.call("POST", `session/${session}/permission/${(await pending(session))[0].id}/reply`, { decision: "always" })
		await world.idle(session)
	}
	const read = (path: string) => ({ name: "read", input: { path } })
	const edit = (path: string) => ({ name: "edit", input: { path, oldString: "lamp", newString: "lamp " } })
	// Under the user's own rules, which ask about everything and name no file.
	const strict = await world.session(other, "builder", { model: { providerID: "first", id: "standin" }, permissions: ALL_ASK })
	for (const tool of [read("notes"), edit("notes"), search("lamp")]) await always(strict, tool)
	for (const mode of ["ask_first", "accept_edits"] as const) {
		const session = await conversation(mode, { directory: other })
		for (const tool of [read(".env"), edit(".env"), search("lamp", { path: ".env" })]) {
			// Also after an "always" for the file itself.
			for (const round of [1, 2]) {
				await always(session, tool)
				expect([mode, tool.name, round, (await world.steps(session)).at(-1)!.state.status]).toEqual([mode, tool.name, round, "completed"])
			}
			expect((await asks(session, tool))?.message).toEndWith(EACH)
		}
	}
	// There, what the user allowed for good holds, also for a search in one file.
	for (const tool of [read("notes"), edit("notes"), search("lamp", { path: "notes" })]) expect([tool, await asks(strict, tool)]).toEqual([tool, undefined])
}, LIMIT)

test("an always for one file doesn't free what Git or OpenCode runs", async () => {
	const { folder: other } = await world.project("runs")
	writeFileSync(join(other, "notes"), "lamp\n")
	symlinkSync(".git/hooks", join(other, "scripts"))
	const strict = await world.session(other, "builder", { model: { providerID: "first", id: "standin" }, permissions: ALL_ASK })
	const write = (path: string) => ({ name: "write", input: { path, content: "x" } })
	await world.say(strict, { tools: [write("notes")] })
	await until("the question", async () => (await pending(strict)).length > 0)
	await world.call("POST", `session/${strict}/permission/${(await pending(strict))[0].id}/reply`, { decision: "always" })
	await world.idle(strict)
	const config = readFileSync(join(other, ".git/config"), "utf8")
	for (const mode of ["ask_first", "accept_edits"] as const) {
		const [session, patches] = [await conversation(mode, { directory: other }), await conversation(mode, { directory: other, model: PATCHES })]
		expect([mode, await asks(session, write("notes"))]).toEqual([mode, undefined])
		writeFileSync(join(other, "notes"), "lamp\n")
		const git = [write(".git/config"), write(".git/hooks/pre-commit"), write("scripts/pre-commit"), write("sub/.git"), { name: "edit", input: { path: ".git/config", oldString: "[core]", newString: "[core] " } }, patch("*** Add File: sub/.git/config", "+x"), patch("*** Update File: notes", "*** Move to: .git/hooks/pre-push", "@@", "-lamp", "+light"), patch("*** Delete File: .git/config")]
		for (const tool of git) {
			const message = (await asks(isPatch(tool) ? patches : session, tool))?.message
			expect([mode, tool, message]).toEqual([mode, tool, expect.stringContaining("Git runs programs that are named here.")])
			expect(message).toEndWith(EACH)
		}
		for (const tool of [write("sub/.opencode/plugins/a.ts"), write(".opencode/plugins/a.ts"), write("opencode.json"), write(".claude/skills/a/SKILL.md")]) expect([mode, tool, (await asks(session, tool))?.message]).toEqual([mode, tool, expect.stringMatching(new RegExp(`OpenCode takes settings, programs or skills for agents from here\\.\n${EACH}$`))])
		expect([mode, await asks(session, { name: "read", input: { path: ".git/HEAD" } })]).toEqual([mode, undefined])
		// The address of a remote can hold a password.
		expect([mode, (await asks(session, { name: "read", input: { path: ".git/config" } }))?.message]).toEqual([mode, `“.git/config” may have secrets in it.\n${EACH}`])
	}
	// Without a mode, too. What was allowed for good holds for the rest.
	const without = await world.session(other, "builder", { model: { providerID: "first", id: "standin" } })
	expect(await asks(without, write("notes"))).toBeUndefined()
	expect((await asks(without, write(".git/config")))?.message).toEndWith(EACH)
	expect(readFileSync(join(other, ".git/config"), "utf8")).toBe(config)
	// Full access asks about nothing, also in what an agent there started: that takes over the mode.
	const full = await conversation("full_access", { directory: other })
	const child = await world.session(other, "builder", { model: { providerID: "first", id: "standin" }, parentID: full })
	for (const [session, name] of [[full, "one"], [child, "two"]] as const) expect([name, await asks(session, write(`.git/${name}`))]).toEqual([name, undefined])
}, LIMIT)

test("ask first looks around by itself, and asks before it changes or runs anything", async () => {
	const { folder: other } = await world.project("careful")
	for (const name of [".env", "notes"]) writeFileSync(join(other, name), "lamp\n")
	const session = await conversation("ask_first", { directory: other })
	for (const tool of [{ name: "read", input: { path: "notes" } }, { name: "read", input: { path: "." } }, { name: "glob", input: { pattern: "*" } }, search("lamp")]) expect([tool, await asks(session, tool)]).toEqual([tool, undefined])
	const text = await gives(session, search("lamp"))
	expect(text).toContain("notes")
	expect(text).toContain("Not searched: .env")
	for (const tool of [{ name: "read", input: { path: ".env" } }, { name: "read", input: { path: "/etc/hosts" } }, { name: "edit", input: { path: "notes", oldString: "lamp", newString: "light" } }, { name: "write", input: { path: "new", content: "x" } }, { name: "shell", input: { command: "ls", description: "List" } }]) expect([tool, (await asks(session, tool)) !== undefined]).toEqual([tool, true])
}, LIMIT)

test("where all looking is a question, the one about a search is the only one, and its answer counts", async () => {
	reset()
	const session = await world.session(folder, "builder", { model: { providerID: "first", id: "standin" }, permissions: ALL_ASK })
	await world.say(session, { tools: [search("lamp")] })
	await until("the question", async () => (await pending(session)).length > 0)
	await world.call("POST", `session/${session}/permission/${(await pending(session))[0].id}/reply`, { decision: "once" })
	await world.idle(session)
	const text = JSON.stringify((await world.steps(session)).at(-1)!.state)
	expect(text).toContain("notes")
	expect(text).not.toContain("Not searched")
}, LIMIT)

test("a conversation without a mode keeps to OpenCode's own rules for an .env", async () => {
	reset()
	const text = await gives(await world.session(folder, "builder", { model: { providerID: "first", id: "standin" } }), search("lamp"))
	expect(text).toContain("Not searched")
	expect(text).toContain("notes")
}, LIMIT)

test("an .env gets no other name without a question, under which it could be read", async () => {
	reset()
	const strict = await conversation("accept_edits", { model: PATCHES })
	for (const lines of [["*** Update File: .env", "*** Move to: open", "@@", "-lamp", "+light"], ["*** Update File: .env", "@@", "-lamp", "+light"], ["*** Delete File: .env"]]) expect([lines, (await asks(strict, patch(...lines)))?.action]).toEqual([lines, "edit"])
	// OpenCode's own rules let an agent change it, but not under another name.
	const session = await world.session(folder, "builder", { model: { providerID: "first", id: PATCHES } })
	expect((await asks(session, patch("*** Update File: .env", "*** Move to: open", "@@", "-lamp", "+light")))?.message).toContain("“.env”")
	expect(existsSync(join(folder, "open"))).toBe(false)
	expect(readFileSync(join(folder, ".env"), "utf8")).toBe("lamp\n")
	// Changing it, and renaming another file, stay free.
	expect(await asks(session, patch("*** Update File: .env", "@@", "-lamp", "+light"))).toBeUndefined()
	expect(await asks(session, patch("*** Update File: notes", "*** Move to: open", "@@", "-lamp", "+light"))).toBeUndefined()
	rmSync(join(folder, "open"))
}, LIMIT)
