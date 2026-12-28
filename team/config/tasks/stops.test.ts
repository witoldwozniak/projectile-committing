// What the user says about a task holds against everybody and across restarts: their stop and start, which are events in their own
// name, and their setting "Threads go on after a restart".

import { afterAll, beforeAll, expect, test } from "bun:test"
import { rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { until, World } from "./stand-ins.ts"

const LIMIT = 60_000
let world: World
beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.5, restarts_a_day: 3 })
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const slow = { tools: [{ name: "shell", input: { command: "sleep 30", description: "Work" } }] }
const done = { tools: [{ name: "task_end", input: { state: "done", summary: "It is there.", check: "I checked." } }] }
const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const state = async (id: string) => (await world.task(id)).fields.state
const runs = async (session: string) => (await world.active()).includes(session)

let said = 0
/** The event that the user's window writes before it changes a task. */
const says = async (task: string, what: string) => world.save(`event_user${++said}`, { project: (await world.task(task)).fields.project, task, who: "user", what, text: "The user did it", at: Date.now() })

/** A task whose Worker is in the middle of a command. */
async function busy(name: string) {
	const { folder } = await world.project(name)
	const coordinator = await world.session(folder)
	const goal = `Work on ${name}`
	world.work(goal, slow)
	await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
	const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
	await until("the command", async () => (await world.steps(fields.session)).at(-1)?.state.status === "running")
	return { id, coordinator, worker: fields.session as string }
}

/** An agent changes the task with the tracker's own tools. */
async function meddles(session: string, id: string, fields: object) {
	const { url, tokens } = world.tracker!.access
	const now = await world.task(id)
	const response = await fetch(`${url}/mcp`, {
		method: "POST",
		headers: { authorization: `Bearer ${tokens.agents}`, accept: "application/json, text/event-stream", "content-type": "application/json" },
		body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "save", arguments: { kind: "task", id, revision: now.revision, fields: { ...now.fields, ...fields } }, _meta: { "ai.opencode/sessionID": session } } }),
	})
	expect(((await response.json()) as any).result.isError).toBeFalsy()
}

test("the user's stop holds, also when an agent sets the task to working before anybody looked", async () => {
	const { id, coordinator, worker } = await busy("the stop")
	await says(id, "failed")
	const { revision, fields } = await world.task(id)
	await world.save(id, { ...fields, state: "failed" }, revision)
	await meddles(worker, id, { state: "working" })
	await until("the Worker to stop", async () => !(await runs(worker)))
	await until("the task to be put right", async () => (await state(id)) === "failed")
	expect((await world.events(id)).at(-1)).toMatchObject({ what: "decided", text: "Stays ended: Work on the stop", why: expect.stringContaining(`the agent ${worker} set it to "working"`) })
	await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
	for (const [name, input] of [["task_go_on", { text: "Go on" }], ["task_start", { why: "x" }]] as const) expect(await world.use(coordinator, name, { task: id, ...input })).toStartWith("Error")
	// Whatever the record says, also as the user's own save without their word.
	const stopped = await world.task(id)
	await world.save(id, { ...stopped.fields, state: "working" }, stopped.revision)
	await until("it to be put right again", async () => (await state(id)) === "failed")
	expect(await runs(worker)).toBe(false)
	// Their start has it go on.
	world.answer("The user has you go on", done)
	await says(id, "started")
	const again = await world.task(id)
	await world.save(id, { ...again.fields, state: "working" }, again.revision)
	await until("it to be done", async () => (await state(id)) === "done")
	expect((await world.task(id)).fields.session).toBe(worker)
}, LIMIT)

test("a stop whose window didn't get to the task is done by itself", async () => {
	const { id, worker } = await busy("half a stop")
	await says(id, "finished")
	await until("the Worker to stop", async () => !(await runs(worker)))
	// The window still has its time to do it itself.
	expect(await state(id)).not.toBe("done")
	await until("the task to say so", async () => (await state(id)) === "done")
	// Nothing was changed after it, so nobody is blamed.
	expect((await world.events(id)).map(({ what }) => what)).toEqual(["started", "finished"])
}, LIMIT)

test("no agent speaks in the user's name", async () => {
	const { id, worker } = await busy("no forgery")
	const { url, tokens } = world.tracker!.access
	const fields = { project: (await world.task(id)).fields.project, task: id, who: { agent: worker }, what: "failed", text: "Stop", at: Date.now() }
	const response = await fetch(`${url}/mcp`, {
		method: "POST",
		headers: { authorization: `Bearer ${tokens.agents}`, accept: "application/json, text/event-stream", "content-type": "application/json" },
		body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "save", arguments: { kind: "event", id: "event_forged", revision: 0, fields }, _meta: { "ai.opencode/sessionID": worker } } }),
	})
	expect(((await response.json()) as any).result.isError).toBeFalsy()
	await Bun.sleep(2000)
	expect([await runs(worker), await state(id)]).toEqual([true, "working"])
}, LIMIT)

test("nothing goes on after a restart when the user doesn't want that", async () => {
	const settings = join(world.home, ".config/projectile-committing/settings.json")
	const { id, coordinator, worker } = await busy("the setting")
	writeFileSync(settings, JSON.stringify({ go_on: false }))
	try {
		await world.kill()
		await world.serve()
		await world.sessions()
		await until("the task to wait", async () => (await state(id)) === "needs_user")
		await Bun.sleep(3000)
		expect(await runs(worker)).toBe(false)
		expect((await heard(worker)).some((text) => text.includes("OpenCode was ended"))).toBe(false)
		const asked = (await world.events(id)).filter(({ what }) => what === "asked")
		expect(asked).toHaveLength(1)
		expect(asked[0].why).toContain("“Threads go on after a restart” is off")
		// It isn't woken for it, and reads it in its next run.
		await world.use(coordinator, "task_list", {})
		expect((await heard(coordinator)).some((text) => text.includes(id) && text.includes("was cut off when OpenCode ended"))).toBe(true)
		// The user's own words have it go on.
		await world.say(worker, done)
		await until("it to be done", async () => (await state(id)) === "done")
	} finally {
		rmSync(settings)
	}
}, LIMIT)

test("a Worker goes on after each restart, up to the limit of a day", async () => {
	const { id, worker } = await busy("the restarts")
	for (let time = 1; time <= 4; time++) {
		if (time <= 3) world.answer("OpenCode was ended", slow)
		await world.kill()
		await world.serve()
		await world.sessions()
		if (time > 3) break
		await until(`restart ${time}`, async () => (await heard(worker)).filter((text) => text.includes("OpenCode was ended")).length === time && (await runs(worker)))
		await until("the command", async () => (await world.steps(worker)).at(-1)?.state.status === "running")
		expect(await state(id)).toBe("working")
	}
	await until("the task to be given up", async () => (await state(id)) === "failed")
	await until("the reason", async () => (await world.events(id)).at(-1)?.why?.includes("OpenCode ended 3 times within a day"))
}, 90_000)
