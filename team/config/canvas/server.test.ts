// The canvas as the window meets it: over HTTP, on OpenCode itself. The window's side is in crates/display.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { TestServer } from "../test-server.ts"

let server: TestServer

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
	expect(await rpc("read", { session })).toEqual({ status: 200, body: { output: { revision: 0, next: 1, root: null } } })
	await rpc("show", { session, file: "plan.md" })
	const both = await rpc("show", { session, file: "notes.md" })
	const [first, second] = [{ kind: "pane", id: "1", shown: 1, file: "plan.md" }, { kind: "pane", id: "2", shown: 2, file: "notes.md" }]
	expect(both.body.output).toEqual({ revision: 2, next: 4, root: { kind: "split", id: "3", along: "row", ratio: 0.5, first, second } })
	expect((await rpc("resize", { session, split: "3", ratio: 0.3 })).body.output.root.ratio).toBe(0.3)
	expect((await rpc("close", { session, pane: "1" })).body.output.root).toEqual(second)
	expect((await rpc("read", { session })).body.output.revision).toBe(4)
})

test("what can't be done is refused with its reason", async () => {
	const session = "ses_refused"
	const outside = await rpc("show", { session, file: "/etc/hostname" })
	expect([outside.status, outside.body.type]).toEqual([400, "refused"])
	expect(outside.body.message).toContain("outside the project")
	expect((await rpc("close", { session, pane: "1" })).body.message).toBe("There is no pane 1: the canvas is empty.")
	expect((await rpc("resize", { session, split: "1", ratio: 2 })).body.type).toBe("rpc.invalid_input")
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
	await rpc("show", { session: "ses_heard", file: "plan.md" })
	const { type, data } = await heard
	stop.abort()
	expect(type).toBe("rpc.command-center.canvas.changed")
	expect(data).toEqual({ session: "ses_heard", canvas: { revision: 1, next: 2, root: { kind: "pane", id: "1", shown: 1, file: "plan.md" } } })
})

test("the canvas of a deleted conversation is forgotten", async () => {
	const made = await server.call("POST", "session", { location: { directory: server.home } })
	const session = ((await made.json()) as { data: { id: string } }).data.id
	await rpc("show", { session, file: "plan.md" })
	await server.call("DELETE", `session/${session}`)
	for (let tries = 0; (await rpc("read", { session })).body.output.root; tries++) {
		if (tries > 50) throw new Error("It's still there")
		await Bun.sleep(20)
	}
})

test("the canvas of a conversation deleted earlier is forgotten when the next project loads", async () => {
	const made = await server.call("POST", "session", { location: { directory: server.home } })
	const session = ((await made.json()) as { data: { id: string } }).data.id
	await rpc("show", { session, file: "plan.md" })
	// Nobody has a conversation like this one, as if it had been deleted while no project was loaded.
	await rpc("show", { session: "ses_gone", file: "plan.md" })
	const other = join(server.home, "other")
	mkdirSync(other)
	for (let tries = 0; (await rpc("read", { session: "ses_gone" }, other)).body.output?.root !== null; tries++) {
		if (tries > 50) throw new Error("It's still there")
		await Bun.sleep(100)
	}
	expect((await rpc("read", { session })).body.output.root.file).toBe("plan.md")
})
