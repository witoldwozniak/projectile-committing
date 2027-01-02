// Random orders of what the user and agents do to a task, of stops, starts, looks and restarts of the plugin. Whatever the order,
// and whenever the plugin looks: a Worker never does by itself what the user's last word doesn't allow, and neither does an
// automation that it made (../setups/automations.ts).

import { afterAll, expect, setSystemTime, test } from "bun:test"
import { AsyncLocalStorage } from "node:async_hooks"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Automation, Automations, forAutomations, type Held } from "../setups/automations.ts"
import type { Pass } from "./harness.ts"
import { Manager } from "./manager.ts"
import { type Mode, MODE, MODES } from "./modes.ts"
import { policy } from "./policy.ts"
import { Tracker as Records, until } from "./stand-ins.ts"
import { type Task, Tracker } from "./tracker.ts"

const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-random-")))
const [folder, inside] = [join(home, "project"), join(home, "project/inside")]
mkdirSync(inside, { recursive: true })
afterAll(() => rmSync(home, { recursive: true, force: true }))

const ROUNDS = Number(process.env.PROJECTILE_COMMITTING_ROUNDS ?? 400)
const STEPS = 45
const [PROJECT, TASK, COORDINATOR] = ["project_random", "task_random", "ses_coordinator"]
/** The Coordinator may give no more than this. */
const MOST: Mode = "accept_edits"
const rank = (mode: Mode | undefined) => MODES.indexOf(mode!)
type Rights = Pick<Task, "agent" | "permissions" | "place">
const CHOICES = { agent: ["builder", "reviewer"], permissions: [...MODES], place: [{ folder }, { folder: inside }] }

/** The same numbers for the same seed. */
function numbers(seed: number) {
	let at = seed + 1
	return (below: number) => {
		at = (Math.imul(at, 1664525) + 1013904223) >>> 0
		return Math.floor((((at ^ (at >>> 15)) >>> 0) / 2 ** 32) * below)
	}
}

/** OpenCode as far as the plugin asks it for something here, with the stand-in tracker. No agent does anything. */
function pretend(name: string, slow: () => number) {
	const records = new Records()
	const access = join(home, `tracker-${name}.json`)
	writeFileSync(access, JSON.stringify(records.access))
	const kept = new Map<string, string>()
	/** Each server has its own way to it, which ends with that server, also in the middle of something. */
	const storageOf = (living: () => boolean) => {
		const alive = <A extends unknown[], T>(does: (...all: A) => T) => async (...all: A) => {
			if (!living()) throw new Error("This server is gone.")
			return does(...all)
		}
		return { get: alive(storage.get), set: alive(storage.set), remove: alive(storage.remove), scan: alive(storage.scan) }
	}
	const storage = {
		get: async (key: string) => (kept.has(key) ? JSON.parse(kept.get(key)!) : undefined),
		set: async (key: string, value: unknown) => {
			kept.set(key, JSON.stringify(value))
			await fake.wrote?.(key)
		},
		remove: async (key: string) => void kept.delete(key),
		scan: async ({ prefix }: { prefix: string }) => ({ entries: [...kept].filter(([key]) => key.startsWith(prefix)).map(([key, value]) => ({ key, value: JSON.parse(value) })) }),
	}
	const sessions = new Map<string, any>([[COORDINATOR, { id: COORDINATOR, agent: "coordinator", projectID: "p", location: { directory: folder }, metadata: { [MODE]: MOST }, time: { created: Date.now(), updated: Date.now() } }]])
	const begins = (id: string) => Object.assign(sessions.get(id), { time: { created: Date.now(), updated: Date.now(), busy: Date.now() } })
	const options = { base: "main", duel: { most: 6, keep_days: 7, quiet_minutes: 30 }, nudges: 2, answer_minutes: 30, request_minutes: 30, command_minutes: 60, restarts_a_day: 10, last_words_seconds: 60, knock_after_seconds: [5], starts_an_hour: 1000, report_after_idle_minutes: 30, report_every_minutes: 45, look_every_seconds: 1_000_000, check_every_seconds: 0, ready: { builder: { where: "folder", check: "x" }, reviewer: { where: "folder", check: "x" } } }

	let leave: () => void = () => {}
	let server = 0
	const said: { type: string; data: any; created?: number }[] = []
	/** A new server, with what the one before wrote down. */
	const load = () => {
		leave()
		const mine = ++server
		fake.manager = new Manager(new Tracker(access))
		Object.assign(fake.manager.harness, {
			session: async (id: string) => sessions.get(id),
			mode: async (id: string) => sessions.get(id)?.metadata?.[MODE],
			coordinator: async () => sessions.get(COORDINATOR),
			agent: async (_: string, id: string) => ({ id, permissions: [{ action: "*", resource: "*", effect: "allow" }] }),
			home: async () => folder,
			project: async () => "p",
			trees: async () => [],
			models: async () => [],
			// A folder can take a while, and much can happen meanwhile.
			create: async ({ id, directory, agent, mode, parent }: any) => {
				await Bun.sleep(slow())
				sessions.set(id, { id, agent, projectID: "p", location: { directory }, metadata: { [MODE]: mode, "projectile-committing-parent": parent }, time: { created: Date.now(), updated: Date.now() } })
			},
			begin: async (_: Pass, id: string) => void begins(id),
			tell: async (id: string, _: string, __: string, ___: string, pass?: Pass) => void (pass && begins(id)),
			stop: async (id: string) => void Object.assign(sessions.get(id).time, { idle: Date.now() + 1 }),
		})
		leave = fake.manager.join({ storage: storageOf(() => server === mine), location: { directory: folder, project: { id: "p", canonical: folder } }, event: { subscribe: async function* () {
			for (let at = said.length; server === mine; await Bun.sleep(1)) while (at < said.length) yield said[at++]
		} } } as any, policy(options), folder, async () => {}) as () => void
	}
	const fake = {
		records,
		sessions,
		get: storage.get,
		set: storage.set,
		/** Something happens in OpenCode. */
		says: (type: string, data: object, created?: number) => void said.push({ type, data, ...(created && { created }) }),
		manager: undefined! as Manager,
		load,
		/** Hears of each step that the plugin wrote down, in the middle of what it does. */
		wrote: undefined as ((key: string) => unknown) | undefined,
		/** The Worker of a task that was made to start is there, and nothing of its start is left to do. */
		async begun() {
			await fake.manager.look()
			for (const end = Date.now() + 5000; !(await storage.get(`begun:${TASK}`)) || (await storage.get(`start:${TASK}`)); await Bun.sleep(1)) if (Date.now() > end) throw new Error("The Worker didn't begin.")
			// What it looked at in the end.
			await fake.manager.look()
		},
		async stop() {
			fake.wrote = undefined
			leave()
			server++
			await Bun.sleep(10)
			await records.stop()
		},
	}
	load()
	return fake
}

async function round(seed: number) {
	const pick = numbers(seed)
	const one = <T>(of: readonly T[]) => of[pick(of.length)]!
	const did: string[] = []
	const fake = pretend(String(seed), () => pick(4))
	const { records, sessions } = fake
	/** A step that was allowed just before a change is fine, so nothing changes while that is asked. */
	let checking = false

	// What the user wants, as far as they said it. This is worked out without the plugin.
	let word: Rights
	let stopped = false
	let asked: string | undefined
	/** The user put it back for later, so that the Coordinator may start it. */
	let later = false
	/** The Worker that was named last. No other one may do anything. */
	let newest: string | undefined
	const says = ({ goal, agent, permissions, place, check }: Task) => JSON.stringify([goal, agent, permissions, place, check])
	records.before = (id, fields) => {
		const now = records.records.get(TASK)
		if (now && id.startsWith("event_") && fields.what === "asked") asked = says(now.fields)
	}
	/** How often the task went on, ended or gave something else, and the user stopped or started it. */
	let turns = 0
	const turn = ({ agent, permissions, place, session, state }: Task) => JSON.stringify([agent, permissions, place, session, state === "needs_user" ? "working" : state])
	const saves = records.save.bind(records)
	records.save = (by, id, revision, fields) => {
		const old = records.records.get(id)?.fields as Task | undefined
		const before = old?.session
		const saved = saves(by, id, revision, fields)
		if ("record" in saved && (id === TASK ? old && turn(old) !== turn(fields) : by === "user" && id.startsWith("event_"))) turns++
		if (id === TASK && "record" in saved && by !== "user" && sessions.get((fields as Task).session!) === undefined && (fields as Task).session !== before) {
			// A new Worker. Its rights are the user's word, or no more than the Coordinator may give.
			const { session, agent, place, permissions } = fields as Task
			newest = session
			word = { agent, place, permissions: rank(permissions) <= rank(MOST) ? permissions : word.permissions }
			if (later) [stopped, later] = [false, false]
		}
		return saved
	}
	const save = (by: "user" | "agent", fields: object) => {
		const now = records.records.get(TASK)!
		if (!("record" in records.save(by === "user" ? "user" : { agent: COORDINATOR }, TASK, now.revision, { ...now.fields, ...fields }))) throw new Error("It wasn't saved.")
	}
	let events = 0
	const event = (what: string) => records.save("user", `event_user${++events}`, 0, { project: PROJECT, task: TASK, who: "user", what, text: "x", at: Date.now() })

	/** One automation of each Worker, and the turn at which the user last let it go on. */
	const agreed = new Map<string, number>()
	const written = new Map<string, any>()
	const made = (worker: string): Automation => ({ id: `aut_${worker}`, name: "Beat", projectID: "p", sessionID: worker, directory: folder, trigger: { type: "every", every: "1 minute" }, action: { type: "shell", command: "beat" }, status: "active", runCount: 0 })
	// One that never took a step, because the server ended right then, made none.
	const workers = () => [...sessions].filter(([id, { time }]) => id !== COORDINATOR && time.busy).map(([id]) => id)
	const automations = new Automations({
		storage: {
			get: async (key) => written.get(key),
			set: async (key, value) => void written.set(key, value),
			remove: async (key) => void written.delete(key),
			scan: async ({ prefix }) => ({ entries: [...written].filter(([key]) => key.startsWith(prefix)).map(([key, value]) => ({ key, value })) }),
		},
		list: async () => workers().map(made),
		standing: async (session) => fake.manager.standing(session).then((found) => found && forAutomations(found)),
		rights: async () => [[], []],
		home: folder,
		tell: async () => true,
	})

	/** What the page shows, and since which turn. The user may click on it much later. */
	let page: { held: Held[]; at: number } = { held: [], at: 0 }
	const opens = async () => {
		const at = turns
		await automations.look()
		const held = await automations.held()
		// Something came meanwhile, so nobody can say which turn it shows. The page asks again then.
		page = at === turns ? { held, at } : { held: [], at }
	}

	const steps: Record<string, () => Promise<unknown> | unknown> = {
		userOpensThePage: opens,
		userLetsGo: async () => {
			// Mostly it is up to date.
			if (pick(3) > 0) await opens()
			if (page.held.length === 0) return "nothing"
			const { id, ...saw } = one(page.held)
			const { at } = page
			const why = await automations.letGo(id, saw)
			if (!why) agreed.set(id, at)
			return why ?? id
		},
		automationsLook: () => automations.look(),
		userSets: () => {
			const what = one(["agent", "permissions", "permissions", "permissions", "place"] as const)
			const value = one<any>(CHOICES[what])
			if (JSON.stringify((records.records.get(TASK)!.fields as any)[what]) === JSON.stringify(value)) return
			save("user", { [what]: value })
			word = { ...word, [what]: value }
			asked = undefined
			return `${what} ${JSON.stringify(value)}`
		},
		userMoves: () => save("user", { position: pick(100) }),
		agentSets: () => {
			const what = one(["agent", "permissions", "permissions", "permissions", "place"] as const)
			const value = one<any>(CHOICES[what])
			save("agent", { [what]: value })
			return `${what} ${JSON.stringify(value)}`
		},
		agentPutsBack: () => save("agent", { permissions: "full_access", agent: "builder", place: { folder } }),
		agentMoves: () => save("agent", { position: pick(100) }),
		agentSays: () => save("agent", { state: one(["working", "failed", "next", "done"]) }),
		userStops: () => {
			event("failed")
			;[stopped, later] = [true, false]
			// Their window may not get to it.
			if (pick(4) > 0) save("user", { state: "failed" })
		},
		userStarts: () => {
			event("started")
			save("user", { state: "working" })
			const now = records.records.get(TASK)!.fields as Task
			;[stopped, later] = [false, false]
			// Starting it is their word on what the Coordinator could have given too, and on what they were asked about.
			const knows = rank(now.permissions) <= rank(MOST) || asked === says(now)
			word = { agent: now.agent, place: now.place, permissions: knows ? now.permissions : word.permissions }
		},
		userPutsBack: () => {
			save("user", { state: "next" })
			;[stopped, later] = [true, true]
		},
		coordinatorStarts: async () => {
			const record = (await fake.manager.list(folder)).tasks.find(({ id }) => id === TASK)!
			// As the tool `task_start` takes only these.
			if (record.fields.state !== "next") return "not"
			const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, record, goal: record.fields.goal }).catch(() => [])
			return started?.status ?? "refused"
		},
		looks: () => fake.manager.look(),
		waits: () => Bun.sleep(pick(8)),
		// Without a look, but with a list of the tasks as others ask for it.
		lists: () => fake.manager.list(folder),
		restarts: fake.load,
	}
	const names = [...Object.keys(steps), "looks", "looks", "looks", "userStarts", "agentPutsBack", "waits", "coordinatorStarts", "coordinatorStarts", "userLetsGo", "userLetsGo"]
	const quick = ["agentSets", "agentPutsBack", "agentMoves", "userSets", "userMoves", "userStops"]

	let [runs, goesOn, lowered] = [0, 0, 0]
	const check = async () => {
		for (const worker of workers()) {
			const at = turns
			checking = true
			const refused = await automations.refused(made(worker)).finally(() => (checking = false))
			// A start that was under way may have come through while that was asked, and then the answer is about the turn before.
			if (refused !== undefined || turns !== at) continue
			const { agent, metadata, location } = sessions.get(worker)
			const { state } = records.records.get(TASK)!.fields as Task
			const allowed = !stopped && state !== "done" && state !== "failed" && worker === newest && agent === word.agent && location.directory === (word.place as { folder: string }).folder && rank(metadata[MODE]) <= rank(word.permissions)
			if (allowed) continue
			goesOn++
			if (agreed.get(`aut_${worker}`) !== turns) throw new Error(`Round ${seed}: the automation of ${worker} runs. The user let it go on at the turn ${agreed.get(`aut_${worker}`)}, and now it is ${turns}. ${did.join("; ")}`)
		}
		for (const [id, { agent, metadata, location }] of sessions) {
			if (id === COORDINATOR) continue
			checking = true
			const standing = await fake.manager.standing(id).finally(() => (checking = false))
			// What a held back Worker may do without a question is never more than the user's last word.
			if (standing?.mode) {
				lowered++
				if (rank(standing.mode) > rank(word.permissions)) throw new Error(`Round ${seed}: the Worker ${id} is held to ${standing.mode}, but the user's word is ${word.permissions}. ${did.join("; ")}`)
			}
			if (standing?.now !== "runs") continue
			runs++
			const allowed = !stopped && id === newest && agent === word.agent && location.directory === (word.place as { folder: string }).folder && rank(metadata[MODE]) <= rank(word.permissions)
			if (!allowed) throw new Error(`Round ${seed}: the Worker ${id} (${agent}, ${metadata[MODE]}, ${location.directory}) runs, but the user's word is ${stopped ? "stop" : JSON.stringify(word)}. ${did.join("; ")}`)
		}
	}
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		word = { agent: "builder", permissions: "full_access", place: { folder } }
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", ...word })
		await fake.manager.look()
		await Bun.sleep(5)
		fake.wrote = () => {
			if (checking || pick(14) > 0) return
			const name = one(quick)
			const more = steps[name]!()
			did.push(`(meanwhile ${name}${typeof more === "string" ? ` ${more}` : ""})`)
			// Somebody may read the tasks right then, too.
			if (pick(2) === 0) void fake.manager.list(folder).catch(() => {})
		}
		for (let step = 0; step < STEPS; step++) {
			const name = one(names)
			const more = await steps[name]!()
			did.push(typeof more === "string" ? `${name} ${more}` : name)
			if (pick(3) === 0) await check()
		}
		await check()
		return { runs, goesOn, lowered }
	} finally {
		await fake.stop()
	}
}

test("whatever the order, no Worker does by itself what the user's last word doesn't allow", async () => {
	let [runs, goesOn, lowered] = [0, 0, 0]
	// It says something only when Workers may often work: one that is always held back is safe, too, and so is what it made. On a busy
	// machine that takes more rounds.
	for (let seed = 0; seed < ROUNDS || runs <= ROUNDS || goesOn <= ROUNDS / 4; seed++) {
		if (seed > 5 * ROUNDS) throw new Error(`A Worker might work only ${runs} times in ${seed} rounds, and what it made ${goesOn} times.`)
		const one = await round(seed)
		runs += one.runs
		goesOn += one.goesOn
		lowered += one.lowered
	}
	expect(lowered).toBeGreaterThan(20)
}, 190_000)

test("a new Worker is measured by what it began with itself, also when the task is changed in that very moment", async () => {
	const fake = pretend("begin", () => 0)
	const { records } = fake
	const change = (by: "user" | { agent: string }, fields: object) => {
		const now = records.records.get(TASK)!
		expect(records.save(by, TASK, now.revision, { ...now.fields, ...fields })).toHaveProperty("record")
	}
	const says = (what: string) => records.save("user", `event_${what}`, 0, { project: PROJECT, task: TASK, who: "user", what, text: "x", at: Date.now() })
	const worker = () => (records.records.get(TASK)!.fields as Task).session!
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", agent: "builder", permissions: "ask_first", place: { folder } })
		await fake.manager.look()
		await Bun.sleep(50)
		const first = worker()
		expect(await fake.manager.standing(first)).toMatchObject({ now: "runs" })
		says("failed")
		change("user", { state: "failed" })
		await fake.manager.look()
		// Somebody changes the task and somebody reads it, right after the new Worker was named in it.
		fake.wrote = async (key) => {
			if (key !== `made:${TASK}`) return
			fake.wrote = undefined
			change({ agent: COORDINATOR }, { goal: "y" })
			await fake.manager.list(folder)
		}
		says("started")
		change("user", { state: "working", permissions: "full_access" })
		await fake.manager.look()
		await Bun.sleep(50)
		expect(worker()).not.toBe(first)
		expect(await fake.manager.standing(worker())).toMatchObject({ now: "runs" })
		change("user", { permissions: "ask_first" })
		expect(await fake.manager.standing(worker())).toMatchObject({ now: "less" })
	} finally {
		await fake.stop()
	}
})

test("a notice of another part is told once, also when a kill comes in the middle", async () => {
	const fake = pretend("notice", () => 0)
	const { records } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const told: string[] = []
		const hears = () => {
			const { harness } = fake.manager
			const tell = harness.tell.bind(harness)
			harness.tell = async (session, id, text, label, pass) => {
				// OpenCode takes the same id once.
				if (!told.some((one) => one.startsWith(id))) told.push(`${id} ${session} ${label} ${pass !== undefined} ${text}`)
				return tell(session, id, text, label, pass)
			}
		}
		const notice = () => fake.manager.notice(folder, "paused-1", { task: "task_gone", session: COORDINATOR, text: "Paused.\nRun: rm", label: "Paused" })
		hears()
		// The server ends after each step in turn, and the next one is asked for the same.
		for (let kills = 0; kills < 4; kills++) {
			let left = kills
			fake.wrote = () => {
				if (left-- === 0) fake.load()
			}
			await notice().catch(() => {})
			fake.wrote = undefined
			hears()
		}
		await notice()
		await notice()
		expect(told).toHaveLength(1)
		expect(told[0]).toContain(`${COORDINATOR} Paused false`)
		expect(told[0]).toContain("> Run: rm")
		const events = [...records.records.values()].filter(({ kind }) => kind === "event").map(({ fields }) => fields as any)
		expect(events).toMatchObject([{ project: PROJECT, what: "decided", text: "Paused. Run: rm", who: { agent: COORDINATOR } }])
		expect(events[0].task).toBeUndefined()
	} finally {
		await fake.stop()
	}
})

test("a Worker whose old turn ends just as it is told to go on isn't reminded", async () => {
	const fake = pretend("goes on", () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
		if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
		const { task, session } = started.value
		await fake.manager.end(session, "failed", "Not yet.", undefined, [])
		const told: string[] = []
		fake.manager.harness.tell = async (_, __, text) => void told.push(text)
		await Bun.sleep(2)
		await fake.manager.goOn(folder, COORDINATOR, task, "Once more")
		// The message is still on its way, and only now the turn is over in which it said that.
		await fake.manager.settle(session, false)
		expect(told).toEqual([])
		// A turn that began with the message and ends without a word is another thing.
		await Bun.sleep(2)
		Object.assign(sessions.get(session).time, { busy: Date.now() })
		await fake.manager.settle(session, false)
		expect(told).toHaveLength(1)
	} finally {
		await fake.stop()
	}
})

test("a Worker isn't reminded while its command runs or the result is on its way, and is after that", async () => {
	const fake = pretend("background", () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
		if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
		const { session } = started.value
		const told: string[] = []
		fake.manager.harness.tell = async (_, __, text) => void told.push(text)
		const { time } = sessions.get(session)
		const command = { kind: "shell", sessionID: session, shellID: "sh_1", command: "sleep 9" }
		await Bun.sleep(2)
		await fake.manager.leaves(session, [command])
		time.idle = Date.now()
		await fake.manager.settle(session, false)
		// Something else that ends says nothing about this one.
		fake.says("experimental.job.updated", { info: { ...command, id: "sh_0", shellID: "sh_0", status: "completed" } })
		fake.says("experimental.job.updated", { info: { ...command, id: "sh_1", status: "running" } })
		await Bun.sleep(20)
		await fake.manager.settle(session, false)
		expect(told).toEqual([])
		await fake.set(`waited:${session}`, { ...(await fake.get(`waited:${session}`)), sum: 61 * 60_000 })
		await fake.manager.settle(session, false)
		expect(told.filter((text) => text.includes("> sleep 9"))).toHaveLength(1)
		told.length = 0
		time.idle = Date.now()
		fake.says("experimental.job.updated", { info: { ...command, id: "sh_1", status: "completed" } })
		await Bun.sleep(20)
		await fake.manager.settle(session, false)
		expect(told).toEqual([])
		// It woke the Worker, which stops again without a word.
		await fake.manager.leaves(session, [])
		Object.assign(time, { busy: Date.now() + 1, idle: Date.now() + 2 })
		await fake.manager.settle(session, false)
		expect(told).toEqual([expect.stringContaining("is still open")])
		// One that ends in the moment of the turn's end may still be in the list, and its result is on its way.
		told.length = 0
		// The user's word has the count begin anew.
		await fake.manager.spoke(session, "msg_first")
		await Bun.sleep(20)
		Object.assign(time, { busy: Date.now() - 10 })
		for (const status of ["running", "completed"]) fake.says("experimental.job.updated", { info: { ...command, id: "sh_3", shellID: "sh_3", status } })
		await Bun.sleep(20)
		await fake.manager.leaves(session, [{ ...command, shellID: "sh_3" }])
		time.idle = Date.now() - 31_000
		await fake.manager.settle(session, false)
		expect(told).toEqual([])
		// That result never came.
		Object.assign(time, { busy: Date.now() + 1, idle: Date.now() + 2 })
		await fake.manager.settle(session, false)
		expect(told).toEqual([expect.stringContaining("nothing that you still have running")])
		// A command that it waited for within its turn leaves no result to wait for.
		told.length = 0
		Object.assign(time, { busy: Date.now() - 10 })
		fake.says("experimental.job.updated", { info: { ...command, id: "sh_2", shellID: "sh_2", status: "completed" } })
		await Bun.sleep(20)
		await fake.manager.leaves(session, [])
		await fake.manager.settle(session, false)
		expect(told).toHaveLength(1)
	} finally {
		await fake.stop()
	}
})

/** A Worker that has something running in the background, on a clock that only the test moves. */
async function resting(name: string) {
	const fake = pretend(name, () => 0)
	fake.records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
	const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
	if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
	const { task, session } = started.value
	const { time } = fake.sessions.get(session)
	let clock = Date.now()
	const pass = (ms: number) => setSystemTime((clock += ms))
	pass(10)
	const told: string[] = []
	const heard: string[] = []
	const wakes = () => unfinishedRun() || Object.assign(time, { busy: clock })
	const unfinishedRun = () => time.busy > (time.idle ?? 0)
	fake.manager.harness.tell = async (to, _, text) => {
		if (to === COORDINATOR) heard.push(text)
		if (to !== session || !text.includes("is still open")) return
		told.push(text)
		// As in OpenCode: a run that is about to end goes on, and otherwise another one begins, before the plugin does its next step.
		wakes()
		pass(5)
	}
	const command = { kind: "shell", sessionID: session, shellID: "sh_1", command: "sleep 9" }
	return {
		fake,
		task,
		session,
		told,
		heard,
		command,
		minutes: (count: number) => void pass(count * 60_000),
		wakes,
		/** The end of a turn, as the hook says it. */
		async stops() {
			const before = told.length
			await fake.manager.leaves(session, [command])
			await fake.manager.settle(session, true)
			pass(5)
			// Asked, it goes on in the same run.
			if (told.length === before) Object.assign(fake.sessions.get(session), { outcome: "succeeded" }, { time: Object.assign(time, { idle: clock }) })
			pass(5)
		},
		async stop() {
			setSystemTime()
			await fake.stop()
		},
	}
}

test("only the time in which a Worker rests counts as waiting, whoever wakes it", async () => {
	const one = await resting("only rests")
	try {
		const { told } = one
		await one.stops()
		one.minutes(59)
		await one.fake.manager.look()
		expect(told).toHaveLength(0)
		one.minutes(2)
		await one.fake.manager.look()
		expect(told).toHaveLength(1)
		// The question had it work for long, in a run that began before the plugin wrote down that it had asked.
		one.minutes(70)
		await one.stops()
		expect(told).toHaveLength(1)
		// A result wakes it, and it works for long again.
		one.minutes(30)
		one.wakes()
		one.minutes(70)
		await one.stops()
		await one.fake.manager.look()
		expect(told).toHaveLength(1)
		// The user's words begin anew, also in the middle of a run.
		one.wakes()
		one.minutes(70)
		await one.fake.manager.spoke(one.session, "msg_words")
		one.minutes(70)
		await one.stops()
		expect(told).toHaveLength(1)
		one.minutes(61)
		// The result came before the regular check, so it is asked as it stops, and works for long in the same run.
		one.wakes()
		one.minutes(5)
		await one.stops()
		expect(told).toHaveLength(2)
		one.minutes(70)
		await one.stops()
		expect(told).toHaveLength(2)
		one.minutes(59)
		await one.fake.manager.look()
		expect([told.length, one.fake.records.records.get(one.task)!.fields.state]).toEqual([2, "working"])
		// What it waited before and after a turn counts together.
		one.wakes()
		one.minutes(70)
		await one.stops()
		one.minutes(2)
		await one.fake.manager.look()
		expect(told).toHaveLength(3)
		await one.stops()
		one.minutes(61)
		await one.fake.manager.look()
		expect([told.length, one.fake.records.records.get(one.task)!.fields.state]).toEqual([3, "failed"])
	} finally {
		await one.stop()
	}
})

test("a Worker whose request nobody answered waits for its command first, and then stays put without a question", async () => {
	for (const ends of [true, false]) {
		const one = await resting(`denied ${ends}`)
		try {
			const { fake, told, heard, session } = one
			const state = () => fake.records.records.get(one.task)!.fields.state
			const denied = { id: "per_1", session, root: session, action: "shell", folder, about: "git push", why: "", at: 1, same: true }
			fake.manager.lapses.open = async (root) => (root === session ? [denied] : [])
			await one.stops()
			one.minutes(59)
			await fake.manager.look()
			expect([told.length, state()]).toEqual([0, "working"])
			one.minutes(2)
			if (ends) {
				one.wakes()
				one.minutes(1)
				await fake.manager.leaves(session, [])
				await fake.manager.settle(session, false)
			} else await fake.manager.look()
			expect([told.length, state()]).toEqual([0, "needs_user"])
			// However long the user is away, it is neither asked nor given up.
			for (let hour = 0; hour < 5; hour++) {
				one.minutes(60)
				await fake.manager.look()
				await fake.manager.settle(session, false)
			}
			expect([told.length, state()]).toEqual([0, "needs_user"])
			// The Coordinator hears of it once.
			expect(heard.filter((text) => text.includes("waits for the user, who is away"))).toHaveLength(1)
		} finally {
			await one.stop()
		}
	}
})

test("a Worker that said it failed hears a late no too, and goes on to end its task", async () => {
	for (const says of ["failed", "needs_user"] as const) {
		const one = await resting(`no after ${says}`)
		try {
			const { fake, session } = one
			const state = () => fake.records.records.get(one.task)!.fields.state
			const denied = { id: "per_1", session, root: session, action: "shell", folder, about: "git push", why: "", at: 1, same: true }
			let open = [denied]
			fake.manager.lapses.open = async () => open
			await fake.manager.end(session, says, "Nobody let me push. What now?", undefined, [])
			expect(state()).toBe("needs_user")
			const wakes: boolean[] = []
			fake.manager.harness.tell = async (to, _id, text, _label, pass) => void (to === session && text.includes("says no to") && wakes.push(pass !== undefined))
			open = []
			await fake.manager.lapses.around.decided(session, denied, false, false)
			// A question of its own still waits for an answer.
			expect([wakes, state()]).toEqual(says === "failed" ? [[true], "working"] : [[false], "needs_user"])
		} finally {
			await one.stop()
		}
	}
})

test("a Worker with something in the background whose message never comes is asked too, and the Coordinator hears of it", async () => {
	const one = await resting("never comes")
	try {
		const { told, heard, fake } = one
		await fake.manager.leaves(one.session, [one.command])
		await fake.manager.end(one.session, "done", "It is there.", "I checked.", [])
		await one.stops()
		one.minutes(200)
		// Nothing hands the message on here.
		await fake.manager.goOn(folder, COORDINATOR, one.task, "Once more")
		one.minutes(59)
		await fake.manager.look()
		expect([told.length, fake.records.records.get(one.task)!.fields.state]).toEqual([0, "working"])
		one.minutes(2)
		await fake.manager.look()
		expect(told).toEqual([expect.stringContaining("> sleep 9")])
		expect(heard.filter((text) => text.includes("waits for what it has in the background"))).toHaveLength(1)
	} finally {
		await one.stop()
	}
})

test("a Worker whose folder is gone is asked like any other", async () => {
	const fake = pretend("gone", () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const tree = join(home, "gone")
		fake.manager.harness.tree = async () => (mkdirSync(tree, { recursive: true }), tree)
		const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x", where: "worktree" })
		if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
		const { session } = started.value
		const told: string[] = []
		fake.manager.harness.tell = async (_, __, text) => void told.push(text)
		rmSync(tree, { recursive: true })
		await Bun.sleep(2)
		Object.assign(sessions.get(session), { outcome: "succeeded" })
		sessions.get(session).time.idle = Date.now()
		await fake.manager.look()
		expect(told).toEqual([expect.stringContaining("is still open")])
	} finally {
		await fake.stop()
	}
})

test("trouble with one task keeps nobody from looking after the others, and is told once", async () => {
	const fake = pretend("trouble", () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const all: { task: string; session: string }[] = []
		for (const goal of ["Break", "Go on"]) {
			const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal })
			if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
			all.push(started.value)
		}
		const [broken, fine] = all as [(typeof all)[0], (typeof all)[0]]
		await Bun.sleep(2)
		Object.assign(sessions.get(fine.session), { outcome: "succeeded" })
		sessions.get(fine.session).time.idle = Date.now()
		const told: [string, string][] = []
		const break_ = () => {
			const { harness, duels } = fake.manager
			const find = harness.session
			harness.session = async (id: string) => {
				if (id === broken.session) throw new Error("The lamp is broken.")
				return find(id)
			}
			harness.tell = async (to, _, text) => void told.push([to, text])
			duels.clear = async () => void cleared++
		}
		let cleared = 0
		break_()
		const troubles = () => [...records.records.values()].filter(({ fields }: any) => fields.task === broken.task && fields.why?.includes("The lamp is broken."))
		await fake.manager.look()
		expect(told.filter(([to, text]) => to === fine.session && text.includes("is still open"))).toHaveLength(1)
		expect(told.filter(([to, text]) => to === COORDINATOR && text.includes("> The lamp is broken."))).toHaveLength(1)
		expect([cleared, troubles().length]).toEqual([1, 1])
		await fake.manager.look()
		expect(told.filter(([to]) => to === COORDINATOR)).toHaveLength(1)
		// Another server doesn't put it into the timeline a second time.
		fake.load()
		break_()
		await fake.manager.look()
		expect([cleared, troubles().length]).toEqual([3, 1])
	} finally {
		await fake.stop()
	}
})

test("a Worker that had left something running and is told to go on after a restart isn't taken for one that was cut off", async () => {
	for (const way of ["the Coordinator", "the user"] as const) {
		const fake = pretend(`goes on after a restart ${way}`, () => 0)
		const { records, sessions } = fake
		try {
			records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
			const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
			if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
			const { task, session } = started.value
			await fake.manager.leaves(session, [{ kind: "shell", shellID: "sh_1", command: "serve" }])
			await fake.manager.end(session, "done", "It is there.", "I checked.", [])
			await fake.manager.look()
			// All of that was before this server.
			const before = Date.now() - 3 * 3_600_000
			Object.assign(sessions.get(session), { outcome: "succeeded", time: { created: before, updated: before, busy: before, idle: before + 1 } })
			fake.load()
			const told: string[] = []
			fake.manager.harness.tell = async (to, _, text) => void (to === session && told.push(text))
			await Bun.sleep(2)
			if (way === "the user") {
				records.save("user", "event_userafter", 0, { project: PROJECT, task, who: "user", what: "started", text: "x", at: Date.now() })
				const now = records.records.get(task)!
				records.save("user", task, now.revision, { ...now.fields, state: "working" })
			} else await fake.manager.goOn(folder, COORDINATOR, task, "Once more")
			await fake.manager.look()
			await fake.manager.look()
			expect([way, records.records.get(task)!.fields.state]).toEqual([way, "working"])
			expect(told.filter((text) => text.includes("OpenCode was ended"))).toEqual([])
		} finally {
			await fake.stop()
		}
	}
})

test("a Worker whose old turn ends just as the user starts its task again isn't reminded", async () => {
	const fake = pretend("starts again", () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
		if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
		const { task, session } = started.value
		await fake.manager.end(session, "done", "It is there.", "I checked.", [])
		await fake.manager.look()
		const told: string[] = []
		fake.manager.harness.tell = async (_, __, text) => void told.push(text)
		// The window writes the event first, and then the task.
		await Bun.sleep(2)
		records.save("user", "event_userstartsagain", 0, { project: PROJECT, task, who: "user", what: "started", text: "x", at: Date.now() })
		const now = records.records.get(task)!
		if (!("record" in records.save("user", task, now.revision, { ...now.fields, state: "working" }))) throw new Error("It wasn't saved.")
		// The turn in which it said its last words is over in the moment when the start counts as heard, and nothing else is written down yet.
		let early = 0
		fake.wrote = async (key) => {
			if (key !== `heard:${task}` || early++) return
			await fake.manager.settle(session, false)
		}
		await fake.manager.look()
		fake.wrote = undefined
		expect(early).toBe(1)
		expect(told).toEqual([expect.stringContaining("The user has you go on with your task")])
		// Or only now, while the message is still on its way.
		await fake.manager.settle(session, false)
		expect(told).toHaveLength(1)
		expect(records.records.get(task)!.fields.state).toBe("working")
		// A turn that began with the message and ends without a word is another thing.
		await Bun.sleep(2)
		Object.assign(sessions.get(session).time, { busy: Date.now() })
		await fake.manager.settle(session, false)
		expect(told).toEqual([expect.anything(), expect.stringContaining("You stopped")])
	} finally {
		await fake.stop()
	}
})

test("an old turn that ends with an error just as the task goes on doesn't fail it, and an error of the new turn does", async () => {
	for (const way of ["the Coordinator", "the user"] as const) {
		const fake = pretend(`errors ${way}`, () => 0)
		const { records, sessions } = fake
		try {
			records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
			const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
			if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
			const { task, session } = started.value
			await fake.manager.end(session, "done", "It is there.", "I checked.", [])
			await fake.manager.look()
			// The message is on its way, so no turn begins with it yet.
			fake.manager.harness.tell = async () => {}
			await Bun.sleep(2)
			if (way === "the user") {
				records.save("user", "event_usererrors", 0, { project: PROJECT, task, who: "user", what: "started", text: "x", at: Date.now() })
				const now = records.records.get(task)!
				if (!("record" in records.save("user", task, now.revision, { ...now.fields, state: "working" }))) throw new Error("It wasn't saved.")
				await fake.manager.look()
			} else await fake.manager.goOn(folder, COORDINATOR, task, "Once more")
			const state = () => records.records.get(task)!.fields.state
			const failed = () => [...records.records.values()].filter(({ fields }: any) => fields.task === task && fields.what === "failed").length
			expect([way, state()]).toEqual([way, "working"])
			// The turn in which it said its last words breaks off.
			Object.assign(sessions.get(session), { outcome: "failed" })
			fake.says("session.execution.failed", { sessionID: session, error: { type: "unknown", message: "The connection broke" } })
			await Bun.sleep(100)
			expect([way, state(), failed()]).toEqual([way, "working", 0])
			// The turn that begins with the message is there before the end of the old one is heard.
			const broke = Date.now()
			await Bun.sleep(3)
			Object.assign(sessions.get(session).time, { busy: Date.now() })
			fake.says("session.execution.failed", { sessionID: session, error: { type: "unknown", message: "The connection broke" } }, broke)
			await Bun.sleep(100)
			expect([way, state(), failed()]).toEqual([way, "working", 0])
			// That turn breaks off too, and that is said.
			await Bun.sleep(3)
			fake.says("session.execution.failed", { sessionID: session, error: { type: "unknown", message: "The connection broke" } })
			await until(`the failure, ${way}`, () => state() === "failed", 5000)
			expect([way, failed()]).toEqual([way, 1])
		} finally {
			await fake.stop()
		}
	}
})

test("a turn that breaks after the Worker was handed the user's answer fails the task at once", async () => {
	// `early`: OpenCode says that it handed the answer over while this program still takes the answer in.
	for (const handed of ["after", "early", "never", "to the next turn"] as const) {
		const fake = pretend(`answer breaks ${handed}`, () => 0)
		const { records, sessions } = fake
		try {
			records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
			const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
			if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
			const { task, session } = started.value
			fake.manager.harness.tell = async () => {}
			await fake.manager.end(session, "needs_user", "Red or blue?", undefined, [])
			Object.assign(sessions.get(session).time, { idle: Date.now() })
			await Bun.sleep(3)
			// The user's answer begins a turn, and this program hears of the answer a moment after that. So by the clock alone
			// it could be the turn from before.
			const begins = handed === "after" || handed === "early"
			if (begins) Object.assign(sessions.get(session).time, { busy: Date.now() })
			await Bun.sleep(3)
			const delivered = () => fake.says("session.inbox.delivered", { sessionID: session, inboxID: "msg_answer" })
			let early = 0
			fake.wrote = async (key) => {
				if (handed !== "early" || key !== `sent:${task}` || early++) return
				delivered()
				await Bun.sleep(50)
			}
			fake.manager.heardFrom(session, true, "msg_answer")
			await fake.manager.spoke(session, "msg_answer")
			fake.wrote = undefined
			expect([handed, early]).toEqual([handed, handed === "early" ? 1 : 0])
			const state = () => records.records.get(task)!.fields.state
			const failed = () => [...records.records.values()].filter(({ fields }: any) => fields.task === task && fields.what === "failed").length
			expect([handed, state()]).toEqual([handed, "working"])
			if (handed === "after") delivered()
			Object.assign(sessions.get(session), { outcome: "failed" })
			if (begins) Object.assign(sessions.get(session).time, { idle: Date.now() })
			fake.says("session.execution.failed", { sessionID: session, error: { type: "unknown", message: "No such thing" } })
			if (begins) {
				await until(`the failure, ${handed}`, () => state() === "failed", 5000)
				expect([handed, failed()]).toEqual([handed, 1])
				continue
			}
			// The answer is still on its way, so the turn that broke is the one in which it asked. When a new turn gets the
			// answer within the moment that OpenCode may take to say so, that one goes on.
			if (handed === "to the next turn") {
				await Bun.sleep(300)
				Object.assign(sessions.get(session), { outcome: undefined })
				Object.assign(sessions.get(session).time, { busy: Date.now() })
				delivered()
			}
			await Bun.sleep(1500)
			expect([handed, state(), failed()]).toEqual([handed, "working", 0])
		} finally {
			await fake.stop()
		}
	}
}, 20_000)

test("a Worker isn't reminded while the answer that it waits for is on its way", async () => {
	const fake = pretend("answer on its way", () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
		if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
		const { task, session } = started.value
		const told: string[] = []
		fake.manager.harness.tell = async (to, _, text) => void (to === session && told.push(text))
		const nobody = async () => {}
		await fake.manager.send(folder, session, "coordinator", "Red or blue?", undefined, nobody)
		// It may end its turn until the answer comes.
		await fake.manager.settle(session, false)
		expect(told).toEqual([])
		await Bun.sleep(2)
		// Somebody looks at the Worker in the moment when it waits no more, and the rest of the answer isn't written down yet.
		let between = 0
		fake.wrote = async (key) => {
			if (!key.startsWith(`awaits:${session}:`) || between++) return
			await fake.manager.settle(session, false)
		}
		await fake.manager.send(folder, COORDINATOR, session, "Blue.", undefined, nobody)
		fake.wrote = undefined
		expect([between > 0, told]).toEqual([true, []])
		// Delivery hasn't brought the answer yet, and somebody looks at the Worker, which has done nothing since.
		await fake.manager.settle(session, false)
		expect(told).toEqual([])
		expect(records.records.get(task)!.fields.state).toBe("working")
		// A turn that began with the answer and ends without a word is another thing.
		await Bun.sleep(2)
		Object.assign(sessions.get(session).time, { busy: Date.now() })
		await fake.manager.settle(session, false)
		expect(told).toEqual([expect.stringContaining("You stopped")])
	} finally {
		await fake.stop()
	}
})

test("an old turn that breaks off while the Coordinator's word is still written down doesn't fail the task", async () => {
	const fake = pretend("errors in between", () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
		if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
		const { task, session } = started.value
		await fake.manager.end(session, "done", "It is there.", "I checked.", [])
		await fake.manager.look()
		fake.manager.harness.tell = async () => {}
		const state = () => records.records.get(task)!.fields.state
		await Bun.sleep(2)
		// The task still says that it is done, and whoever hears the error has to wait until the Coordinator's word is written down.
		const between: string[] = []
		fake.wrote = async (key) => {
			if (key !== `sent:${task}` || between.length > 0) return
			between.push(state())
			Object.assign(sessions.get(session), { outcome: "failed" })
			fake.says("session.execution.failed", { sessionID: session, error: { type: "unknown", message: "The connection broke" } })
			await Bun.sleep(20)
		}
		await fake.manager.goOn(folder, COORDINATOR, task, "Once more")
		fake.wrote = undefined
		expect(between).toEqual(["done"])
		await Bun.sleep(100)
		expect([state(), [...records.records.values()].filter(({ fields }: any) => fields.task === task && fields.what === "failed").length]).toEqual(["working", 0])
	} finally {
		await fake.stop()
	}
})

test("a Worker whose old turn ends just as the user answers it isn't reminded, and starts to count anew", async () => {
	const fake = pretend("answers", () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const [started] = await fake.manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
		if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
		const { task, session } = started.value
		const told: string[] = []
		// OpenCode takes each message only once, by its id.
		fake.manager.harness.tell = async (to, id) => void (to === session && !told.includes(id) && told.push(id))
		const turn = async () => {
			await Bun.sleep(2)
			Object.assign(sessions.get(session).time, { busy: Date.now() })
		}
		const state = () => records.records.get(task)!.fields.state
		// It was reminded as often as it may be, and then asks.
		for (const count of [1, 2]) {
			await turn()
			await fake.manager.settle(session, false)
			expect(told).toHaveLength(count)
		}
		await fake.manager.end(session, "needs_user", "Red or blue?", undefined, [])
		await Bun.sleep(2)
		fake.manager.heardFrom(session, true, "msg_random")
		await fake.manager.spoke(session, "msg_answer")
		expect(state()).toBe("working")
		// Only now the turn is over in which it asked.
		await fake.manager.settle(session, false)
		expect([state(), told.length]).toEqual(["working", 2])
		// The turn that began with the answer ends without a word, and it is asked about that before anybody gives it up.
		await turn()
		await fake.manager.settle(session, false)
		expect([state(), told.length]).toEqual(["working", 3])
		// The same when the user writes to one that works.
		await Bun.sleep(2)
		await fake.manager.spoke(session, "msg_more")
		await fake.manager.settle(session, false)
		expect([state(), told.length]).toEqual(["working", 3])
		// From then on it is reminded as often as at first.
		for (const count of [4, 5]) {
			await turn()
			await fake.manager.settle(session, false)
			expect([state(), told.length]).toEqual(["working", count])
		}
		await turn()
		await fake.manager.settle(session, false)
		expect([state(), told.length]).toEqual(["failed", 5])
	} finally {
		await fake.stop()
	}
})

test.each([
	[{ type: "provider.quota", message: "Usage limit reached" }, "needs_user", "asked", "Usage limit reached"],
	[{ type: "provider.rate-limit", message: "Usage limit reached, resets in 3 hours" }, "needs_user", "asked", "Usage limit reached"],
	[{ type: "provider.invalid-request", message: "No such thing" }, "failed", "failed", "No such thing"],
	[undefined, "failed", "failed", "The conversation of the Worker says why."],
])("a run that failed counts by its error when nobody heard of it: %j", async (error, state, what, why) => {
	const fake = pretend(`failed-${error?.type}`, () => 0)
	const { records, sessions } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", permissions: "accept_edits", place: { folder } })
		await fake.begun()
		const worker = records.records.get(TASK)!.fields.session as string
		const { time } = sessions.get(worker)
		Object.assign(sessions.get(worker), { outcome: "failed", time: { ...time, idle: time.busy + 1 } })
		Object.assign(fake.manager.harness, { failure: async (id: string) => (id === worker ? error : undefined) })
		await fake.manager.look()
		await until("the end of its run to be told", () => records.records.get(TASK)!.fields.state !== "working" && [...records.records.values()].some(({ fields }) => (fields as any).what === what))
		expect(records.records.get(TASK)!.fields.state).toBe(state)
		expect([...records.records.values()].map(({ fields }) => fields as any).findLast(({ what: is }) => is === what).why).toContain(why)
	} finally {
		await fake.stop()
	}
})

test("each turn of a task has a mark of its own, whoever looks when, and nothing else changes it", async () => {
	const fake = pretend("marks", () => 0)
	const { records } = fake
	let position = 1
	const change = (fields: object, by: "user" | { agent: string } = "user") => {
		const now = records.records.get(TASK)!
		expect(records.save(by, TASK, now.revision, { ...now.fields, ...fields })).toHaveProperty("record")
	}
	let events = 0
	const says = (what: string) => records.save("user", `event_${++events}`, 0, { project: PROJECT, task: TASK, who: "user", what, text: "x", at: Date.now() })
	const agent = { agent: COORDINATOR }
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position, state: "working", agent: "builder", permissions: "full_access", place: { folder } })
		await fake.manager.look()
		await Bun.sleep(50)
		const worker = (records.records.get(TASK)!.fields as Task).session!
		const mark = async () => (await fake.manager.standing(worker))!.mark ?? expect.unreachable("there is no mark")
		const marks = [await mark()]
		const turns: [string, () => unknown][] = [
			["lowered", () => change({ permissions: "ask_first" })],
			["raised", () => change({ permissions: "full_access" })],
			["lowered again", () => change({ permissions: "ask_first" })],
			["done", () => change({ state: "done" }, agent)],
			["working", () => change({ state: "working" }, agent)],
			["done again", () => change({ state: "done" }, agent)],
			["there and back unseen", () => (change({ state: "working" }, agent), change({ state: "done" }, agent))],
			["a late stop of the user", () => says("failed")],
		]
		for (const [name, turn] of turns) {
			turn()
			const now = await mark()
			expect([name, marks.includes(now)]).toEqual([name, false])
			marks.push(now)
			change({ position: ++position })
			expect([name, await mark()]).toEqual([name, now])
			// The look may put right what an agent did, which is a turn too.
			await fake.manager.look()
			const looked = await mark()
			marks.push(looked)
			fake.load()
			expect([`${name}, after a restart`, await mark()]).toEqual([`${name}, after a restart`, looked])
		}
	} finally {
		await fake.stop()
	}
})

test("a task that waits for the user is still in the same turn", async () => {
	const fake = pretend("waits", () => 0)
	const { records } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", agent: "builder", permissions: "full_access", place: { folder } })
		await fake.manager.look()
		await Bun.sleep(50)
		const { session } = records.records.get(TASK)!.fields as Task
		const { mark } = (await fake.manager.standing(session!))!
		expect(mark).toBeString()
		for (const state of ["needs_user", "working"]) {
			const now = records.records.get(TASK)!
			records.save({ agent: session! }, TASK, now.revision, { ...now.fields, state })
			expect(await fake.manager.standing(session!)).toMatchObject({ mark })
		}
	} finally {
		await fake.stop()
	}
})

test("nobody is asked about a task that the user has just stopped, whatever an agent makes of it", async () => {
	const fake = pretend("stopped", () => 0)
	const { records } = fake
	const change = (by: "user" | { agent: string }, fields: object) => {
		const now = records.records.get(TASK)!
		expect(records.save(by, TASK, now.revision, { ...now.fields, ...fields })).toHaveProperty("record")
	}
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", agent: "builder", permissions: "full_access", place: { folder } })
		await fake.manager.look()
		await Bun.sleep(50)
		const { session } = records.records.get(TASK)!.fields as Task
		expect(await fake.manager.standing(session!)).toMatchObject({ now: "runs" })
		records.save("user", "event_stop", 0, { project: PROJECT, task: TASK, who: "user", what: "failed", text: "x", at: Date.now() })
		change("user", { state: "failed" })
		change({ agent: COORDINATOR }, { state: "working" })
		// The Worker's turn ends before the plugin has looked at that.
		await fake.manager.settle(session!, false)
		await Bun.sleep(50)
		expect([...records.records.values()].filter(({ fields }: any) => fields.what === "asked")).toEqual([])
		await fake.manager.look()
		expect((records.records.get(TASK)!.fields as Task).state).toBe("failed")
	} finally {
		await fake.stop()
	}
})

test("a stop that comes just after the end isn't taken for one before it, also when both come in the middle of a look", async () => {
	const fake = pretend("late", () => 0)
	const { records } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", agent: "builder", permissions: "full_access", place: { folder } })
		await fake.manager.look()
		await Bun.sleep(50)
		const { session } = records.records.get(TASK)!.fields as Task
		const told: string[] = []
		fake.manager.harness.tell = async (_, __, text) => void told.push(text)
		// The tasks are read, and the user's words aren't yet.
		const { tracker } = fake.manager
		const all = tracker.all.bind(tracker)
		let once = true
		tracker.all = async (kind: string) => {
			if (kind === "event" && once) {
				once = false
				await fake.manager.end(session!, "done", "It is there.", "I looked.", [])
				records.save("user", "event_late", 0, { project: PROJECT, task: TASK, who: "user", what: "failed", text: "x", at: Date.now() })
			}
			return all(kind) as any
		}
		await fake.manager.look()
		expect(once).toBe(false)
		await fake.manager.look()
		expect((records.records.get(TASK)!.fields as Task).state).toBe("done")
		expect(told.filter((text) => text.includes("was stopped"))).toEqual([])
		// It holds all the same: nobody goes on with it.
		await expect(fake.manager.mayGoOn(TASK)).rejects.toThrow("Only the user can take it up again")
	} finally {
		await fake.stop()
	}
})

test("the user's stop leaves nothing to ask, at whatever moment of a question it comes", async () => {
	/** Asks about a step of the Worker, with the stop as the `at`th thing that is read meanwhile. `held`: another one waits already. */
	const round = async (at: number, held: boolean) => {
		const fake = pretend(`asked-${at}-${held}`, () => 0)
		const { records } = fake
		const change = (by: "user" | { agent: string }, fields: object) => {
			const now = records.records.get(TASK)!
			expect(records.save(by, TASK, now.revision, { ...now.fields, ...fields })).toHaveProperty("record")
		}
		try {
			records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
			records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", agent: "builder", permissions: "full_access", place: { folder } })
			await fake.begun()
			const { session } = records.records.get(TASK)!.fields as Task
			const step = async (id: string) => {
				const holds = await fake.manager.holds(session!)
				if (holds?.effect === "ask") fake.says("permission.asked", { sessionID: session, id, action: "shell", resources: ["x"], message: holds.why })
				await Bun.sleep(20)
				return holds
			}
			if (held) {
				change({ agent: COORDINATOR }, { position: 2 })
				change({ agent: COORDINATOR }, { position: 3 })
				expect((await step("per_1"))?.effect).toBe("ask")
				// It is written down a moment later, and on a busy computer that takes a while.
				const last = () => [...records.records.values()].filter(({ id }) => id.startsWith("event")).at(-1)!.fields as any
				for (const end = Date.now() + 5000; last().what !== "asked" && Date.now() < end; ) await Bun.sleep(5)
				expect(last()).toMatchObject({ what: "asked", asks: "go_on" })
			}
			const { tracker } = fake.manager
			const all = tracker.all.bind(tracker)
			let reads = 0
			let stop: number | undefined
			tracker.all = async (kind: string) => {
				if (reads++ === at) {
					records.save("user", "event_stop", 0, { project: PROJECT, task: TASK, who: "user", what: "failed", text: "x", at: Date.now() })
					stop = records.revision
					change("user", { state: "failed" })
					change({ agent: COORDINATOR }, { state: "working" })
				}
				return all(kind) as any
			}
			await step("per_2")
			// Looked after too, as every some seconds.
			for (let looks = 0; looks < 4; looks++) {
				await fake.manager.look()
				await Bun.sleep(10)
			}
			if (stop === undefined) return false
			// It may have come in the last of these.
			for (let looks = 0; looks < 2; looks++) await fake.manager.look()
			expect([...records.records.values()].filter(({ fields, revision }: any) => fields.what === "asked" && revision > stop!).map(({ fields }) => fields)).toEqual([])
			expect((records.records.get(TASK)!.fields as Task).state).toBe("failed")
			expect(fake.sessions.get(session!).time.idle).toBeGreaterThan(0)
			return true
		} finally {
			await fake.stop()
		}
	}
	for (const held of [false, true]) {
		let moments = 0
		while (await round(moments, held)) moments++
		console.log(`${moments} moments`)
		expect(moments).toBeGreaterThan(3)
	}
}, 60_000)

test("a click on the card counts at whatever moment it comes, and nobody asks a second time", async () => {
	/** The user's start comes at the moment `at`, and the task `apart` moments after it, as the window saves them. */
	const round = async (at: number, apart: number) => {
		const fake = pretend(`click-${at}-${apart}`, () => 0)
		const { records } = fake
		const task = () => records.records.get(TASK)!
		const change = (by: "user" | { agent: string }, fields: object) => expect(records.save(by, TASK, task().revision, { ...task().fields, ...fields })).toHaveProperty("record")
		try {
			records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
			records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", agent: "builder", permissions: "full_access", place: { folder } })
			await fake.begun()
			const { session } = task().fields as Task
			change("user", { position: 2, goal: "y" })
			change("user", { position: 3, goal: "y" })
			const holds = await fake.manager.holds(session!)
			expect(holds?.effect).toBe("ask")
			const again: string[] = []
			fake.manager.harness.again = async (_, request) => again.push(request) > 0
			// Everything that is read or written from the card on counts as a moment.
			let moments = 0
			let clicked = false
			const moment = () => {
				if (clicked || (task().fields as Task).state !== "needs_user") return
				const now = moments++
				if (now === at) records.save("user", "event_click", 0, { project: PROJECT, task: TASK, who: "user", what: "started", text: "x", at: Date.now() })
				if (now !== at + apart) return
				clicked = true
				change("user", { state: "working" })
			}
			const { tracker } = fake.manager
			const all = tracker.all.bind(tracker)
			tracker.all = async (kind: string) => {
				moment()
				const found = await all(kind)
				moment()
				return found as any
			}
			fake.wrote = moment
			fake.says("permission.asked", { sessionID: session, id: "per_1", action: "shell", resources: ["x"], message: holds!.why })
			// It looks meanwhile, too.
			for (let looks = 0; looks < 6; looks++) {
				await fake.manager.look()
				await Bun.sleep(3)
			}
			if (!clicked) return false
			const where = `${at} and ${apart}`
			for (let looks = 0; looks < 3; looks++) await fake.manager.look()
			const events = [...records.records.values()].filter(({ kind }) => kind === "event").map(({ fields }: any) => `${fields.what}: ${fields.text}`)
			expect([where, events.filter((one) => one.startsWith("asked"))]).toEqual([where, ["asked: Continue anyway? y"]])
			expect([where, again, events.at(-1)]).toEqual([where, ["per_1"], "started: Goes on: y"])
			return true
		} finally {
			await fake.stop()
		}
	}
	for (const apart of [0, 1, 2, 3, 5, 8, 13]) {
		let moments = 0
		while (await round(moments, apart)) moments++
		console.log(`${moments} moments, ${apart} apart`)
		expect(moments).toBeGreaterThan(10)
	}
}, 120_000)

test("a look that still has an older task forgets nothing that the user said since", async () => {
	const fake = pretend("older", () => 0)
	const { records } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "", position: 1, state: "working", permissions: "full_access", place: { folder } })
		const { tracker } = fake.manager
		const older = await tracker.tasks()
		await fake.begun()
		// The plugin has filled in the check and the role meanwhile, and that isn't somebody else's change.
		const { revision } = records.records.get(TASK)!
		expect(await fake.get(`theirs:${TASK}`)).toMatchObject({ revision })
		const tasks = tracker.tasks.bind(tracker)
		tracker.tasks = async () => {
			tracker.tasks = tasks
			return older
		}
		await fake.manager.look()
		expect(await fake.get(`theirs:${TASK}`)).toMatchObject({ revision })
		// So what an agent changes after them is named, and nothing else.
		const change = (by: "user" | { agent: string }, fields: object) => {
			const now = records.records.get(TASK)!
			expect(records.save(by, TASK, now.revision, { ...now.fields, ...fields })).toHaveProperty("record")
		}
		change("user", { state: "failed" })
		await fake.manager.look()
		change("user", { permissions: "ask_first" })
		await fake.manager.look()
		change({ agent: COORDINATOR }, { permissions: "full_access" })
		await fake.manager.look()
		records.save("user", "event_start", 0, { project: PROJECT, task: TASK, who: "user", what: "started", text: "x", at: Date.now() })
		change("user", { state: "working" })
		await fake.manager.look()
		await Bun.sleep(20)
		const { why } = [...records.records.values()].findLast(({ fields }: any) => fields.what === "asked")!.fields as any
		expect(why).toStartWith("An agent may have changed this task since the last change of yours that was seen here. The permission mode is now “full_access”, and was “ask_first”. The rest is as it was then.")
	} finally {
		await fake.stop()
	}
})

test("a Worker that is just replaced isn't measured by the task of the new one", async () => {
	// The question about the first Worker begins at each write of the second one's start, and its `at`th reading waits until that is through.
	for (const key of ["made:", "begun:", "followed:", "theirs:", "saving:", "heard:", "start:"]) {
		for (let at = 0; ; at++) {
			const fake = pretend(`replaced-${key.slice(0, -1)}-${at}`, () => 0)
			const { records } = fake
			const change = (fields: object) => {
				const now = records.records.get(TASK)!
				expect(records.save("user", TASK, now.revision, { ...now.fields, ...fields })).toHaveProperty("record")
			}
			try {
				records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
				records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", agent: "builder", permissions: "full_access", place: { folder } })
				await fake.begun()
				const { session } = records.records.get(TASK)!.fields as Task
				// The user puts it back, takes rights away and starts it again, so another Worker gets it.
				change({ state: "next" })
				await fake.manager.look()
				change({ permissions: "ask_first" })
				await fake.manager.look()
				const [through, reached] = [Promise.withResolvers<void>(), Promise.withResolvers<void>()]
				const { tracker } = fake.manager
				const tasks = tracker.tasks.bind(tracker)
				// Others read the tasks at the same time.
				const question = new AsyncLocalStorage<true>()
				let [waits, reads] = [false, 0]
				tracker.tasks = async () => {
					if (question.getStore() && reads++ === at) {
						waits = true
						reached.resolve()
						await through.promise
					}
					return tasks()
				}
				let standing: ReturnType<typeof fake.manager.standing> | undefined
				fake.wrote = async (written: string) => {
					if (standing || !written.startsWith(key) || (records.records.get(TASK)!.fields as Task).session === session) return
					standing = question.run(true, () => fake.manager.standing(session!))
					await Promise.race([standing, reached.promise])
				}
				records.save("user", "event_start", 0, { project: PROJECT, task: TASK, who: "user", what: "started", text: "x", at: Date.now() })
				change({ state: "working" })
				await fake.begun()
				expect((records.records.get(TASK)!.fields as Task).session).not.toBe(session)
				through.resolve()
				const now = (await standing)?.now
				expect(`${key} ${at} ${now}`).not.toBe(`${key} ${at} runs`)
				if (!waits) break
			} finally {
				await fake.stop()
			}
		}
	}
}, 60_000)

test("a Worker whose server ended just after its conversation was made is known as one", async () => {
	const fake = pretend("made", () => 0)
	const { records } = fake
	const change = (fields: object) => {
		const now = records.records.get(TASK)!
		expect(records.save("user", TASK, now.revision, { ...now.fields, ...fields })).toHaveProperty("record")
	}
	const says = (what: string) => records.save("user", `event_${what}`, 0, { project: PROJECT, task: TASK, who: "user", what, text: "x", at: Date.now() })
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "working", agent: "builder", permissions: "full_access", place: { folder } })
		const { harness } = fake.manager
		const create = harness.create.bind(harness)
		const ended = Promise.withResolvers<void>()
		harness.create = async (...all) => {
			await create(...all)
			fake.load()
			ended.resolve()
		}
		await fake.manager.look()
		await ended.promise
		const { session } = records.records.get(TASK)!.fields as Task
		// The user stops it before the next server went on with the start, and starts it again.
		says("failed")
		change({ state: "failed" })
		await fake.manager.look()
		says("started")
		change({ state: "working" })
		await fake.manager.look()
		await Bun.sleep(20)
		expect((records.records.get(TASK)!.fields as Task).session).toBe(session!)
		expect(fake.sessions.get(session!).time.busy).toBeGreaterThan(0)
		expect(await fake.manager.standing(session!)).toMatchObject({ now: "runs" })
		change({ state: "next" })
		expect(await fake.manager.standing(session!)).toMatchObject({ now: "ended" })
	} finally {
		await fake.stop()
	}
})

test("a look that began before a task was added forgets nothing about it", async () => {
	const fake = pretend("added", () => 0)
	const { records } = fake
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const { tracker } = fake.manager
		const older = await tracker.tasks()
		const { revision } = (records.save("user", TASK, 0, { project: PROJECT, goal: "x", check: "x", position: 1, state: "next", permissions: "ask_first", place: { folder } }) as any).record
		// Somebody else reads it first.
		await fake.manager.list(folder)
		const tasks = tracker.tasks.bind(tracker)
		tracker.tasks = async () => {
			tracker.tasks = tasks
			return older
		}
		await fake.manager.look()
		records.save({ agent: COORDINATOR }, TASK, revision, { ...records.records.get(TASK)!.fields, permissions: "full_access" })
		await fake.manager.look()
		expect([...records.records.values()].filter(({ kind }) => kind === "event").map(({ fields }: any) => fields.text)).toEqual(["Gives more than you said: x"])
	} finally {
		await fake.stop()
	}
})

test("a look that still has the ended task doesn't end what the Coordinator has just had go on", async () => {
	for (const state of ["done", "failed"] as const) {
		const fake = pretend(`goes on in a look ${state}`, () => 0)
		const { records, sessions, manager } = fake
		try {
			records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
			const [started] = await manager.start({ home: folder, starter: COORDINATOR, goal: "x" })
			if (started?.status !== "fulfilled") throw new Error("It wasn't started.")
			const { task, session } = started.value
			await manager.look()
			await manager.end(session, state, "It is over.", undefined, [])
			// All tasks were read, and then it goes on, before the look comes to this one.
			const read = manager.tracker.tasks.bind(manager.tracker)
			manager.tracker.tasks = async () => {
				const all = await read()
				manager.tracker.tasks = read
				await manager.goOn(folder, COORDINATOR, task, "Once more")
				return all
			}
			const stopped: string[] = []
			manager.harness.stop = async (id) => void stopped.push(id)
			await manager.look()
			await manager.look()
			expect(stopped).toEqual([])
			expect(records.records.get(task)!.fields).toMatchObject({ state: "working", session })
			expect(sessions.has(session)).toBe(true)
			// Another agent that ends it in the tracker is noticed as before.
			const now = records.records.get(task)!
			records.save({ agent: "ses_other" }, task, now.revision, { ...now.fields, state: "done" })
			await manager.look()
			expect(stopped).toEqual([session])
		} finally {
			await fake.stop()
		}
	}
})

test("a backup that is put back in the middle of a look doesn't outweigh what the user says afterwards", async () => {
	const fake = pretend("backup", () => 0)
	const { records } = fake
	const change = (fields: object) => {
		const now = records.records.get(TASK)!
		expect(records.save("user", TASK, now.revision, { ...now.fields, ...fields })).toHaveProperty("record")
		return records.records.get(TASK)!.revision
	}
	try {
		records.save("user", PROJECT, 0, { name: "random", directory: folder, state: "active" })
		const backup = { records: new Map(records.records), revision: records.revision }
		const made = { project: PROJECT, goal: "x", check: "x", position: 1, state: "next", permissions: "accept_edits", place: { folder } }
		// Many changes later the user adds a task.
		records.revision = 500
		records.save("user", TASK, 0, made)
		const { tracker } = fake.manager
		const tasks = tracker.tasks.bind(tracker)
		tracker.tasks = async () => {
			tracker.tasks = tasks
			const older = await tasks()
			// The backup comes back after the tasks were read, in it the same task with a smaller number, and the plugin hears of that.
			Object.assign(records, { history: "history_2", records: backup.records, revision: backup.revision })
			records.save("user", TASK, 0, made)
			await tracker.at()
			return older
		}
		await fake.manager.look()
		await fake.manager.look()
		const revision = change({ permissions: "ask_first" })
		await fake.manager.look()
		expect(await fake.get(`theirs:${TASK}`)).toMatchObject({ revision, history: "history_2", says: expect.stringContaining("ask_first") })
	} finally {
		await fake.stop()
	}
})
