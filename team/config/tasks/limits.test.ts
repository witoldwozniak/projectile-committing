// The limits and the times out of opencode.json, with short ones.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { writeFileSync } from "node:fs"
import { until, World } from "./stand-ins.ts"

const LIMIT = 60_000
let world: World
beforeAll(async () => {
	world = await World.start({ starts_an_hour: 2, report_after_idle_minutes: 0.05, report_every_minutes: 0.5, check_every_seconds: 1, answer_minutes: 0.05 })
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const done = { tools: [{ name: "task_end", input: { state: "done", summary: "It is there.", check: "I checked." } }] }

test("a report is asked for once after the work, and not when nothing happened since the last", async () => {
	const { id: project, folder } = await world.project("idle")
	const quiet = await world.session((await world.project("nothing")).folder)
	const coordinator = await world.session(folder)
	world.work("Light it", done)
	world.answer("It is time to say how the project stands", { tools: [{ name: "project_report", input: { now: "It is lit.", waits: "", next: "Nothing." } }] })
	await world.use(coordinator, "task_start", { goal: "Light it", where: "folder", why: "x" })
	await until("the report", async () => (await world.records("report")).some(({ fields }) => fields.project === project))
	await Bun.sleep(5000)
	expect((await heard(coordinator)).filter((text) => text.includes("It is time to say"))).toHaveLength(1)
	expect(await heard(quiet)).toEqual([])
}, LIMIT)

test("one Coordinator can't have Workers begin or go on without end", async () => {
	const { folder } = await world.project("limited")
	const coordinator = await world.session(folder)
	world.work("Begin", done)
	const id = /task_[0-9a-f]+/.exec(await world.use(coordinator, "task_start", { goal: "Begin", where: "folder", why: "x" }))![0]
	await until("the first", async () => (await world.task(id)).fields.state === "done")
	expect(await world.use(coordinator, "task_go_on", { task: id, text: "Go on" })).toContain("goes on with the task")
	for (const [tool, input] of [["task_go_on", { task: id, text: "Go on" }], ["task_start", { goal: "Another", where: "folder", why: "x" }]] as const) expect(await world.use(coordinator, tool, input)).toContain("2 is the limit")
	expect(await world.records("task")).not.toContainEqual(expect.objectContaining({ fields: expect.objectContaining({ goal: "Another" }) }))
	// Neither goes around what Delivery holds back.
	const other = await world.session(folder)
	const worker = (await world.task(id)).fields.session!
	if (world.tracker) writeFileSync(world.data("delivery.json"), JSON.stringify({ held: { [["between", ...[other, worker].sort()].join(" ")]: { since: 1, stopped: false } } }))
	if (world.tracker) expect(await world.use(other, "task_go_on", { task: id, text: "Go on" })).toContain("held back until the user decides")
}, LIMIT)

test("a Worker whose question nobody answers is told so, and not asked whether it is done", async () => {
	const { folder } = await world.project("unanswered")
	const [one, two] = [await world.session(folder), await world.session(folder)]
	world.work("Say nothing back", done)
	const silent = /task_[0-9a-f]+/.exec(await world.use(one, "task_start", { goal: "Say nothing back", where: "folder", why: "x" }))![0]
	await until("the silent one", async () => (await world.task(silent)).fields.state === "done")
	world.work("Ask it", { tools: [{ name: "message_send", input: { to: (await world.task(silent)).fields.session!, text: "Well?" } }] })
	world.answer("No answer came from", done)
	const id = /task_[0-9a-f]+/.exec(await world.use(two, "task_start", { goal: "Ask it", where: "folder", why: "x" }))![0]
	await until("it to go on without", async () => (await world.task(id)).fields.state === "done")
	expect((await heard((await world.task(id)).fields.session!)).some((text) => text.includes("is still open"))).toBe(false)
}, LIMIT)
