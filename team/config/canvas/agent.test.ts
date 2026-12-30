// What the tools of agents do, without a server or a model: the plugin gets a stand-in for OpenCode around it.

import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import plugin from "./index.ts"
import { type Canvas, tabs } from "./layout.ts"

const AGENT = "ses_agent"
const THREAD = "ses_thread"
let directory: string
let tools: Map<string, (input: object) => Promise<string>>
/** What the window asks for. */
let window: (method: string, input: object) => Promise<Canvas>
/** What OpenCode does before each use of a tool. */
let before: (tool: string, input: object) => Promise<void>
const shown = async () => tabs(await window("read", {})).map((tab) => tab.item)

beforeAll(() => {
	directory = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-agent-")))
	mkdirSync(join(directory, "docs"))
	for (const file of ["docs/guide.md", "docs/rooms.md", "map.svg"]) writeFileSync(join(directory, file), "words")
})
afterAll(() => rmSync(directory, { recursive: true, force: true }))

beforeEach(async () => {
	const kept = new Map<string, unknown>()
	const calls: Record<string, (input: object, failures: object) => Promise<Canvas>> = {}
	const hooks: ((event: object) => Promise<void> | void)[] = []
	tools = new Map()
	const context = {
		options: { panes: 6 },
		location: { directory, project: { canonical: directory } },
		rpc: { register: async (_: object, methods: object) => (Object.assign(calls, methods), { events: { emit: async () => {} } }) },
		storage: {
			get: async (key: string) => kept.get(key),
			set: async (key: string, value: unknown) => void kept.set(key, value),
			remove: async () => {},
			scan: async () => ({ entries: [] }),
		},
		tool: {
			hook: async (_: string, hook: (event: object) => Promise<void>) => void hooks.push(hook),
			transform: async (change: (tools: object) => void) =>
				change({
					add: ({ name, execute }: { name: string; execute: (input: object, context: object) => Promise<{ content: string }> }) =>
						tools.set(name, async (input) => (await execute(input, { sessionID: AGENT })).content),
				}),
		},
		event: { subscribe: () => (async function* () {})() },
		session: {
			get: async ({ sessionID }: { sessionID: string }) => {
				if (sessionID !== THREAD) throw { _tag: "SessionNotFoundError" }
				return { location: { directory }, time: {} }
			},
		},
	}
	await plugin.setup(context as unknown as Parameters<typeof plugin.setup>[0])
	const failures = { error: (_: string, message: string) => new Error(message) }
	window = (method, input) => calls[method]!({ session: AGENT, ...input }, failures)
	before = async (tool, input) => {
		for (const hook of hooks) await hook({ tool, input })
	}
})

const show = (input: object) => tools.get("canvas_show")!(input)

test("an agent opens each kind of thing, a thread included", async () => {
	for (const [input, item] of [
		[{ file: "docs/guide.md", line: 3, end_line: 5 }, { kind: "file", path: "docs/guide.md", lines: [3, 5] }],
		[{ folder: "." }, { kind: "folder", path: "" }],
		[{ changes: "main_branch" }, { kind: "changes", since: "main_branch" }],
		[{ web: "https://example.org/lamps" }, { kind: "web", address: "https://example.org/lamps" }],
		[{ terminal: "Terminal 1" }, { kind: "terminal", name: "Terminal 1" }],
		[{ thread: THREAD, beside: true }, { kind: "chat", session: THREAD }],
	] as const) {
		expect(await show(input)).toContain("On your canvas: ")
		expect((await shown()).at(-1)).toEqual(item as any)
	}
	expect((await window("read", {})).sides.length).toBe(2)
})

test("an agent gets no page with the user's sign-ins, whatever it asks for", async () => {
	const page = { kind: "web", address: "page-msg_1", profile: "user" } as const
	await window("show", { item: page, beside: false })
	// It hears that there is one, and the name in place of its address stays with the window.
	const told = await show({ web: "https://example.org/", profile: "user" })
	expect(told).toContain("tab 1 a page of the user's")
	expect(told).not.toContain("page-msg_1")
	await expect(window("show", { item: { ...page, address: "https://example.org/?code=1" }, beside: false })).rejects.toThrow("stays in the window")
	expect(await shown()).toEqual([page, { kind: "web", address: "https://example.org/" }])
	for (const web of ["file:///etc/passwd", "javascript:alert(1)", "chrome://settings", "https://me:secret@example.org"])
		await expect(show({ web })).rejects.toThrow("no address of a web page")
})

test("an agent asks for one thing that is there", async () => {
	await expect(show({})).rejects.toThrow("Name one thing")
	await expect(show({ file: "map.svg", folder: "docs" })).rejects.toThrow("Name one thing")
	await expect(show({ folder: "docs", line: 3 })).rejects.toThrow("needs a `file`")
	await expect(show({ file: "map.svg", line: 3, end_line: 2 })).rejects.toThrow("needs a `line` before it")
	await expect(show({ file: "../secret" })).rejects.toThrow("There is no file")
	await expect(show({ thread: "ses_gone" })).rejects.toThrow("There is no session")
})

test("a tab keeps its terminal, whatever another one calls itself", async () => {
	await window("show", { item: { kind: "terminal", name: "Bank" }, beside: false })
	await window("terminal", { tab: "1", id: "pty_1" })
	expect(await shown()).toEqual([{ kind: "terminal", name: "Bank", id: "pty_1" }])
	// The first answer counts, and an agent that names it means the one that is there.
	await window("terminal", { tab: "1", id: "pty_2" })
	await show({ terminal: "Bank" })
	expect(await shown()).toEqual([{ kind: "terminal", name: "Bank", id: "pty_1" }])
	await window("show", { item: { kind: "terminal", name: "Bank", id: "pty_2" }, beside: false })
	expect((await shown()).length).toBe(2)
	await window("close", { tab: "2" })
	// It ended, and the user starts another one under its name.
	await window("show", { item: { kind: "terminal", name: "Bank" }, beside: false })
	expect(await shown()).toEqual([{ kind: "terminal", name: "Bank" }])
	await expect(window("terminal", { tab: "7", id: "pty_1" })).rejects.toThrow("There is no tab 7")
})

test("an agent leaves a chat alone that the user types in", async () => {
	await show({ thread: THREAD })
	await window("typing", { tab: "1", until: Date.now() + 60_000 })
	expect(await show({ file: "docs/guide.md" })).toContain("The user is in tab 1, which stays in front")
	expect((await window("read", {})).sides[0]!.open).toBe("1")
	expect(await tools.get("canvas_close")!({ tab: "1" })).toContain("the user was in it, so it stays")
	await window("typing", { tab: "1", until: 0 })
	expect(await show({ file: "docs/guide.md" })).toContain("(in front), tab 2 \"docs/guide.md\".")
	await show({ file: "docs/guide.md", front: true })
	expect((await window("read", {})).sides[0]!.open).toBe("2")
	for (const input of [{ until: 0 }, { tab: "1", path: "docs/guide.md", until: 0 }])
		await expect(window("typing", input)).rejects.toThrow("either a file or a tab")
})

test("an agent leaves alone what the user types in, until they are done", async () => {
	await show({ file: "docs/guide.md" })
	await window("typing", { path: "docs/guide.md", until: Date.now() + 60_000 })
	expect(await show({ file: "docs/rooms.md" })).toContain("The user is in tab 1, which stays in front")
	expect((await window("read", {})).sides[0]!.open).toBe("1")
	expect(await tools.get("canvas_close")!({ tab: "1" })).toContain("the user was in it, so it stays")
	await tools.get("canvas_close")!({})
	expect(await shown()).toEqual([{ kind: "file", path: "docs/guide.md" }])

	const path = join(directory, "docs/guide.md")
	await expect(before("edit", { path })).rejects.toThrow("The user types in")
	await expect(before("write", { path: "docs/guide.md" })).rejects.toThrow("The user types in")
	await expect(before("patch", { patchText: "*** Update File: docs/guide.md\n" })).rejects.toThrow("The user types in")
	await before("edit", { path: "docs/rooms.md" })
	await before("read", { path })

	// They stop, and the keyboard is still there: the file can be changed, and nothing covers it.
	await window("typing", { path: "docs/guide.md", until: 0 })
	await window("typing", { tab: "1", until: Date.now() + 60_000 })
	await before("edit", { path })
	await show({ file: "docs/rooms.md" })
	expect((await window("read", {})).sides[0]!.open).toBe("1")
	await window("typing", { tab: "1", until: 0 })
	await show({ file: "docs/rooms.md", front: true })
	expect((await window("read", {})).sides[0]!.open).toBe("3")
})

test("an agent learns how to write what the user can change too", async () => {
	const look = tools.get("canvas_look")!
	const sheet = await look({ kind: "sheet" })
	expect(sheet).toContain(".sheet.json")
	expect(sheet).toContain("=SUM(B1:B3)")
	expect(JSON.parse(sheet.slice(sheet.indexOf("holds this:\n") + 12)).sheetOrder).toEqual(["sheet1"])
	expect(await look({ kind: "3D build" })).not.toContain("holds this")
	expect(await look({})).not.toContain(".sheet.json")
	expect(look({ kind: "song" })).rejects.toThrow("knows no")
})

test("an agent keeps a new file, but not while the user types in it", async () => {
	mkdirSync(join(directory, ".projectile/new"), { recursive: true })
	const file = ".projectile/new/Document.md"
	writeFileSync(join(directory, file), "words")
	await tools.get("canvas_show")!({ file })
	await window("typing", { path: file, until: Date.now() + 60_000 })
	await expect(tools.get("canvas_keep")!({ file })).rejects.toThrow("The user types in")
	await window("typing", { path: file, until: 0 })
	expect(await tools.get("canvas_keep")!({ file, as: "docs/plan.md" })).toBe('It is "docs/plan.md" now.')
	await expect(tools.get("canvas_keep")!({ file })).rejects.toThrow("There is no file")
})
