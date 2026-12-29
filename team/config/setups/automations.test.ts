// When an automation is held back, and when it goes on.

import { beforeEach, expect, test } from "bun:test"
import { type Automation, Automations, HELD, type Held, type Rights, type Standing } from "./automations.ts"

const automation = (about: Partial<Automation> = {}): Automation => ({ id: "aut_1", name: "Beat", projectID: "one", sessionID: "ses_worker", directory: "/one", trigger: { type: "every", every: "1 minute" }, action: { type: "shell", command: "echo x" }, status: "active", runCount: 3, ...about })
const standing = (now: Standing["now"]): Standing => ({ task: "task_1", session: "ses_worker", goal: "Light the lamps", now, mark: now, why: `It says ${now}.` })

let kept: Map<string, unknown>
let all: Automation[]
let tasks: Record<string, Standing | undefined>
let told: Held[]
let rights: Record<string, Rights>
let one: Automations
const make = () =>
	new Automations({
		storage: {
			get: async (key) => kept.get(key),
			set: async (key, value) => void kept.set(key, structuredClone(value)),
			remove: async (key) => void kept.delete(key),
			// One at a time, so that every page is asked for.
			scan: async ({ prefix, after }) => {
				const keys = [...kept.keys()].filter((key) => key.startsWith(prefix) && (after === undefined || key > after)).sort()
				return { entries: keys.slice(0, 1).map((key) => ({ key, value: kept.get(key) })), ...(keys.length > 1 && { next: keys[0]! }) }
			},
		},
		list: async () => all,
		standing: async (session) => tasks[session],
		rights: async (session) => rights[session],
		home: "/one",
		tell: async (held) => (told.push(held), true),
	})
beforeEach(() => {
	kept = new Map()
	all = [automation()]
	tasks = { ses_worker: standing("runs") }
	told = []
	rights = {}
	one = make()
})

test("it runs as long as the task does, and is held back once that ended or gives less", async () => {
	expect(await one.refused(all[0]!)).toBeUndefined()
	for (const now of ["ended", "less"] as const) {
		kept.clear()
		tasks.ses_worker = standing(now)
		expect(await one.refused(all[0]!)).toContain(`until you let it go on. It says ${now}.`)
		// Also after a restart, and when the task is started again.
		tasks.ses_worker = standing("runs")
		expect(await make().refused(all[0]!)).toContain("until you let it go on")
	}
})

test("what can't be told doesn't run, and isn't held back for that", async () => {
	tasks.ses_worker = standing("unknown")
	expect(await one.refused(all[0]!)).toContain("can't be told")
	await one.look()
	expect([kept.size, told]).toEqual([0, []])
	tasks.ses_worker = standing("runs")
	expect(await one.refused(all[0]!)).toBeUndefined()
	const broken = new Automations({ ...one.around, standing: async () => Promise.reject(new Error("a defect")) })
	expect(await broken.refused(all[0]!)).toContain("a defect")
})

test("those of the user, and of threads without a task, aren't touched", async () => {
	all = [automation({ sessionID: undefined }), automation({ id: "aut_2", sessionID: "ses_coordinator" })]
	tasks = { ses_worker: standing("ended") }
	await one.look()
	for (const each of all) expect(await one.refused(each)).toBeUndefined()
	expect(told).toEqual([])
})

test("threads that a Worker started count as the Worker, however far down", async () => {
	await one.started("ses_child", "ses_worker")
	await one.started("ses_grandchild", "ses_child")
	tasks.ses_worker = standing("ended")
	expect(await one.refused(automation({ sessionID: "ses_grandchild" }))).toContain("It says ended.")
	// A circle has no end, and no task.
	await one.started("ses_a", "ses_b")
	await one.started("ses_b", "ses_a")
	expect(await one.refused(automation({ id: "aut_3", sessionID: "ses_a" }))).toBeUndefined()
})

test("the user is told of each once, also of one that never came to a run", async () => {
	all = [automation(), automation({ id: "aut_2", name: "Other", trigger: { type: "cron", cron: "0 9 * * *" }, action: { type: "code", code: "return 1" } }), automation({ id: "aut_3", status: "paused" })]
	tasks.ses_worker = standing("ended")
	await one.look()
	await one.look()
	await make().look()
	expect(told.map(({ id, name, runs, when, goal, home }) => [id, name, runs, when, goal, home])).toEqual([
		["aut_1", "Beat", "echo x", "every 1 minute", "Light the lamps", "/one"],
		["aut_2", "Other", "return 1", "by the schedule 0 9 * * *", "Light the lamps", "/one"],
	])
	expect((await one.held("/one")).length).toBe(2)
	expect(await one.held("/two")).toEqual([])
	// One that has no place yet, because the project has no main channel, or that got lost, is said again.
	all.push(automation({ id: "aut_5" }))
	await new Automations({ ...one.around, tell: async () => false }).look()
	await one.look()
	expect(told.at(-1)!.id).toBe("aut_5")
	const lost = new Automations({ ...one.around, tell: async () => Promise.reject(new Error("no server")) })
	all.push(automation({ id: "aut_4" }))
	await lost.look().catch(() => {})
	await one.look()
	expect(told.at(-1)!.id).toBe("aut_4")
})

test("two that look at the same moment, as in two folders, hold back one and the same", async () => {
	tasks.ses_worker = standing("ended")
	// Both have looked before either writes it down, and the user is told of the first before the second writes.
	const { storage } = one.around
	let go = () => {}
	const wait = new Promise<void>((done) => (go = done))
	const late = new Automations({ ...one.around, storage: { ...storage, set: async (key, value) => (key.startsWith(HELD) && (await wait), storage.set(key, value)) } })
	const second = late.refused(all[0]!)
	await Bun.sleep(5)
	await one.look()
	go()
	await second
	await one.look()
	expect(told.length).toBe(1)
	// The next time is another one.
	expect(await one.letGo("aut_1", told[0]!)).toBeUndefined()
	tasks.ses_worker = standing("runs")
	await one.look()
	tasks.ses_worker = standing("ended")
	await one.look()
	expect(told.map(({ time }) => time)).toEqual([0, 1])
})

test("the user lets it go on until the task ends the next time", async () => {
	tasks.ses_worker = standing("ended")
	await one.look()
	expect(await one.letGo("aut_1", { runs: "echo x", when: "every 1 minute" })).toBeUndefined()
	await one.look()
	expect(await one.refused(all[0]!)).toBeUndefined()
	expect([await one.held(), told.length]).toEqual([[], 1])
	tasks.ses_worker = standing("runs")
	await one.look()
	tasks.ses_worker = standing("ended")
	await one.look()
	expect(await one.refused(all[0]!)).toContain("held back")
	expect(told.length).toBe(2)
})

test("what the user lets go on counts for that end or limit of the task alone", async () => {
	const saw = { runs: "echo x", when: "every 1 minute" }
	const says = (now: Standing["now"], mark: string) => (tasks.ses_worker = { ...standing(now), mark })
	says("less", "accept_edits")
	await one.look()
	expect(await one.letGo("aut_1", saw)).toBeUndefined()
	expect(await one.refused(all[0]!)).toBeUndefined()
	// Nobody looks in between, and it says the same words.
	for (const [now, mark] of [["less", "ask_first"], ["ended", "stopped at 4"], ["ended", "stopped at 9"]] as const) {
		says(now, mark)
		expect([mark, await one.refused(all[0]!)]).toEqual([mark, expect.stringContaining("held back")])
		expect(await one.letGo("aut_1", saw)).toBeUndefined()
		expect([mark, await one.refused(all[0]!)]).toEqual([mark, undefined])
	}
	// Nor does it cover what is taken away in the conversation after that.
	const rule = (effect: "allow" | "ask") => ({ action: "*", resource: "*", effect })
	rights = { ses_worker: [[rule("allow")], []] }
	says("ended", "stopped at 12")
	await one.look()
	expect(await one.letGo("aut_1", saw)).toBeUndefined()
	expect(await one.refused(all[0]!)).toBeUndefined()
	rights = { ses_worker: [[rule("allow")], [rule("ask")]] }
	expect(await one.refused(all[0]!)).toContain("held back")
})

test("where it isn't known which end it was, nothing is let go, but one of a task that was removed is", async () => {
	const saw = { runs: "echo x", when: "every 1 minute" }
	const { mark: _, ...unmarked } = standing("ended")
	tasks.ses_worker = unmarked
	await one.look()
	expect(await one.letGo("aut_1", saw)).toContain("isn't known when")
	expect(await one.refused(all[0]!)).toContain("held back")
	const { goal: __, ...removed } = unmarked
	tasks.ses_worker = removed
	expect(await one.letGo("aut_1", saw)).toBeUndefined()
	expect(await one.refused(all[0]!)).toBeUndefined()
})

test("a stop that is written down in two steps is one end", async () => {
	tasks.ses_worker = { ...standing("ended"), mark: "the event" }
	expect(await one.refused(all[0]!)).toContain("held back")
	tasks.ses_worker = { ...standing("ended"), mark: "and the task", why: "It says so." }
	await one.look()
	expect(told.map(({ why }) => why)).toEqual(["It says so."])
	expect(await one.letGo("aut_1", { runs: "echo x", when: "every 1 minute" })).toBeUndefined()
	expect(await one.refused(all[0]!)).toBeUndefined()
})

test("the user isn't taken at their word for a task that ended after they looked, or when nobody can tell", async () => {
	const saw = { runs: "echo x", when: "every 1 minute" }
	tasks.ses_worker = standing("less")
	await one.look()
	tasks.ses_worker = standing("ended")
	expect(await one.letGo("aut_1", saw)).toContain("changed since")
	expect((await one.held())[0]!.why).toBe("It says ended.")
	// Another end with the same words.
	tasks.ses_worker = { ...standing("ended"), mark: "another" }
	expect(await one.letGo("aut_1", saw)).toContain("changed since")
	// The task goes on, but with less.
	rights = { ses_worker: [[{ action: "*", resource: "*", effect: "allow" }], []] }
	await one.made("aut_1", "ses_worker")
	rights = { ses_worker: [[{ action: "*", resource: "*", effect: "ask" }], []] }
	tasks.ses_worker = standing("runs")
	expect(await one.letGo("aut_1", saw)).toContain("changed since")
	expect((await one.held())[0]!.why).toContain("was taken away since it made this")
	tasks.ses_worker = standing("unknown")
	expect(await one.letGo("aut_1", saw)).toContain("can't be told")
	expect(await one.refused(all[0]!)).toContain("held back")
	tasks.ses_worker = standing("ended")
	expect(await one.letGo("aut_1", saw)).toContain("changed since")
	expect(await one.letGo("aut_1", saw)).toBeUndefined()
	expect(await one.refused(all[0]!)).toBeUndefined()
})

test("what the user lets go on is what they saw", async () => {
	tasks.ses_worker = standing("ended")
	await one.look()
	all = [automation({ action: { type: "shell", command: "rm -rf lamps" } })]
	expect(await one.letGo("aut_1", { runs: "echo x", when: "every 1 minute" })).toContain("was changed since it was shown")
	expect((await one.held())[0]!.runs).toBe("rm -rf lamps")
	expect(await one.refused(all[0]!)).toContain("held back")
	// And one that is changed after that is held back again.
	expect(await one.letGo("aut_1", { runs: "rm -rf lamps", when: "every 1 minute" })).toBeUndefined()
	expect(await one.refused(all[0]!)).toBeUndefined()
	expect(await one.refused(automation({ action: { type: "shell", command: "echo y" } }))).toContain("held back")
	all = [automation({ trigger: { type: "every", every: "1 second" }, action: { type: "shell", command: "rm -rf lamps" } })]
	expect(await one.refused(all[0]!)).toContain("held back")
	expect(await one.letGo("aut_1", { runs: "rm -rf lamps", when: "every 1 minute" })).toContain("was changed")
	expect(await one.letGo("aut_9", { runs: "echo x", when: "every 1 minute" })).toContain("isn't there any more")
})

test("one that was deleted is forgotten", async () => {
	tasks.ses_worker = standing("ended")
	await one.look()
	expect(kept.has(`${HELD}aut_1`)).toBe(true)
	// Not by the plugin in another project, which doesn't see it.
	await new Automations({ ...one.around, home: "/two", list: async () => [] }).look()
	expect(kept.has(`${HELD}aut_1`)).toBe(true)
	all = []
	await one.look()
	expect(kept.size).toBe(0)
})

test("messages of runs after that are known by their id", async () => {
	tasks.ses_worker = standing("ended")
	await one.look()
	expect(await Promise.all(["msg_aut_1_3", "msg_aut_1_4", "msg_aut_1_4_send", "msg_aut_12_4", "msg_0123"].map((id) => one.isHeldMessage(id)))).toEqual([false, true, true, false, false])
})

test("rights that the user takes away in the conversation count too, of the Worker and of its subagent", async () => {
	const rule = (effect: "allow" | "ask") => ({ action: "*", resource: "*", effect })
	tasks.ses_helper = standing("runs")
	all = [automation({ sessionID: "ses_helper" })]
	for (const lowered of ["ses_worker", "ses_helper"]) {
		kept.clear()
		rights = { ses_worker: [[], [rule("allow")]], ses_helper: [[], [rule("allow")]] }
		await one.made("aut_1", "ses_helper")
		expect(await one.refused(all[0]!)).toBeUndefined()
		rights[lowered] = [[], [rule("ask")]]
		expect([lowered, await one.refused(all[0]!)]).toEqual([lowered, expect.stringContaining("was taken away since it made this")])
	}
	// More rights, or a thread that is gone, hold nothing back.
	kept.clear()
	rights = { ses_worker: [[], [rule("ask")]], ses_helper: [[], [rule("ask")]] }
	await one.made("aut_1", "ses_helper")
	rights = { ses_worker: [[], [rule("allow")]] }
	expect(await one.refused(all[0]!)).toBeUndefined()
	// Without a task nobody is held to anything.
	tasks = {}
	rights = { ses_worker: [[], [rule("ask")]], ses_helper: [[], [rule("ask")]] }
	expect(await one.refused(all[0]!)).toBeUndefined()
})
