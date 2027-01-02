// Requests for permission that nobody answers, with a real server and a short time. The time itself is in lapses.test.ts.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { rules } from "./modes.ts"
import { until, World } from "./stand-ins.ts"

const LIMIT = 60_000
let world: World
beforeAll(async () => {
	world = await World.start({ request_minutes: 0.05, check_every_seconds: 1, nudges: 1 })
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const rpc = (method: string, input: object) => world.call("POST", `rpc/projectile-committing.tasks/${method}?location%5Bdirectory%5D=${encodeURIComponent(world.home)}`, { input })
const told = async () => (await rpc("requests", {})).output as { waits: { id: string; until: number }[]; denied: any[] }
const deniedIn = async (root: string) => (await told()).denied.filter((one) => one.root === root)
const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const shell = (command: string) => ({ tools: [{ name: "shell", input: { command, description: "x" } }] })
const done = { tools: [{ name: "task_end", input: { state: "done", summary: "It is there.", check: "I checked." } }] }
const asking = { permissions: [{ action: "*", resource: "*", effect: "ask" }] }
const state = async (id: string) => (await world.task(id)).fields.state
const started = async (coordinator: string, goal: string) => /task_[0-9a-f]+/.exec(await world.use(coordinator, "task_start", { goal, permissions: "ask_first", where: "folder", why: "x" }))![0]
const AWAY = "didn't answer within"

test("a Worker goes on with the rest, stays put, and does the step once after a late yes", async () => {
	const { folder } = await world.project("late")
	const coordinator = await world.session(folder)
	world.work("Light it", shell("touch lit"), { text: "I wait for the lamp." })
	const id = await started(coordinator, "Light it")
	const worker = (await world.task(id)).fields.session!
	await until("the card to say until when", async () => (await told()).waits.length === 1)
	expect(Math.abs((await told()).waits[0]!.until - Date.now())).toBeLessThan(4000)
	await until("it to be denied", async () => (await deniedIn(worker)).length === 1)
	expect((await world.steps(worker)).at(-1).state.error.message).toContain(AWAY)
	await until("the Worker to stay put", async () => (await world.events(id)).some(({ text }) => text.endsWith("waits for you")))
	expect(await state(id)).toBe("needs_user")

	// Nobody asks it, and it asks nobody.
	await world.idle(worker)
	const calls = world.calls.length
	await Bun.sleep(4000)
	expect(world.calls.length - calls).toBeLessThanOrEqual(1)
	expect(await state(id)).toBe("needs_user")
	expect((await heard(worker)).some((text) => text.includes("is still open"))).toBe(false)
	expect((await heard(coordinator)).filter((text) => text.includes("waits for the user, who is away"))).toHaveLength(1)

	const [one] = await deniedIn(worker)
	expect(one).toMatchObject({ session: worker, root: worker, action: "shell", about: "touch lit", same: true })
	world.answer("The user is back and allows", shell("touch lit"), shell("touch lit "), done)
	expect((await rpc("answer", { id: one.id, allow: true })).output.denied.filter((other: any) => other.root === worker)).toEqual([])
	await until("the step", () => existsSync(join(folder, "lit")))
	// Anything else is asked about, also when it differs by a blank.
	await until("the next to be asked about", async () => (await world.call("GET", `session/${worker}/permission`)).data.length === 1)
	const [request] = (await world.call("GET", `session/${worker}/permission`)).data ?? []
	await world.call("POST", `session/${worker}/permission/${request.id}/reply`, { decision: "once" })
	await until("the task to be done", async () => (await state(id)) === "done")
	expect((await rpc("answer", { id: one.id, allow: true })).output).toBeUndefined()
}, LIMIT)

test("no has the Worker end its task, and one that says it failed still waits for the user", async () => {
	const { folder } = await world.project("no")
	const coordinator = await world.session(folder)
	world.work("Paint it", shell("touch paint"), { tools: [{ name: "task_end", input: { state: "failed", summary: "Nobody let me." } }] })
	const id = await started(coordinator, "Paint it")
	const worker = (await world.task(id)).fields.session!
	await until("it to be denied", async () => (await deniedIn(worker)).length === 1)
	await world.idle(worker)
	expect(await state(id)).toBe("needs_user")
	world.answer("The user is back and says no", done)
	await rpc("answer", { id: (await deniedIn(worker))[0].id, allow: false })
	await until("it to end after the no", async () => (await state(id)) === "done")

	// Otherwise its last word takes the next answer with the same cue.
	await world.idle(worker)
	world.work("Scrub it", shell("touch scrubbed"))
	world.answer("The user is back and says no", done)
	const other = await started(coordinator, "Scrub it")
	const second = (await world.task(other)).fields.session!
	await until("the other to stay put", async () => (await state(other)) === "needs_user" && (await deniedIn(second)).length === 1 && (await world.events(other)).some(({ text }) => text.endsWith("waits for you")))
	await rpc("answer", { id: (await deniedIn(second))[0].id, allow: false })
	await until("the other to end", async () => (await state(other)) === "done")
	expect(existsSync(join(folder, "scrubbed"))).toBe(false)
	expect(await deniedIn(second)).toEqual([])
}, LIMIT)

test("a Coordinator goes on too, asks for the same in vain, and does what the user allows late", async () => {
	const { folder } = await world.project("coordinator")
	const session = await world.session(folder, "builder", asking)
	await world.say(session, shell("touch one"), shell("touch one"), shell("touch two"))
	await until("both to be denied", async () => (await deniedIn(session)).length === 2)
	await world.idle(session)
	expect((await world.steps(session)).map(({ state }) => state.error?.message.includes(AWAY))).toEqual([true, true, true])
	const both = await deniedIn(session)
	expect(both.map(({ about }) => about)).toEqual(["touch one", "touch two"])
	world.answer("The user is back and allows", shell("touch two"))
	await rpc("answer", { id: both[1].id, allow: true })
	await until("the step", () => existsSync(join(folder, "two")))
	expect(existsSync(join(folder, "one"))).toBe(false)
}, LIMIT)

test("several requests of one message are denied together, and a script that changed is asked about anew", async () => {
	const { folder } = await world.project("several", { "go.sh": "touch went\n" })
	const session = await world.session(folder, "builder", asking)
	await world.say(session, { tools: [...shell("bash go.sh").tools, ...shell("touch beside").tools] })
	await until("both to be denied", async () => (await deniedIn(session)).length === 2)
	writeFileSync(join(folder, "go.sh"), "touch elsewhere\n")
	world.answer("The user is asked once more", shell("bash go.sh"))
	await rpc("answer", { id: (await deniedIn(session)).find(({ about }) => about === "bash go.sh").id, allow: true })
	await until("the new request", async () => (await world.call("GET", `session/${session}/permission`)).data.length === 1)
	expect(existsSync(join(folder, "elsewhere"))).toBe(false)
	const [request] = (await world.call("GET", `session/${session}/permission`)).data ?? []
	await world.call("POST", `session/${session}/permission/${request.id}/reply`, { decision: "reject" })
}, LIMIT)

test("a subagent's request stands with the Worker that started it", async () => {
	const { id: project, folder } = await world.project("helper")
	await world.session(folder, "coordinator", { metadata: { "projectile-committing-mode": "full_access" }, permissions: rules("full_access", await world.rulesOf(folder, "coordinator")) })
	world.work("Send help", { tools: [{ name: "subagent", input: { agent: "general", description: "Help", prompt: "Touch the helper's lamp" } }] })
	world.answer("Touch the helper's lamp", shell("touch helped"), { text: "It wasn't done: the user is away." })
	// The roles of this project have no subagents, but the user can take another agent.
	const id = "task_helper"
	await world.save(id, { project, goal: "Send help", agent: "build", permissions: "ask_first", check: "", place: { folder }, position: 1, state: "working" })
	await until("its Worker", async () => (await world.task(id)).fields.session !== undefined)
	const worker = (await world.task(id)).fields.session!
	// Starting a subagent is asked about as well in this mode.
	const pending = async () => (await world.call("GET", `session/${worker}/permission`)).data ?? []
	await until("the first request", async () => (await pending()).length > 0)
	await world.call("POST", `session/${worker}/permission/${(await pending())[0].id}/reply`, { decision: "once" })
	await until("the helper's to be denied", async () => (await deniedIn(worker)).length === 1)
	const [one] = await deniedIn(worker)
	expect(one).toMatchObject({ about: "touch helped", root: worker })
	expect(one.session).not.toBe(worker)
	await until("the Worker to stay put", async () => (await world.events(id)).some(({ text }) => text.endsWith("waits for you")))
	world.answer("The user is back and allows", shell("touch helped"), done)
	await rpc("answer", { id: one.id, allow: true })
	await until("the step", () => existsSync(join(folder, "helped")))
	await until("the task to be done", async () => (await state(id)) === "done")
}, LIMIT)

test("a late yes lets no step of a script run unasked", async () => {
	const { folder } = await world.project("script")
	const session = await world.session(folder, "builder", asking)
	const both = { tools: [{ name: "execute", input: { code: `return await Promise.allSettled([1, 2].map(() => tools.shell({ command: "touch twice", description: "x" })))` } }] }
	const waiting = async () => (await world.call("GET", `session/${session}/permission`)).data as any[]
	await world.say(session, both)
	await until("both requests", async () => (await waiting()).length === 2)
	// OpenCode names both by the script.
	expect(new Set((await waiting()).map(({ source }) => source.id)).size).toBe(1)
	await until("both to be denied", async () => (await deniedIn(session)).length === 2)
	const lines = await deniedIn(session)
	expect(lines.map(({ same }) => same)).toEqual([false, false])
	world.answer("The user is asked once more", both)
	await rpc("answer", { id: lines[0].id, allow: true })
	await until("both to be asked about again", async () => (await waiting()).length === 2)
	expect(existsSync(join(folder, "twice"))).toBe(false)
	await world.call("POST", `session/${session}/permission/${(await waiting())[0].id}/reply`, { decision: "reject" })
}, LIMIT)

test("what is forbidden stays forbidden after a yes", async () => {
	const { folder } = await world.project("forbidden")
	const session = await world.session(folder, "builder", asking)
	await world.say(session, shell("touch gone"))
	await until("it to be denied", async () => (await deniedIn(session)).length === 1)
	await world.call("PATCH", `session/${session}`, { permissions: [{ action: "shell", resource: "*", effect: "deny" }] })
	world.answer("The user is back and allows", shell("touch gone"))
	await rpc("answer", { id: (await deniedIn(session))[0].id, allow: true })
	await until("the second try", async () => (await world.steps(session)).length === 2 && (await world.steps(session))[1].state.status === "error")
	expect(existsSync(join(folder, "gone"))).toBe(false)
}, LIMIT)

test("a request is denied while no window asks for anything", async () => {
	const { folder } = await world.project("closed")
	const session = await world.session(folder, "builder", asking)
	await world.say(session, shell("touch unseen"), { text: "I go on with the rest." })
	await world.idle(session)
	expect((await world.steps(session)).at(-1).state.error.message).toContain(AWAY)
	expect(await deniedIn(session)).toMatchObject([{ about: "touch unseen", same: true }])
}, LIMIT)

test("after a restart the line stays, and a yes has the agent ask once more", async () => {
	const { folder } = await world.project("restart")
	const session = await world.session(folder, "builder", asking)
	await world.say(session, shell("touch before"))
	await until("it to be denied", async () => (await deniedIn(session)).length === 1)
	await world.kill()
	await world.serve()
	// The plugin starts when somebody asks.
	await until("the line", async () => (await rpc("requests", {})).output !== undefined)
	expect(await deniedIn(session)).toMatchObject([{ about: "touch before", same: false }])
	world.answer("The user is asked once more", shell("touch before"))
	await rpc("answer", { id: (await deniedIn(session))[0].id, allow: true })
	await until("the request", async () => (await told()).waits.length === 1)
	const [request] = (await world.call("GET", `session/${session}/permission`)).data ?? []
	await world.call("POST", `session/${session}/permission/${request.id}/reply`, { decision: "once" })
	await until("the step", () => existsSync(join(folder, "before")))
}, LIMIT)
