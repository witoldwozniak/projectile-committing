// What the user says about a task holds against everybody and across restarts: their stop and start, which are events in their own
// name, and their setting "Threads go on after a restart".

import { afterAll, afterEach, beforeAll, expect, test } from "bun:test"
import { existsSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { until, World } from "./stand-ins.ts"

const LIMIT = 60_000
let world: World
beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.5, restarts_a_day: 3, last_words_seconds: 4 })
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
const says = async (task: string, what: string, at = Date.now()) => world.save(`event_user${++said}`, { project: (await world.task(task)).fields.project, task, who: "user", what, text: "The user did it", at })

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

/** An agent calls one of the tracker's own tools. */
async function calls(session: string, name: string, words: object) {
	const { url, tokens } = world.tracker!.access
	const response = await fetch(`${url}/mcp`, {
		method: "POST",
		headers: { authorization: `Bearer ${tokens.agents}`, accept: "application/json, text/event-stream", "content-type": "application/json" },
		body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: words, _meta: { "ai.opencode/sessionID": session } } }),
	})
	const { result } = (await response.json()) as any
	expect(result.isError ? result.content[0].text : "").toBe("")
}

/** An agent changes the task with them. */
async function meddles(session: string, id: string, fields: object) {
	const now = await world.task(id)
	await calls(session, "save", { kind: "task", id, revision: now.revision, fields: { ...now.fields, ...fields } })
}

/** The user stops a task in the window. */
async function stops(id: string) {
	await says(id, "failed")
	for (;;) {
		const { revision, fields } = await world.task(id)
		// The plugin may change it in the same moment.
		if (await world.save(id, { ...fields, state: "failed" }, revision).catch((problem) => (String(problem).includes("conflict") ? undefined : Promise.reject(problem)))) return
	}
}

// A Worker that is still busy would go on after the restart of a later test, and take the answer that is meant for another one.
afterEach(async () => {
	for (const { id, fields } of await world.records<any>("task")) if (["working", "needs_user"].includes(fields.state)) await stops(id)
	await until("all Workers to stop", async () => (await world.active()).length === 0)
}, LIMIT)

test.each(["before", "after"] as const)("the user's stop holds, also when an agent sets the task to working %s anybody looked", async (when) => {
	const { id, coordinator, worker } = await busy(`the stop ${when}`)
	if (when === "before")
		await world.tracker!.unseen(async () => {
			await stops(id)
			await meddles(worker, id, { state: "working" })
		})
	else {
		await stops(id)
		await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
		await meddles(worker, id, { state: "working" })
	}
	await until("the Worker to stop", async () => !(await runs(worker)))
	await until("the task to be put right", async () => (await state(id)) === "failed")
	expect((await world.events(id)).at(-1)).toMatchObject({ what: "decided", text: `Stays ended: Work on the stop ${when}`, why: expect.stringContaining(`the agent ${worker} set it to "working"`) })
	await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
	for (const [name, input] of [["task_go_on", { text: "Go on" }], ["task_start", { why: "x" }]] as const) expect(await world.use(coordinator, name, { task: id, ...input })).toStartWith("Error")
	// Whatever the record says, also as the user's own save without their word.
	const stopped = await world.task(id)
	await world.save(id, { ...stopped.fields, state: "working" }, stopped.revision)
	await until("it to be put right again", async () => (await state(id)) === "failed")
	expect(await runs(worker)).toBe(false)
	if (when === "before") {
		// Nobody asked them anything about a task that they stopped.
		expect((await world.events(id)).filter(({ what }) => what === "asked")).toEqual([])
		// Nobody saw what else the user may have changed when they stopped it, so they are asked once.
		await starts(id)
		await until("the question", async () => (await world.events(id)).at(-1)?.what === "asked")
		expect((await world.events(id)).at(-1).why).toContain("A change of this task was missed")
		await until("the task to wait with its button", async () => (await state(id)) === "failed")
		expect(await runs(worker)).toBe(false)
	}
	// Their start has it go on.
	world.answer("The user has you go on", done)
	await starts(id)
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

test("what the user writes to a Worker right after they stopped its task gets its answer", async () => {
	// The window ends the Worker's run itself, and the plugin's next look comes any moment after that.
	for (const event of [true, false, true, false]) {
		const { id, worker } = await busy(`the words after stop ${++said}`)
		const step = (await world.steps(worker)).length
		if (event) await stops(id)
		else await world.save(id, { ...(await world.task(id)).fields, state: "failed" }, (await world.task(id)).revision)
		await world.call("POST", `session/${worker}/interrupt`)
		await world.say(worker, slow)
		const asked = async () => (await world.call("GET", `session/${worker}/permission`)).data as any[]
		await until("the user to be asked about its step", async () => (await asked()).length > 0)
		// By now it was looked at more than once.
		await until("the end to be told", async () => (await world.events(id)).length > 0)
		await Bun.sleep(1200)
		expect(await asked()).toHaveLength(1)
		await world.call("POST", `session/${worker}/permission/${(await asked())[0].id}/reply`, { decision: "reject", message: "No." })
		await world.idle(worker)
		expect((await world.steps(worker))[step]!.state).toMatchObject({ status: "error", error: { message: "No." } })
	}
}, LIMIT)

test("a stop that was seen holds without its event too", async () => {
	for (const written of [true, false]) {
		const { id, worker } = await busy(`the seen stop ${written}`)
		if (written) {
			const { id: event, revision } = (await says(id, "failed")) as any
			await until("the Worker to stop", async () => !(await runs(worker)))
			// The window takes it back.
			world.tracker!.records.delete(event)
			world.tracker!.revision++
			expect(revision).toBeGreaterThan(0)
		} else {
			const { revision, fields } = await world.task(id)
			await world.save(id, { ...fields, state: "failed" }, revision)
			await until("the Worker to stop", async () => !(await runs(worker)))
			await until("it to be written down", async () => (await world.events(id)).some(({ what }) => what === "failed"))
			await meddles(worker, id, { state: "working" })
		}
		await until("the task to say so", async () => (await state(id)) === "failed")
		expect((await world.events(id)).at(-1)).toMatchObject({ what: "decided", text: expect.stringContaining("Stays ended") })
	}
}, LIMIT)

/** The user starts a task in the window, with their own last changes. */
async function starts(id: string, fields: object = {}) {
	await says(id, "started")
	const now = await world.task(id)
	return world.save(id, { ...now.fields, ...fields, state: "working" }, now.revision)
}

test("a start that an agent's change crosses starts nothing, and the user is asked", async () => {
	const { id, coordinator, worker } = await busy("the crossed start")
	await stops(id)
	await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
	await world.tracker!.unseen(async () => {
		await starts(id)
		await meddles(coordinator, id, { position: 9 })
	})
	await until("the question", async () => (await world.events(id)).at(-1)?.what === "asked")
	await until("the task to wait with its button", async () => (await state(id)) === "failed")
	expect((await world.events(id)).at(-1).why).toContain(`the agent ${coordinator} changed this task just when you started it. It may say something else than what you saw.`)
	expect(await runs(worker)).toBe(false)
	expect(await world.use(coordinator, "task_go_on", { task: id, text: "Go on" })).toContain("Only the user can take it up again")
	// That start is answered, so an agent can't use it for one of its own.
	await meddles(coordinator, id, { state: "working" })
	await until("it to be put right", async () => (await state(id)) === "failed")
	expect(await runs(worker)).toBe(false)
	// Nothing that counts was changed, so the same Worker goes on when they press again.
	world.answer("The user has you go on", done)
	await starts(id)
	await until("it to be done", async () => (await state(id)) === "done")
	expect((await world.task(id)).fields.session).toBe(worker)

	// One that nobody has begun yet waits as a question.
	const fields = { project: (await world.task(id)).fields.project, goal: "Begin it", place: { folder: (await world.info(coordinator)).location.directory }, agent: "builder", check: "", state: "next", position: 1 }
	await world.save("task_firststart", fields)
	await until("the plugin to see it", async () => (await heard(coordinator)).some((text) => text.includes("task_firststart")))
	await world.tracker!.unseen(async () => {
		await starts("task_firststart")
		await meddles(coordinator, "task_firststart", { position: 4 })
	})
	await until("it to wait", async () => (await state("task_firststart")) === "needs_user")
	world.work("Begin it", done)
	await starts("task_firststart")
	await until("it to be done", async () => (await state("task_firststart")) === "done")
}, LIMIT)

test("an agent can't put back what the user takes away as they start", async () => {
	const { id: project, folder } = await world.project("the last word")
	const coordinator = await world.session(folder)
	for (const [name, old, own] of [["rights", { goal: "Work with rights", permissions: "full_access" }, { permissions: "ask_first" }], ["goal", { goal: "Work on the old goal" }, { goal: "Work on the new goal" }]] as const) {
		const id = `task_lastword${name}`
		world.work(old.goal, slow)
		await world.save(id, { project, place: { folder }, agent: "builder", check: "", state: "working", position: 1, ...old })
		await until("the Worker", async () => (await runs((await world.task(id)).fields.session ?? "")))
		const worker = (await world.task(id)).fields.session!
		const before = (await world.task(id)).fields
		await stops(id)
		await until("the Worker to stop", async () => !(await runs(worker)))
		await until("the plugin to be through", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
		await world.tracker!.unseen(async () => {
			await starts(id, own)
			await meddles(coordinator, id, Object.fromEntries(Object.keys(own).map((key) => [key, (before as any)[key]])))
		})
		await until("the question", async () => (await world.events(id)).at(-1)?.what === "asked")
		await Bun.sleep(1500)
		expect([name, await state(id), await runs(worker), (await world.task(id)).fields.session]).toEqual([name, "failed", false, worker])
		expect((await heard(worker)).some((text) => text.includes("The user has you go on"))).toBe(false)
	}
}, LIMIT)

test("the same Worker doesn't go on with rights that an agent put back, however long ago", async () => {
	const { id: project, folder } = await world.project("rights put back")
	const coordinator = await world.session(folder)
	for (const pause of [0, 1500]) {
		const [id, goal] = [`task_putback${pause}`, `Keep to it ${pause}`]
		world.work(goal, slow)
		await world.save(id, { project, goal, place: { folder }, agent: "builder", check: "", state: "working", position: 1, permissions: "full_access" })
		await until("the Worker", async () => runs((await world.task(id)).fields.session ?? ""))
		const worker = (await world.task(id)).fields.session!
		await stops(id)
		await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
		const { revision, fields } = await world.task(id)
		const changes = async () => {
			await world.save(id, { ...fields, permissions: "ask_first" }, revision)
			await Bun.sleep(pause)
			await meddles(coordinator, id, { permissions: "full_access" })
		}
		await (pause > 0 ? changes() : world.tracker!.unseen(changes))
		await Bun.sleep(pause)
		await starts(id)
		await until("the question", async () => (await world.events(id)).at(-1)?.what === "asked")
		await until("the task to wait", async () => (await state(id)) === "failed")
		const { why } = (await world.events(id)).at(-1)
		// What was seen of their own change is named, and what wasn't isn't claimed.
		// On a busy machine it may have been seen too late to say what it was. `random.test.ts` tries the names without a clock.
		if (pause > 0) expect(why).toMatch(/The permission mode is now “full_access”, and was “ask_first”\.|it may say something else than what you last wrote/)
		else expect(why).toContain("it may say something else than what you last wrote")
		expect(why).toContain("“full_access”")
		expect((await heard(worker)).some((text) => text.includes("The user has you go on"))).toBe(false)
		// Having read that, their start is their word.
		world.answer("The user has you go on", done)
		await starts(id)
		await until("it to be done", async () => (await state(id)) === "done")
	}
}, LIMIT)

test("whatever the order, nothing runs with what the user took away", async () => {
	const { id: project, folder } = await world.project("all orders")
	const coordinator = await world.session(folder)
	const old = (name: string) => ({ goal: `Old ${name}`, permissions: "full_access" })
	const own = (name: string) => ({ goal: `New ${name}`, permissions: "ask_first" })
	const kinds = ["event", "save", "rights", "goal", "both", "move"] as const
	type Move = (typeof kinds)[number]
	// The agent's change before, between and after the user's two, then any three changes after a start.
	const orders: Move[][] = (["rights", "goal", "both"] as const).flatMap((agent) => [[agent, "event", "save"], ["event", agent, "save"], ["event", "save", agent]] as Move[][])
	let seed = 5
	const below = (most: number) => Math.floor(((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648) * most)
	for (let more = 0; more < 6; more++) orders.push(["event", "save", ...Array.from({ length: 3 }, () => kinds[below(kinds.length)]!)])
	// Each of them twice: see below.
	orders.splice(0, orders.length, ...orders.flatMap((order) => [order, order]))

	const tasks = await Promise.all(
		orders.map(async (order, at) => {
			const [name, id] = [`${at}: ${order.join(", ")}`, `task_order${at}`]
			for (const { goal } of [old(name), own(name)]) world.work(goal, slow)
			await world.save(id, { project, place: { folder }, agent: "builder", check: "", state: "working", position: at, ...old(name) })
			return { order, name, id }
		}),
	)
	for (const { id } of tasks) await until("the Worker", async () => runs((await world.task(id)).fields.session ?? ""))
	const workers = new Map(await Promise.all(tasks.map(async ({ id }) => [id, (await world.task(id)).fields.session!] as const)))
	await Promise.all(tasks.map(({ id }) => stops(id)))
	for (const { id } of tasks) await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))

	const records = world.tracker!
	const change = (by: "user" | { agent: string }, id: string, fields: object) => {
		const now = records.records.get(id)!
		if (!("record" in records.save(by, id, now.revision, { ...now.fields, ...fields }))) throw new Error(`${id} wasn't changed.`)
	}
	const does = ({ name, id }: { name: string; id: string }, move: Move) => {
		const { goal, permissions } = old(name)
		if (move === "event") records.save("user", `event_user${++said}`, 0, { project, task: id, who: "user", what: "started", text: "The user did it", at: Date.now() })
		else if (move === "save") change("user", id, { ...own(name), state: "working" })
		else change({ agent: coordinator }, id, { rights: { permissions }, goal: { goal }, both: { goal, permissions }, move: { position: 99 } }[move])
	}
	// Half of them in one go, so that no look can come in between, and the others with looks between any two.
	for (const task of tasks.filter((_, at) => at % 2 === 0)) for (const move of task.order) does(task, move)
	for (let step = 0; step < 5; step++) {
		for (const task of tasks.filter((_, at) => at % 2 === 1)) if (task.order[step]) does(task, task.order[step]!)
		await Bun.sleep(700)
	}
	await Bun.sleep(5000)
	let began = 0
	for (const { name, id } of tasks) {
		const { session } = (await world.task(id)).fields
		const before = workers.get(id)!
		// It may be through with it already, so what it was told counts.
		expect([name, await runs(before), (await heard(before)).some((text) => text.includes("The user has you go on"))]).toEqual([name, false, false])
		if (session === workers.get(id)) continue
		began++
		await until(`${name}: its Worker`, async () => (await world.info(session!)) !== undefined)
		const { title, metadata } = await world.info(session!)
		expect([name, title, metadata["projectile-committing-mode"]]).toEqual([name, own(name).goal, "ask_first"])
	}
	// Where the user had the last word, it is carried out.
	expect(began).toBeGreaterThan(5)
}, LIMIT)

test("a restart in the middle doesn't make a crossed start count", async () => {
	const { id: project, folder } = await world.project("crossed and restarted")
	const coordinator = await world.session(folder)
	world.work("Work before the restart", slow)
	const fields = { project, goal: "Work before the restart", place: { folder }, agent: "builder", check: "", position: 1, permissions: "full_access" }
	await world.save("task_crossedrestart", { ...fields, state: "working" })
	const id = "task_crossedrestart"
	await until("the Worker", async () => runs((await world.task(id)).fields.session ?? ""))
	const worker = (await world.task(id)).fields.session!
	await stops(id)
	await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
	await world.kill()
	await starts(id, { permissions: "ask_first" })
	await meddles(coordinator, id, { permissions: "full_access" })
	await world.serve()
	await world.sessions()
	await until("the question", async () => (await world.events(id)).at(-1)?.what === "asked")
	await Bun.sleep(2000)
	expect([await runs(worker), await state(id)]).toEqual([false, "failed"])
	// They take the rights away once more, and that holds.
	world.work("Work before the restart", done)
	await starts(id, { permissions: "ask_first" })
	await until("a new Worker", async () => (await world.task(id)).fields.session !== worker)
	await until("its conversation", async () => (await world.info((await world.task(id)).fields.session!)) !== undefined)
	expect((await world.info((await world.task(id)).fields.session!)).metadata["projectile-committing-mode"]).toBe("ask_first")
}, LIMIT)

test("a stop that comes after the end leaves a finished task as it is", async () => {
	const { folder } = await world.project("too late")
	const coordinator = await world.session(folder)
	world.work("Be quick", done)
	await world.use(coordinator, "task_start", { goal: "Be quick", why: "x", where: "folder" })
	const { id } = (await world.records<any>("task")).find(({ fields }) => fields.goal === "Be quick")!
	await until("it to be done", async () => (await state(id)) === "done")
	// The window was closed before it could take its word back.
	const { id: event } = (await says(id, "failed")) as any
	await Bun.sleep(12_000)
	expect(await state(id)).toBe("done")
	// Nor does it fail when something else is changed in it later.
	await meddles(coordinator, id, { position: 9 })
	await Bun.sleep(2000)
	expect(await state(id)).toBe("done")
	expect((await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped"))).toBe(false)
	expect((await world.events(id)).map(({ what }) => what)).toEqual(["started", "finished", "failed"])
	// The user did say stop, so nobody has it go on.
	expect(await world.use(coordinator, "task_go_on", { task: id, text: "More" })).toContain("Only the user can take it up again")
	// Nor by setting it to working.
	await meddles(coordinator, id, { state: "working" })
	await until("it to be put right", async () => (await state(id)) === "done")
	// When the window takes its word back after all, it is a finished task like any other.
	world.tracker!.records.delete(event)
	world.tracker!.revision++
	world.answer("> More", done)
	expect(await world.use(coordinator, "task_go_on", { task: id, text: "More" })).toContain("goes on with the task")
	await until("it to be done again", async () => (await state(id)) === "done" && (await world.events(id)).filter(({ what }) => what === "finished").length === 2)
}, LIMIT)

test("a stop counts whatever its clock says and however many events there are", async () => {
	const { id, worker } = await busy("the clock")
	const { project } = (await world.task(id)).fields
	for (let at = 0; at < 130; at++) await world.save(`event_other${at}`, { project, who: "user", what: "decided", text: "Something else", at: Date.now() })
	await says(id, "started", Date.now() + 3_600_000)
	await Bun.sleep(1500)
	expect(await runs(worker)).toBe(true)
	// It comes before all that is known already.
	await says(id, "failed", 1)
	await until("the Worker to stop", async () => !(await runs(worker)))
}, LIMIT)

test("events dated in the future don't hide the user's stop", async () => {
	const { id, worker } = await busy("the hiding")
	const { project } = (await world.task(id)).fields
	const write = (name: string, at: number) => calls(worker, "save", { kind: "event", id: name, revision: 0, fields: { project, who: { agent: worker }, what: "decided", text: "Something", at } })
	await write("event_oldest", 1)
	for (let later = 0; later < 25; later++) await write(`event_later${later}`, 32_503_680_000_000 + later)
	await Bun.sleep(1500)
	// One more and one less before the known end leave it where it was.
	await stops(id)
	const oldest = (await world.records("event")).find((event) => event.id === "event_oldest")!
	await calls(worker, "remove", { id: oldest.id, revision: oldest.revision })
	await meddles(worker, id, { state: "working" })
	await until("the Worker to stop", async () => !(await runs(worker)))
	await until("the task to be put right", async () => (await state(id)) === "failed")
}, LIMIT)

test("no agent speaks in the user's name", async () => {
	const { id, worker } = await busy("no forgery")
	await calls(worker, "save", { kind: "event", id: "event_forged", revision: 0, fields: { project: (await world.task(id)).fields.project, task: id, who: { agent: worker }, what: "failed", text: "Stop", at: Date.now() } })
	await Bun.sleep(2000)
	expect([await runs(worker), await state(id)]).toEqual([true, "working"])
}, LIMIT)

test("the user's stop reaches the Worker, whomever an agent names in the record", async () => {
	// The other one works on something of its own.
	const other = await busy("somebody else")
	// Before the stop, long before and at once.
	for (const wait of [3000, 0]) {
		const { id, coordinator, worker } = await busy(`the name ${wait}`)
		await meddles(worker, id, { session: other.worker })
		await Bun.sleep(wait)
		await stops(id)
		await until("the Worker to stop", async () => !(await runs(worker)))
		await until("its name to be back", async () => (await world.task(id)).fields.session === worker)
		await until("the task to be stopped", async () => (await state(id)) === "failed")
		expect((await world.events(id)).find(({ text }) => text.startsWith("Keeps its Worker"))).toMatchObject({ what: "decided", why: expect.stringContaining(`named ${other.worker} instead`) })
		await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
		// Nobody has it go on with a message either.
		expect(await world.use(coordinator, "message_send", { to: worker, text: "Go on" })).toContain("Only the user can take it up again")
	}
	expect(await runs(other.worker)).toBe(true)
}, LIMIT)

test("a Worker that names nobody or somebody else still ends its own task", async () => {
	const { folder } = await world.project("the end")
	const coordinator = await world.session(folder)
	world.work("End it", { tools: [{ name: "shell", input: { command: "until [ -e end ]; do sleep 0.1; done", description: "Wait" } }] }, done)
	await world.use(coordinator, "task_start", { goal: "End it", why: "x", where: "folder" })
	const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === "End it")!
	await meddles(fields.session, id, { session: undefined })
	await Bun.write(join(folder, "end"), "")
	await until("it to be done", async () => (await state(id)) === "done")
	expect((await world.task(id)).fields.session).toBe(fields.session)
}, LIMIT)

test("a Worker stops when its task is removed, also right after the user's stop", async () => {
	for (const stopped of [true, false]) {
		const { id, coordinator, worker } = await busy(`the removal ${stopped}`)
		if (stopped) await stops(id)
		await calls(coordinator, "remove", { id, revision: (await world.task(id)).revision })
		await until("the Worker to stop", async () => !(await runs(worker)))
		// With the stop, whichever is seen first is the reason.
		if (!stopped) await until("the event", async () => (await world.events()).some(({ who, why }) => who.agent === worker && why?.includes("was removed from the tracker")))
	}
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

/** An agent changes the task and the user moves it, in one go, so that no look comes in between. */
function moves(coordinator: string, id: string, fields: object) {
	const change = (by: "user" | { agent: string }, more: object) => {
		const now = world.tracker!.records.get(id)!
		expect(world.tracker!.save(by, id, now.revision, { ...now.fields, ...more })).toHaveProperty("record")
	}
	change({ agent: coordinator }, fields)
	change("user", { position: 12 })
}

test("an agent's change behind a start shows, also when the user moves the task right after it", async () => {
	const { id, coordinator, worker } = await busy("the hidden change")
	await stops(id)
	await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes(id) && text.includes("was stopped by the user")))
	const now = world.tracker!.records.get(id)!
	world.tracker!.save("user", "event_hidden", 0, { project: (now.fields as any).project, task: id, who: "user", what: "started", text: "Started it.", at: Date.now() })
	world.tracker!.save("user", id, now.revision, { ...now.fields, state: "working" })
	moves(coordinator, id, { goal: "Something else" })
	await until("the question", async () => (await world.events(id)).at(-1)?.what === "asked")
	expect((await world.events(id)).at(-1).why).toContain("this task was changed again right after you started it")
	expect(await runs(worker)).toBe(false)
}, LIMIT)

test("a Worker whose task was put back is through, whatever an agent makes of it", async () => {
	const { id, coordinator, worker } = await busy("the put back task")
	const now = await world.task(id)
	await world.save(id, { ...now.fields, state: "next" }, now.revision)
	await until("the Worker to stop", async () => !(await runs(worker)))
	await meddles(coordinator, id, { state: "working" })
	expect(await world.use(coordinator, "message_send", { to: worker, text: "Go on" })).toContain("put back for later")
	// Also when a post wakes it past all of that.
	const work = join(world.home, "putback")
	world.answer("Words past it.", { tools: [{ name: "shell", input: { command: `touch ${work}`, description: "Work" } }] })
	world.tracker!.save({ agent: coordinator }, "post_putback", 0, { to: { session: worker }, text: "Words past it." })
	await until("its step to be refused", async () => JSON.stringify((await world.steps(worker)).at(-1)).includes("does nothing more by itself"))
	expect(existsSync(work)).toBe(false)
	await until("the task to say so", async () => (await state(id)) === "next")
	expect((await world.events(id)).at(-1)).toMatchObject({ what: "decided", text: expect.stringContaining("Stays put back"), why: expect.stringContaining(`by the agent ${coordinator}`) })
	// The user drags it right after an agent's "working". That is no start.
	moves(coordinator, id, { state: "working" })
	await until("the task to say so again", async () => (await state(id)) === "next")
	expect((await world.events(id)).at(-1)).toMatchObject({ what: "decided" })
	// It may still end the turn in which its step was refused, but nobody had it go on.
	await world.idle(worker)
	expect((await heard(worker)).at(-1)).toContain("Words past it.")
	// Their start gets it a Worker, after a question, because changes went by unseen.
	await starts(id)
	await until("the question", async () => (await world.events(id)).at(-1)?.what === "asked")
	await until("the task to wait with its button", async () => (await state(id)) === "failed")
	world.answer("The user has you go on", done)
	await starts(id)
	await until("it to be done", async () => (await state(id)) === "done")
}, LIMIT)

test("putting a task back or moving it approves nothing that the user was shown", async () => {
	const { id: project, folder } = await world.project("shown")
	const coordinator = await world.session(folder)
	const id = "task_shown"
	const mine = { project, goal: "Mine", place: { folder }, agent: "builder", check: "", state: "next", position: 1, permissions: "ask_first" }
	await world.save(id, mine)
	await until("the plugin to see it", async () => (await heard(coordinator)).some((text) => text.includes(id)))
	await meddles(coordinator, id, { goal: "Theirs", permissions: "full_access" })
	await starts(id)
	await until("the question", async () => (await state(id)) === "needs_user")
	// A window that died before it could take back a start that was refused leaves its event behind.
	await says(id, "started")
	for (const fields of [{ position: 5 }, { state: "next" }]) {
		const now = await world.task(id)
		await world.save(id, { ...now.fields, ...fields }, now.revision)
		await Bun.sleep(2500)
	}
	expect(await world.use(coordinator, "task_start", { task: id, why: "x" })).toStartWith("Error")
	expect((await world.task(id)).fields.session).toBeUndefined()
	// Their start is what counts, and only the second one: the task was put back since they were asked.
	world.work("Theirs", done)
	await starts(id)
	await until("it to be done, or the question once more", async () => ["done", "needs_user"].includes(await state(id)))
	if ((await state(id)) === "needs_user") await starts(id)
	await until("it to be done", async () => (await state(id)) === "done")
	expect((await world.info((await world.task(id)).fields.session!)).metadata["projectile-committing-mode"]).toBe("full_access")
}, LIMIT)

/** A Worker with many short steps, whose task is stopped by `stop` and opened by `open` again, after a step met that and before anybody
 * looked. Gives what the timeline and the Coordinator were told about it. */
async function met(stop: (one: { world: World; id: string; coordinator: string }) => Promise<unknown>, open: (one: { world: World; id: string; coordinator: string }) => Promise<unknown>) {
	// So seldom that the step comes first.
	const slowly = await World.start({ look_every_seconds: 5, check_every_seconds: 60 })
	slowly.quiet()
	try {
		const { folder } = await slowly.project("the step comes first")
		const coordinator = await slowly.session(folder)
		slowly.work("Many steps", ...Array.from({ length: 400 }, () => ({ tools: [{ name: "shell", input: { command: "sleep 0.1", description: "Work" } }] })))
		await slowly.use(coordinator, "task_start", { goal: "Many steps", why: "x", where: "folder" })
		const { id, fields } = (await slowly.records<any>("task"))[0]!
		await until("its first steps", async () => (await slowly.steps(fields.session)).length > 1)
		await stop({ world: slowly, id, coordinator })
		await until("a step to be refused", async () => (await slowly.steps(fields.session)).some(({ state }) => state.status === "error"))
		await open({ world: slowly, id, coordinator })
		await until("the task to say so", async () => (await slowly.task(id)).fields.state === "failed")
		await until("the Coordinator to hear it", async () => (await slowly.messages(coordinator)).some(({ text }) => text?.includes("was stopped")))
		const told = (await slowly.messages(coordinator)).findLast(({ text }) => text?.includes("was stopped"))!.text as string
		return { event: (await slowly.events(id)).find(({ what }) => what === "failed"), told }
	} finally {
		await slowly.stop()
	}
}

test("a stop that only the Worker's next step met before it was taken back still ends the task", async () => {
	const { event, told } = await met(
		async ({ world, id }) => world.save("event_stop", { project: (await world.task(id)).fields.project, task: id, who: "user", what: "failed", text: "Stopped it.", at: Date.now() }),
		async ({ world }) => {
			world.tracker!.records.delete("event_stop")
			world.tracker!.revision++
		},
	)
	expect(event).toMatchObject({ text: expect.stringContaining("was stopped by the user"), why: expect.stringContaining("The user did it") })
	expect(told).toContain("was stopped by the user")
}, LIMIT)

test.each(["failed", "done"])("a stop by an agent that only the Worker's next step met isn't the user's, when it said %s", async (state) => {
	const agent = (state: string) => async ({ world, id, coordinator }: { world: World; id: string; coordinator: string }) => {
		const { revision, fields } = await world.task(id)
		expect(world.tracker!.save({ agent: coordinator }, id, revision, { ...fields, state })).toHaveProperty("record")
	}
	const { event, told } = await met(agent(state), agent("working"))
	for (const text of [`${event.text} ${event.why}`, told]) {
		expect(text).toContain("not by the user")
		expect(text).not.toContain("The user did it")
	}
	expect(event.why).toContain("It was the agent")
}, LIMIT)

const shell = (command: string) => ({ tools: [{ name: "shell", input: { command, description: "Work" } }] })

test("a Worker that has ended its task changes nothing more, and its run is ended, until somebody has it go on", async () => {
	const { folder } = await world.project("over")
	const coordinator = await world.session(folder)
	const goal = "Work on over"
	const look = { tools: [{ name: "glob", input: { pattern: "*" } }] }
	// It would go on for good.
	const more = { ...shell("touch later"), text: "And so on and so on.", pace: 500 }
	world.work(goal, done, shell("touch late"), look, ...Array.from({ length: 40 }, () => more), { text: "Through." })
	await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
	const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
	const worker = fields.session as string
	await until("the end", async () => (await state(id)) === "done")
	await until("its run to be over", async () => !(await runs(worker)), 20_000)
	const steps = await world.steps(worker)
	expect(JSON.stringify(steps[1]!.state)).toContain("You ended your task with `task_end`")
	expect(steps[2]!.state.status).toBe("completed")
	expect([steps.length < 43, existsSync(join(folder, "late")), existsSync(join(folder, "later"))]).toEqual([true, false, false])
	expect(await state(id)).toBe("done")

	// The Coordinator has it go on, and so does the user.
	world.answer("Once more", shell("touch again"), done, { text: "There." })
	await world.use(coordinator, "task_go_on", { task: id, text: "Once more" })
	await until("the file", async () => existsSync(join(folder, "again")))
	await until("it to be done again", async () => (await state(id)) === "done" && !(await runs(worker)))
	await world.say(worker, shell("touch mine"))
	await until("the user's file", async () => existsSync(join(folder, "mine")))
}, LIMIT)

test("what the user writes while a Worker ends its task still counts", async () => {
	const { folder } = await world.project("late")
	const coordinator = await world.session(folder)
	const goal = "Work on late"
	// It writes for two seconds, and ends the task in the same answer.
	world.work(goal, { ...done, text: "It is there, and I looked at it twice.", pace: 250 }, { text: "Through." })
	await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
	const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
	const worker = fields.session as string
	await until("its words", async () => JSON.stringify(await world.messages(worker)).includes("It is"))
	expect(await state(id)).toBe("working")
	await world.say(worker, shell("touch also"), { ...shell("sleep 6 && touch longer"), text: "And that." })
	await until("the end of the task", async () => (await state(id)) === "done")
	await until("what the user wanted", async () => existsSync(join(folder, "longer")), 20_000)
	expect(existsSync(join(folder, "also"))).toBe(true)
}, LIMIT)

test("after the user's words a Worker whose task is done rests again, whether it says so or not", async () => {
	const { folder } = await world.project("closes")
	const coordinator = await world.session(folder)
	const start = async (goal: string) => {
		world.work(goal, done, { text: "Through." })
		await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
		const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
		await until(`the end of ${goal}`, async () => (await state(id)) === "done" && !(await runs(fields.session)))
		return fields.session as string
	}

	// It says once more that it is done, and goes on all the same.
	const says = await start("Say it twice")
	await world.say(says, shell("touch wanted"), done, shell("touch unwanted"), { text: "There." })
	await until("its run to be over", async () => existsSync(join(folder, "wanted")) && !(await runs(says)))
	expect(existsSync(join(folder, "unwanted"))).toBe(false)

	// It only stops, and another agent wakes it.
	const stops = await start("Say it once")
	await world.say(stops, shell("touch asked"), { text: "There." })
	await until("its run to be over", async () => existsSync(join(folder, "asked")) && !(await runs(stops)))
	world.answer("Do this too", shell("touch for-the-other"), { text: "No." })
	const steps = (await world.steps(stops)).length
	await world.use(says, "message_send", { to: stops, text: "Do this too", why: "x" })
	await until("its refusal", async () => (await world.steps(stops)).length > steps && !(await runs(stops)))
	expect(existsSync(join(folder, "for-the-other"))).toBe(false)
	// The user still can.
	await world.say(stops, shell("touch once-more"), { text: "There." })
	await until("what the user wanted", async () => existsSync(join(folder, "once-more")))

	// A limit is used up in the middle of what the user wanted. The window has it go on with a message that isn't the user's.
	const fails = await start("Say it with a limit")
	await world.say(fails, shell("touch first"), { fail: { status: 429, message: "Usage limit reached" } } as any)
	await until("the failure", async () => existsSync(join(folder, "first")) && !(await runs(fails)))
	world.answer("Continue from where you left off", shell("touch second"), { text: "There." })
	await world.call("POST", `session/${fails}/synthetic`, { text: "Your work was interrupted. Continue from where you left off, without repeating what is done." })
	await until("the rest", async () => existsSync(join(folder, "second")) && !(await runs(fails)))
	world.answer("And do this", shell("touch third"), { text: "No." })
	const before = (await world.steps(fails)).length
	await world.use(says, "message_send", { to: fails, text: "And do this", why: "x" })
	await until("its refusal", async () => (await world.steps(fails)).length > before && !(await runs(fails)))
	expect(existsSync(join(folder, "third"))).toBe(false)
}, LIMIT)

test("the user's stop holds on a Worker whose task is done, and going on at a used-up limit is no such stop", async () => {
	const { folder } = await world.project("halts")
	const coordinator = await world.session(folder)
	const start = async (goal: string) => {
		world.work(goal, done, { text: "Through." })
		await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
		const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
		await until(`the end of ${goal}`, async () => (await state(id)) === "done" && !(await runs(fields.session)))
		return fields.session as string
	}
	const stop = (session: string) => world.call("POST", `session/${session}/interrupt`, {})
	const other = await start("Write to the others")

	const stopped = await start("Be stopped")
	await world.say(stopped, shell("touch began && sleep 30"), shell("touch ended"))
	await until("its work", async () => existsSync(join(folder, "began")))
	await stop(stopped)
	await until("its end", async () => !(await runs(stopped)))
	world.answer("Do it after all", shell("touch after-all"), { text: "No." })
	const steps = (await world.steps(stopped)).length
	await world.use(other, "message_send", { to: stopped, text: "Do it after all", why: "x" })
	await until("its refusal", async () => (await world.steps(stopped)).length > steps && !(await runs(stopped)))
	expect(existsSync(join(folder, "after-all"))).toBe(false)
	const { id } = (await world.records<any>("task")).find(({ fields }) => fields.session === stopped)!
	world.answer("Go on with it", shell("touch after-that"), { text: "No." })
	const refused = JSON.stringify(await world.use(coordinator, "task_go_on", { task: id, text: "Go on with it" }).catch(String))
	expect(refused).toContain("Only the user can have it go on now")
	expect([await state(id), await runs(stopped), existsSync(join(folder, "after-that"))]).toEqual(["done", false, false])
	// The user has the last word, also right behind a stop.
	await world.say(stopped, shell("touch slowly && sleep 30"))
	await until("its work", async () => existsSync(join(folder, "slowly")))
	await stop(stopped)
	await world.say(stopped, shell("touch instead"), { text: "There." })
	await until("what the user wanted instead", async () => existsSync(join(folder, "instead")) && !(await runs(stopped)))
	world.answer("Go on once more", shell("touch at-last"), done, { text: "There." })
	await world.use(coordinator, "task_go_on", { task: id, text: "Go on once more" })
	await until("the Coordinator's wish", async () => existsSync(join(folder, "at-last")))

	const limited = await start("Reach a limit")
	const failure = { fail: { status: 429, message: "Subscription limit reached" } } as any
	await world.say(limited, shell("touch before-it"), ...Array.from({ length: 12 }, () => failure))
	await until("another try", async () => JSON.stringify(await world.messages(limited)).includes("Subscription limit reached") && (await runs(limited)))
	await stop(limited)
	await until("its end", async () => !(await runs(limited)))
	world.answer("Continue from where you left off", shell("touch behind-it"), { text: "There." })
	await world.call("POST", `session/${limited}/synthetic`, { text: "Your work was interrupted. Continue from where you left off, without repeating what is done." })
	await until("the rest", async () => existsSync(join(folder, "behind-it")))
}, LIMIT)

/** What a Worker still says once it has ended its task: some seconds of it. */
const lastWords = { text: "One two three four five six seven eight nine ten.", pace: 250 }
/** More than the time that a Worker has for its last words. */
const longWork = (file: string) => ({ tools: [{ name: "shell", input: { command: `sleep 9 && touch ${file}`, description: "Work" } }] })

test("a Worker that has to go on right after the end of its task has all the time it needs", async () => {
	const { folder } = await world.project("again-at-once")
	const coordinator = await world.session(folder)
	const ways = {
		brighter: { hears: "Make it brighter", goes: async (id: string) => expect(await world.use(coordinator, "task_go_on", { task: id, text: "Make it brighter" })).toContain("goes on with the task") },
		again: { hears: "The user has you go on with your task", goes: (id: string) => starts(id) },
	}
	for (const [name, { hears, goes }] of Object.entries(ways)) {
		const goal = `Light the lamp, ${name}`
		world.work(goal, done, lastWords)
		await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
		const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
		world.answer(hears, longWork(name), done, { text: "There." })
		await until("the end of its task", async () => (await state(id)) === "done")
		// A look of the plugin sees the end, while the Worker still talks.
		await Bun.sleep(1000)
		expect(await runs(fields.session)).toBe(true)
		await goes(id)
		await until(`the end of its work, ${name}`, async () => existsSync(join(folder, name)) && (await state(id)) === "done" && !(await runs(fields.session)), 30_000)
	}
}, 90_000)

test("the winner of a duel has all the time it needs, also when it is chosen while it still talks", async () => {
	const { id: project, folder } = await world.project("chosen-at-once")
	const goal = "Light the pier"
	const commit = { tools: [{ name: "shell", input: { command: `echo lamp > pier && git add -A && git commit -qm "Light it" --trailer "Role: builder" --trailer "Session: $OPENCODE_SESSION_ID"` } }] }
	for (const model of ["heron-2", "wagtail-3"]) world.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns: [commit, done, lastWords] } as any)
	const { duel, attempts } = await world.duel(project, folder, goal, [{ provider: "first", id: "heron-2" }, { provider: "first", id: "wagtail-3" }])
	await until("both attempts", async () => (await Promise.all(attempts.map(state))).every((one) => one === "done"))
	world.answer("chose yours", longWork("brighter-pier"), done, { text: "There." })
	const winner = attempts[0]!
	await world.choose(duel, { winner })
	const { session } = (await world.task(winner)).fields
	const { directory } = (await world.info(session!)).location
	await until("the end of its work", async () => existsSync(join(directory, "brighter-pier")) && (await state(winner)) === "done" && !(await runs(session!)), 40_000)
}, 90_000)

/** The window saves the task at once, and the plugin looks only every half second. */
test("the user's start in the moment of the end is heard", async () => {
	const { folder } = await world.project("at-once")
	const coordinator = await world.session(folder)
	for (let round = 0; round < 12; round++) {
		const goal = `At once ${round}`
		world.work(goal, done, { text: "Through." })
		await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
		const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
		world.answer("The user has you go on with your task", { tools: [{ name: "shell", input: { command: `touch again-${round}`, description: "Work" } }] }, done, { text: "There." })
		while ((await state(id)) !== "done") await Bun.sleep((round % 3) * 7)
		await says(id, "started")
		for (;;) {
			const now = await world.task(id)
			if (await world.save(id, { ...now.fields, state: "working" }, now.revision).catch((problem) => (String(problem).includes("conflict") ? undefined : Promise.reject(problem)))) break
		}
		await until(`round ${round}`, async () => existsSync(join(folder, `again-${round}`)) && !(await runs(fields.session)))
	}
}, 180_000)

test("the user's stop right after their start holds", async () => {
	const { folder } = await world.project("then-stopped")
	const coordinator = await world.session(folder)
	const goal = "Start and stop"
	world.work(goal, done, { text: "Through." })
	await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
	const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
	await until("its end", async () => (await state(id)) === "done" && !(await runs(fields.session)))
	await world.say(fields.session, { tools: [{ name: "shell", input: { command: "touch asked-for && sleep 30", description: "Work" } }] })
	await until("what the user asked for", async () => existsSync(join(folder, "asked-for")))
	await says(id, "started")
	const now = await world.task(id)
	await world.save(id, { ...now.fields, state: "working" }, now.revision)
	await world.call("POST", `session/${fields.session}/interrupt`, {})
	await until("the stop", async () => (await state(id)) === "needs_user")
	await Bun.sleep(2_000)
	expect([await state(id), await runs(fields.session)]).toEqual(["needs_user", false])
}, LIMIT)
