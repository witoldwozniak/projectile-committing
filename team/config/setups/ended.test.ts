// Automations of tasks that end, with the team's real settings: the plugin for tasks, its Workers and the tracker. What it is
// like in detail, and for each kind of automation, is in holding.test.ts.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { until, World } from "../tasks/stand-ins.ts"

const LIMIT = 90_000
let world: World
beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.5 })
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const FREE = { permissions: [{ action: "*", resource: "*", effect: "allow" }], metadata: { "projectile-committing-mode": "full_access" } }
const create = (name: string, command: string) => ({ tools: [{ name: "execute", input: { code: `return await tools.automation.create(${JSON.stringify({ name, trigger: { type: "every", every: "1 minute" }, action: { type: "shell", command } })})` } }] })
const slow = { tools: [{ name: "shell", input: { command: "sleep 60", description: "Work" } }] }
const done = { tools: [{ name: "task_end", input: { state: "done", summary: "It is there.", check: "I checked." } }] }
const lines = (file: string) => (existsSync(file) ? readFileSync(file, "utf8").split("\n").length - 1 : 0)

let said = 0
/** The user changes a task in the window. A stop or a start is an event in their name, too. */
async function change(id: string, fields: object, what?: string) {
	for (;;) {
		const now = await world.task(id)
		if (what) await world.save(`event_user${++said}`, { project: now.fields.project, task: id, who: "user", what, text: "The user did it", at: Date.now() })
		if (await world.save(id, { ...now.fields, ...fields }, now.revision).catch((problem) => (String(problem).includes("conflict") ? undefined : Promise.reject(problem)))) return
	}
}

async function run(id: string) {
	await world.call("POST", `experimental/automation/${id}/run`)
	await Bun.sleep(1500)
}

/** A task whose Worker makes an automation, and then goes on with `then`. */
async function working(name: string, then: object) {
	const { folder } = await world.project(name)
	const coordinator = await world.session(folder, "coordinator", FREE)
	const goal = `Work on ${name}`
	const beats = join(folder, "beats")
	world.work(goal, create(`Beat of ${name}`, `echo x >> ${beats}`) as any, then as any)
	await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
	const task = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
	let automation: any
	await until("the automation", async () => (automation = (await world.call("GET", "experimental/automation")).data.find((one: any) => one.name === `Beat of ${name}`)) !== undefined)
	return { folder, coordinator, beats, task: task.id as string, worker: task.fields.session as string, automation: automation.id as string }
}

test("it runs while the task does, and not after the user stopped it, and the user is told once", async () => {
	const { folder, coordinator, worker, beats, task, automation } = await working("stopped", slow)
	await run(automation)
	expect(lines(beats)).toBe(1)
	// One of a conversation without a task.
	const conversation = await world.session(folder, "builder", FREE)
	await world.say(conversation, create("Own", `echo x >> ${join(folder, "own")}`) as any)
	let own: any
	await until("the other one", async () => (own = (await world.call("GET", "experimental/automation")).data.find((one: any) => one.name === "Own")) !== undefined)
	await change(task, { state: "failed" }, "failed")
	await run(automation)
	await run(own.id)
	expect([lines(beats), lines(join(folder, "own"))]).toEqual([1, 1])
	const events = async () => (await world.records<any>("event")).filter(({ fields }) => fields.text.startsWith('The automation "Beat of stopped" is held back.'))
	await until("the event", async () => (await events()).length > 0)
	await run(automation)
	await Bun.sleep(6000)
	expect((await events()).map(({ fields }) => fields)).toEqual([expect.objectContaining({ what: "asked", who: { agent: worker }, leads_to: { session: worker }, why: expect.stringContaining(`It would run every 1 minute: echo x >> ${beats}`) })])
	// The Coordinator isn't woken for it. It reads it with its next turn, and then the conversation shows it too.
	const notices = async () => (await world.messages(coordinator)).filter(({ text }) => text?.startsWith('The automation "Beat of stopped" is held back.'))
	expect(await notices()).toEqual([])
	await world.say(coordinator, { text: "Hello" })
	await until("the notice", async () => (await notices()).length > 0)
	expect((await notices()).map(({ text }) => text)).toEqual([expect.stringContaining('The Worker of the task "Work on stopped" made it.')])
	// Not after a kill either.
	await world.kill()
	await world.serve()
	await run(automation)
	expect(lines(beats)).toBe(1)
}, LIMIT)

test("nor after the Worker ended it, the user put it back, removed it, gave it to another or took rights away", async () => {
	const ways: Record<string, (task: string) => Promise<unknown>> = {
		finished: async () => {},
		later: (task) => change(task, { state: "next" }),
		removed: async (task) => (world.tracker!.records.delete(task), world.tracker!.revision++),
		given: async (task) => {
			const { session } = (await world.task(task)).fields
			world.work("Work on given", slow as any)
			await change(task, { state: "failed" }, "failed")
			await until("the end of the first", async () => !(await world.active()).includes(session!))
			await change(task, { agent: "reviewer", state: "working" }, "started")
			await until("another Worker", async () => (await world.task(task)).fields.session !== session)
		},
		lowered: (task) => change(task, { permissions: "ask_first" }),
	}
	for (const [name, end] of Object.entries(ways)) {
		const { beats, task, automation } = await working(name, name === "finished" ? done : slow)
		if (name !== "finished") {
			await run(automation)
			expect([name, lines(beats)]).toEqual([name, 1])
		} else await until("the end", async () => (await world.task(task)).fields.state === "done")
		const before = lines(beats)
		await end(task)
		await run(automation)
		expect([name, lines(beats), (await world.call("GET", `experimental/automation/${automation}`)).data.lastOutput]).toEqual([name, before, expect.stringContaining("held back until you let it go on")])
		await change(task, { state: "failed" }, "failed").catch(() => {})
	}
}, LIMIT)

test("what the user lets go on is held back again at the next limit and the next end, also when all of it is quick", async () => {
	const { folder, beats, task, automation } = await working("again", slow)
	const rpc = (method: string, input: object) => world.call("POST", `rpc/projectile-committing.setups/${method}?location%5Bdirectory%5D=${encodeURIComponent(folder)}`, { input })
	/** The page as it is right after it asked, and a click on it. */
	const page = async () => {
		const found = (await rpc("look", {})).output?.held
		const { id, runs, to, when, why, mark } = found?.find(({ id }: { id: string }) => id === automation) ?? expect.unreachable(JSON.stringify(found))
		return { id, runs, to, when, why, mark }
	}
	let before: object | undefined
	const steps: Record<string, () => Promise<unknown>> = {
		"accept_edits": () => change(task, { permissions: "accept_edits" }),
		"ask_first": () => change(task, { permissions: "ask_first" }),
		"the stop": () => change(task, { state: "failed" }, "failed"),
		"a start and a stop right after it": async () => {
			await change(task, { state: "working" }, "started")
			await change(task, { state: "failed" }, "failed")
		},
	}
	let ran = 0
	for (const [name, step] of Object.entries(steps)) {
		await step()
		await run(automation)
		expect([name, lines(beats)]).toEqual([name, ran])
		// The page of the step before says yes to something else.
		if (before) expect([name, await rpc("let_go", before)]).toEqual([name, expect.objectContaining({ message: expect.stringContaining("changed since") })])
		before = await page()
		const answer = await rpc("let_go", before)
		await run(automation)
		expect([name, lines(beats), answer]).toEqual([name, ++ran, expect.anything()])
	}
}, LIMIT)
