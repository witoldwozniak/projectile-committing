// The canvas as the window meets it: over HTTP, on OpenCode itself. The window's side is in crates/display.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { Tracker } from "../tasks/stand-ins.ts"
import { TestServer } from "../test-server.ts"
import { type Canvas, tabs } from "./layout.ts"

let server: TestServer
const plan = { kind: "file", path: "plan.md" }

beforeAll(async () => {
	server = await TestServer.start()
	writeFileSync(join(server.home, "plan.md"), "# Plan")
	writeFileSync(join(server.home, "notes.md"), "# Notes")
}, 40_000)
afterAll(() => server?.stop())

async function rpc(method: string, input: unknown, directory = server.home) {
	const answer = await server.call("POST", `rpc/command-center.canvas/${method}?location%5Bdirectory%5D=${encodeURIComponent(directory)}`, { input })
	return { status: answer.status, body: (await answer.json()) as any }
}

test("the window reads and changes a canvas", async () => {
	const session = "ses_window"
	expect(await rpc("read", { session })).toEqual({ status: 200, body: { output: { revision: 0, next: 1, sides: [], front: 0, ratio: 0.5 } } })
	await rpc("show", { session, item: plan, beside: false })
	const both = await rpc("show", { session, item: { kind: "file", path: "notes.md" }, beside: true })
	const [first, second] = [{ id: "1", shown: 1, by: "user", item: plan }, { id: "2", shown: 2, by: "user", item: { kind: "file", path: "notes.md" } }]
	const sides = [{ open: "1", tabs: [first] }, { open: "2", tabs: [second] }]
	expect(both.body.output).toEqual({ revision: 2, next: 3, sides, front: 1, ratio: 0.5 })
	expect((await rpc("resize", { session, ratio: 0.3 })).body.output.ratio).toBe(0.3)
	expect((await rpc("close", { session, tab: "1" })).body.output.sides).toEqual([sides[1]])
	expect((await rpc("read", { session })).body.output.revision).toBe(4)
})

test("what can't be done is refused with its reason", async () => {
	const session = "ses_refused"
	const outside = await rpc("show", { session, item: { kind: "file", path: "/etc/hostname" }, beside: false })
	expect([outside.status, outside.body.type]).toEqual([400, "refused"])
	expect(outside.body.message).toContain("outside the project")
	expect((await rpc("close", { session, tab: "1" })).body.message).toBe("There is no tab 1: the canvas is empty.")
	expect((await rpc("resize", { session, ratio: 2 })).body.type).toBe("rpc.invalid_input")
	for (const address of ["file:///etc/hostname", "javascript:alert(1)", "https://me:secret@example.org", "example"])
		expect((await rpc("show", { session, item: { kind: "web", address }, beside: false })).body.message).toContain("no address of a web page")
	expect((await rpc("show", { session, item: { kind: "chat", session: "ses_none" }, beside: false })).body.message).toContain("There is no session")
	expect((await rpc("show", { session, item: { kind: "tv" }, beside: false })).body.message).toContain("doesn't know")
})

test("only the user opens a change that was asked for", async () => {
	const item = { kind: "asked", request: "per_first_lamp", path: "src/lamp.rs" }
	const shown = await rpc("show", { session: "ses_asked", item: { ...item, more: 1 }, beside: false })
	expect(shown.body.output.sides[0].tabs[0].item).toEqual(item)
	expect((await rpc("show", { session: "ses_asked", item: { kind: "asked", path: "a.md" }, beside: false })).body.message).toContain("needs its request")
})

test("only the user opens a file out of a message", async () => {
	const item = { kind: "attached", session: "ses_first_room", message: "msg_1", step: "call_1", at: 0 }
	const show = (item: object) => rpc("show", { session: "ses_attached", item, beside: false })
	expect((await show({ ...item, more: 1 })).body.output.sides[0].tabs[0].item).toEqual(item)
	expect((await show({ ...item, kind: "picture" })).body.output.sides[0].tabs).toHaveLength(1)
	const { step, ...attached } = item
	expect((await show(attached)).body.output.sides[0].tabs[1].item).toEqual(attached)
	for (const wrong of [{ at: -1 }, { at: 0.5 }, { message: "" }, { session: undefined }, { step: 7 }])
		expect((await show({ ...item, ...wrong })).body.message).toContain("needs its session")
})

test("a page of the project gets a file that agents may read, and no other", async () => {
	writeFileSync(join(server.home, "plan.css"), "p {}")
	expect(await rpc("beside", { path: "plan.css" })).toEqual({ status: 200, body: { output: { data: btoa("p {}") } } })
	writeFileSync(join(server.home, ".env"), "secret")
	for (const [path, why] of [["gone.css", "There is no file"], [".env", "A page doesn't get"], ["/etc/hostname", "outside the project"]]) {
		const { status, body } = await rpc("beside", { path })
		expect([status, body.type]).toEqual([400, "refused"])
		expect(body.message).toContain(why!)
	}
})

test("each change is announced with the whole canvas", async () => {
	const stop = new AbortController()
	const events = await server.call("GET", "event", undefined, stop.signal)
	const heard = (async () => {
		let text = ""
		for await (const piece of events.body!.pipeThrough(new TextDecoderStream() as any) as any as AsyncIterable<string>) {
			text += piece
			const line = text.split("\n").find((line) => line.includes("rpc.command-center.canvas.changed") && line.endsWith("}"))
			if (line) return JSON.parse(line.replace(/^data: /, ""))
		}
	})()
	await rpc("show", { session: "ses_heard", item: plan, beside: false })
	const { type, data } = await heard
	stop.abort()
	expect(type).toBe("rpc.command-center.canvas.changed")
	expect(data).toEqual({ session: "ses_heard", canvas: { revision: 1, next: 2, sides: [{ open: "1", tabs: [{ id: "1", shown: 1, by: "user", item: plan }] }], front: 0, ratio: 0.5 } })
})

test("the canvas of a deleted conversation is forgotten", async () => {
	const made = await server.call("POST", "session", { location: { directory: server.home } })
	const session = ((await made.json()) as { data: { id: string } }).data.id
	await rpc("show", { session, item: plan, beside: false })
	await server.call("DELETE", `session/${session}`)
	for (let tries = 0; (await rpc("read", { session })).body.output.sides.length; tries++) {
		if (tries > 50) throw new Error("It's still there")
		await Bun.sleep(20)
	}
})

// When displays are forgotten is in canvas.test.ts.
test("a conversation without a message keeps its canvas when the next project loads", async () => {
	await rpc("show", { session: "ses_unsent", item: plan, beside: false })
	const other = join(server.home, "other")
	mkdirSync(other)
	const read = async () => (await rpc("read", { session: "ses_unsent" }, other)).body.output
	for (let tries = 0; !(await read()); tries++) {
		if (tries > 50) throw new Error("The plugin doesn't load")
		await Bun.sleep(100)
	}
	// What the plugin does when it starts goes on after its first answer.
	await Bun.sleep(1000)
	expect((await read()).sides[0].tabs[0].item).toEqual(plan)
})

/** A conversation with a new file on its display, and what is in that file. */
async function withNew(name: string) {
	const made = await server.call("POST", "session", { location: { directory: server.home } })
	const session = ((await made.json()) as { data: { id: string } }).data.id
	const path = `.projectile/new/${name}`
	mkdirSync(join(server.home, ".projectile/new"), { recursive: true })
	writeFileSync(join(server.home, path), name)
	await rpc("show", { session, item: { kind: "file", path }, beside: false })
	return { session, path, isThere: () => existsSync(join(server.home, path)) }
}
async function until(holds: () => Promise<boolean> | boolean) {
	for (let tries = 0; !(await holds()); tries++) {
		if (tries > 100) throw new Error(`It doesn't happen: ${holds}`)
		await Bun.sleep(50)
	}
}
const trash = async () => (await rpc("trash", {})).body.output.files as { id: string; path: string; until?: number }[]

test("a new file goes to the trash with its conversation and comes back", async () => {
	const [linked, archived, deleted] = [await withNew("Linked.md"), await withNew("Archived.md"), await withNew("Deleted.md")]
	// The tracker isn't there yet, so nobody can say that nothing leads to a file.
	for (const { session } of [linked, archived]) await server.call("PATCH", `session/${session}`, { archived: true })
	await server.call("DELETE", `session/${deleted.session}`)
	await Bun.sleep(500)
	expect([linked, archived, deleted].map((one) => one.isThere())).toEqual([true, true, true])

	const tracker = new Tracker()
	try {
		tracker.save("user", "project_1", 0, { name: "Lamps", directory: server.home, state: "active" })
		tracker.save("user", "project_2", 0, { name: "Boats", directory: "/work/boats", state: "active" })
		tracker.save("user", "report_1", 0, { project: "project_1", now: "The lamps are drawn in .projectile/new/Linked.md." })
		// Another project has files of the same names.
		tracker.save("user", "issue_1", 0, { project: "project_2", title: "Boats", description: ".projectile/new/Archived.md" })
		mkdirSync(join(server.home, ".local/share/projectile-committing"), { recursive: true })
		writeFileSync(join(server.home, ".local/share/projectile-committing/tracker.json"), JSON.stringify(tracker.access), { mode: 0o600 })
		// A conversation begins with its first message. Until then OpenCode doesn't know the one that the window shows.
		const draft = ".projectile/new/Draft.md"
		writeFileSync(join(server.home, draft), "words")
		await rpc("show", { session: "ses_draft", item: { kind: "file", path: draft }, beside: false })
		const last = await withNew("Last.md")
		await server.call("DELETE", `session/${last.session}`)
		await until(() => !archived.isThere() && !deleted.isThere() && !last.isThere())
		expect([linked.isThere(), existsSync(join(server.home, draft))]).toEqual([true, true])
		expect((await rpc("keep", { session: "ses_draft", path: draft })).body.output).toEqual({ path: "Draft.md" })
		expect((await rpc("read", { session: "ses_draft" })).body.output.sides[0].tabs[0].item.path).toBe("Draft.md")
		const files = await trash()
		expect(files.map(({ path }) => path).sort()).toEqual([archived.path, deleted.path, last.path].sort())
		expect(files.some((file) => "until" in file)).toBe(false)
		const { output } = (await rpc("told", { ids: files.map(({ id }) => id) })).body
		for (const { until } of output.files) expect(Math.abs(until - Date.now() - 7 * 24 * 60 * 60_000)).toBeLessThan(60_000)

		expect((await rpc("trash", {})).body.output.new).toEqual([{ path: linked.path, linked: "a report" }])

		await server.call("PATCH", `session/${archived.session}`, { archived: false })
		await until(archived.isThere)
		const { id } = files.find(({ path }) => path === deleted.path)!
		expect((await rpc("back", { session: archived.session, id })).body.output).toEqual({ path: deleted.path })
		expect(deleted.isThere()).toBe(true)
		expect((await rpc("back", { session: archived.session, id })).body.message).toContain("isn't in the trash any more")
		expect((await trash()).map(({ path }) => path)).toEqual([last.path])
	} finally {
		await tracker.stop()
	}
})

test("a document is offered again once the user wrote in it or kept it, and goes along with its name", async () => {
	const recent = async () => {
		for (let tries = 0; ; tries++) {
			const { files, looking } = (await rpc("recent", {})).body.output
			if (!looking || tries > 50) return files.map(({ path }: { path: string }) => path) as string[]
			await Bun.sleep(100)
		}
	}
	const [session, path] = ["ses_writes", "written.md"]
	writeFileSync(join(server.home, path), "# Written")
	await rpc("show", { session, item: { kind: "file", path }, beside: false })
	await rpc("typing", { session, path, until: 0 })
	// To look at it isn't enough: whoever goes through the files of the project opens many.
	expect(await recent()).not.toContain(path)
	await rpc("typing", { session, path, until: Date.now() + 1000 })
	expect(await recent()).toContain(path)
	await rpc("rename", { session, path, name: "again.md" })
	expect(await recent()).toContain("again.md")
	const fresh = await withNew("Fresh.md")
	expect(await recent()).toContain(fresh.path)
	await rpc("keep", { session: fresh.session, path: fresh.path })
	expect(await recent()).toContain("Fresh.md")
	expect(await recent()).not.toContain(fresh.path)
})

test("a new file that is kept moves into the project, and its tab with it", async () => {
	const { session, path } = await withNew("Kept.md")
	const before = (await rpc("read", { session })).body.output
	expect((await rpc("keep", { session, path })).body.output).toEqual({ path: "Kept.md" })
	expect(readFileSync(join(server.home, "Kept.md"), "utf8")).toBe("Kept.md")
	const [side] = before.sides
	const moved = { ...before, revision: before.revision + 1, sides: [{ ...side, tabs: [{ ...side.tabs[0], item: { kind: "file", path: "Kept.md" } }] }] }
	expect((await rpc("read", { session })).body.output).toEqual(moved)
	expect((await rpc("keep", { session, path: "Kept.md" })).body.message).toContain("in the project already")
})

// The last one, because the others have another server then.
test("the tabs of the user and of an agent are there again after the server was killed", async () => {
	const made = await server.call("POST", "session", { location: { directory: server.home } })
	const begun = ((await made.json()) as { data: { id: string } }).data.id
	const items = [plan, { kind: "file", path: "notes.md" }, { kind: "folder", path: "" }, { kind: "changes", since: "last_commit" }]
	// One has begun, and the other has no message yet.
	const before: unknown[] = []
	for (const session of [begun, "ses_not_begun"]) {
		for (const item of items) await rpc("show", { session, item, beside: item.kind === "changes" })
		before.push((await rpc("read", { session })).body.output)
	}
	await server.killAndStart()
	for (const [at, session] of [begun, "ses_not_begun"].entries()) {
		expect((await rpc("read", { session })).body.output).toEqual(before[at])
		expect(tabs(before[at] as Canvas)).toHaveLength(4)
	}
	// What the plugin does when it starts goes on after its first answer.
	await Bun.sleep(1000)
	expect((await rpc("read", { session: "ses_not_begun" })).body.output).toEqual(before[1])
}, 60_000)
