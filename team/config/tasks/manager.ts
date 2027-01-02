// Starts tasks, follows their sessions and writes down what happens to them. There is one for the whole server, whatever
// folders the plugin runs in, so nothing is done by two of them.
//
// Everything that takes more than one step is written into OpenCode's storage before the first one: a task to start as a
// `Plan`, and the rest as a `Job`. Every step can be done twice without harm, because all ids are chosen beforehand. So
// after a kill at any moment the next look goes on where it ended.

import { randomBytes } from "node:crypto"
import { existsSync, readFileSync, realpathSync, statSync } from "node:fs"
import { basename, dirname, join, relative } from "node:path"
import type { Plugin } from "@opencode/plugin"
import { GitHub } from "../pull-requests/github.ts"
import type { Merge } from "../pull-requests/rules.ts"
import { match } from "../setups/denied.ts"
import { Background, commitsIn, type Waited, type Work } from "./background.ts"
import { branchOf, brief as briefForAttempt, Duels, LIMIT, ownBranch, SESSION as DUEL } from "./duels.ts"
import { type Choice, DEFAULT, type Failure, Harness, Pass, type Session } from "./harness.ts"
import { Lapses, type Lapsed, TICK_MS, type Told as ToldOfLapses } from "./lapses.ts"
import { granted, loosens, type Mode, MODE, modeOf, MODES, rules } from "./modes.ts"
import type { Policy } from "./policy.ts"
import { gitHub } from "../setups/ours.ts"
import { configFolder } from "../setups/setup.ts"
import { refused } from "../setups/threads.ts"
import { NAMES, tokens, type Which, WHICH } from "../setups/tokens.ts"
import { agreed, type Given, given, type Raise, rank, type Rights, RIGHTS, same } from "./raised.ts"
import { type Author, Conflict, idOf, isUser, type Kept, Later, newId, type Project, Refused, type State, type Task, Tracker, Unreachable } from "./tracker.ts"
import { look as lookAtUndo, type Look, madeIn, undo } from "./undo.ts"
import { abroad, added, answered, answeredLate, arrived, brief, changed, crossed, goesOn, happened, inShort, held, interrupted, line, mergeEnded, noticed, nudge, prepared, question, raised, removed, report, result, settled, unanswered, undoing, unheard } from "./words.ts"

const HALTED = "The task is done, and the user stopped its Worker, which was doing something more for them. Only the user can have it go on now."
/** When a run ended, and which messages of the user its agent hadn't read by then. */
interface End {
	at: number
	unread: string[]
}
/** Stands in place of the session that ended its task itself, while it does what the user wrote to it since. */
const LIFTED = "lifted"

/** How long GitHub may take for an answer. */
const GITHUB_MS = 30_000
const SECOND = 1000
const HOUR = 3_600_000
const DAY = 24 * HOUR
/** So long the window may take between the event of a stop and the change of the task. */
const BETWEEN_MS = 10_000
const MINUTE = 60_000
const BACK = "Its task was put back for later."
/** Whether a limit of the user's is used up, and not only the pace too high. */
const isUsedUp = ({ type = "", message = "", response }: Failure = {}) => USED_UP.includes(type) || (type === "provider.rate-limit" && USED_UP_WORDS.test(`${message} ${response?.body ?? ""}`))
/** So long after a step has begun OpenCode may take to say which messages went into it. */
const HANDED_MS = 1000
/** So long the message that has a Worker go on may be on its way. */
const ARRIVES_MS = 30_000
/** Only this one ends with a word of the user, because the task may still give all that its Worker has. */
/** The approvals of such a hold begin with it, and the window knows them by it: format/held.json. */
export const MISSED = "A change of this task was missed, so it isn't known whether you took something away from it."
const REMOVED = "Its task was removed."
/** So long a tool call waits for a tracker that doesn't answer, such as while it is started again. */
const TRACKER_MS = 5000

/** The errors of a model that mean that a limit is used up. The window asks the user what to do then. The same list is in
 * crates/opencode/src/halts.rs. */
const USED_UP = ["provider.quota", "provider.chatgpt-limit", "provider.chatgpt-workspace-limit", "provider.go-limit", "provider.budget-limit", "provider.model-budget-limit", "provider.free-limit", "provider.go-active"]
const USED_UP_WORDS = /usage limit|usage_limit_reached|subscription limit reached|"ratelimittype"/i

type What = "started" | "finished" | "failed" | "merged" | "undone" | "decided" | "wrote" | "asked" | "answered"
type LeadsTo = { session: string } | { commit: string } | { pull_request: string }

/** What a task said at one revision (`saying`). */
interface Seen {
	revision: number
	says: string
	/** The row of changes that the revision counts. */
	history: string
}

/** What a Worker keeps from its beginning to its end. */

/** The changes of a task since its Worker began. */
interface Followed {
	/** The Worker. */
	session: string
	/** The last one that was seen, and what it says. */
	revision: number
	history: string
	last: Rights
	/** What the Worker began with, and which of it was taken away since. Anybody can take something away, and only the user can give
	 * it back. */
	had: Rights
	taken: (keyof Rights)[]
	/** The mode that allows the least of those that the task had since the user last chose one. Nothing for a task without a mode. */
	least?: Mode
	/** Whether the task was put back for later since. Then this Worker is through, until the user has it go on. */
	back: boolean
	/** Whether the task is open, done, failed or put back, */
	phase: string
	/** and the change with which that, or what it gives, became as it is. */
	turned: number | undefined
	/** Whether one went by unseen. The tracker keeps only the last one, so nobody can say what it was. */
	missed: boolean
}

/** A Worker that a task is about to name, in a save from the revision `from`. */
interface Beginning {
	task: string
	session: string
	from: number
	had: Rights
}

/** Whether the Worker of a session may still work on its task, and why not. */
export interface Standing {
	task: string
	/** The Worker, also when a subagent of it was asked about. */
	session: string
	/** "less": something that it began with was taken away, or may have been. "unknown": the tracker doesn't answer. */
	now: "runs" | "ended" | "less" | "unknown"
	why: string
	/** Of a task that is still there. */
	goal?: string
	/** What the tracker calls it. A Worker that ended its task itself still "runs", because it may answer. */
	state?: string
	/** Another one each time that the task goes on, ends or gives something else, and with each stop and start of the user. Nothing
	 * when that isn't known: then no earlier word of the user counts. */
	mark?: string
	/** "less" only because of a lower mode: the one that holds now. */
	mode?: Mode
}

/** What the user last said about a task, in an event of their own. No agent can make or change one. */
interface Word {
	/** The event's number. */
	revision: number
	at: number
	/** The state that the task has to have, or nothing when they started it. */
	stopped?: "done" | "failed"
}

/** Written down before a task's state is saved, so that it is known as this plugin's own when the answer gets lost. */
interface Saving {
	as: string
	/** The revision that it was made from. */
	from: number
	state: State
	history: string
}

/** What a task takes back: these commits of another one. */
interface Undoes {
	of: string
	commits: string[]
}

/** A Worker that wrote to another agent and may end its turn until the answer comes. */
interface Waiting {
	/** A session, or the id of a project. */
	to: string
	at: number
}

/** What this plugin itself knows about a session that it made for a task. The tracker's record can be changed by any agent. */
interface Worker {
	task: string
	project: string
	directory: string
	/** Nobody else works in its folder. */
	alone: boolean
}

/** The Worker that this plugin made last for a task. The record names one too, but any agent can change that. */
interface Made {
	task: string
	project: string
	session: string
}

/** A task on its way to its first message. */
interface Plan {
	task: string
	/** The revision of the record that this was made from, 0 for a new one. */
	revision: number
	fields: Task & { session: string }
	home: string
	/** The session in whose name it is written down. */
	as: string
	/** The Coordinator that hears of the result. */
	parent?: string
	/** Nothing when the user started it. */
	starter?: string
	mode?: Mode
	why?: string
	at: number
	undo?: { of: string; look: Look }
	/** How far it is. */
	saved?: boolean
	making?: boolean
	/** All that it says is the user's word. */
	theirs?: boolean
	/** The Worker that had the task before. */
	before?: string
	/** Its check is the Coordinator's, in a task that somebody else wrote. */
	added?: boolean
	directory?: string
	prepared?: string
	/** An attempt in a duel (duels.ts). The tracker doesn't say its model. */
	attempt?: { letter: string; model: Choice; base?: string }
}

type Step =
	| { save: { as: string; id: string; fields: object } }
	/** Changes a task, whatever else was changed in it. With `yields` only the user's word ends it, and not what an agent made of it. */
	| { change: { as: string; task: string; session?: string; yields?: true; set?: Partial<Task>; add?: { commits: string[]; pull_requests: string[] } } }
	| { tell: { session: string; id: string; text: string; label: string; wake: boolean; about?: string } }
	| { keep: { key: string; value: string | Waiting | Undoes | Seen | { summary: string; check?: string; at: number } } }

interface Job {
	id: string
	at: number
	/** Those about one task are done in their order. */
	about: string
	steps: Step[]
	next: number
}

/** A merge that GitHub was asked for, in the project in the folder `home`. */
type Landing = Merge & { home: string }

/** A merge that waits for the checks of its pull request. Nobody waits in a call for it: each look tries it again. */
export interface Wait {
	repository: string
	pull: number
	url: string
	title: string
	/** The newest commit when it was asked for. Another one ends the waiting. */
	head: string
	home: string
	/** The Coordinator that asked for it and hears what became of it, and its role. */
	coordinator: string
	agent: string
	why?: string
	at: number
	/** The address of the checks' run, once there is one. */
	run?: string
	/** The Coordinator called it off when GitHub had been asked to merge and hadn't said what became of it. Nothing more is asked
	 * for then: it is only found out and told. */
	off?: true
	/** What became of it, from when that is certain until the Coordinator was told. */
	end?: { merged: boolean; text: string; at: number }
}

/** What a try to merge came to. `later`: GitHub or the tracker gave no answer. Plain data, because OpenCode loads the files of each
 * plugin apart, so one can't tell the other's errors by their class. */
export type Tried = { merged: string } | { waits: string | undefined } | { later: string } | { refused: string }

/** What ../pull-requests gives: one try with all its rules, and how long to wait between two and for GitHub, in milliseconds. */
export interface Merger {
	attempt(wait: Wait): Promise<Tried>
	every: number
	silent: number
}

/** When a waiting merge is tried next, and how it went so far. */
interface Tries {
	next: number
	/** Tries in a row without an answer, and the pauses between them together. Only these count as the time that nothing answered,
	 * and not a night in which the computer slept. */
	failed: number
	silent: number
	/** The pause before `next`. */
	pause: number
}

/** At most so long between two tries while GitHub doesn't answer. */
const SILENT_MS = 5 * 60_000

export interface Wish {
	home: string
	/** The agent that starts it, or nothing when the user does. */
	starter?: string
	/** One that is in the tracker already. */
	record?: Kept<Task>
	goal: string
	agent?: string
	models?: Choice[]
	permissions?: Mode
	where?: "worktree" | "folder"
	folder?: string
	branch?: string
	check?: string
	issue?: string
	why?: string
	undo?: { of: string; look: Look }
}

export interface Started {
	task: string
	session: string
	directory: string
}

/** What the task gives may be an agent's word, and is more than the Coordinator may give. The user can still want it. */
class NotTheirs extends Refused {}

/** Somebody changed the task meanwhile, so it has to be looked at again. */
class Changed extends Refused {}

/** What went wrong and was written down as the end of the task. */
class NotStarted extends Error {}

const message = (at: number, ...words: (string | number)[]) =>
	// Like the ids that OpenCode makes at that time, so that it sorts with them.
	`msg_${((BigInt(at) * 4096n) & 0xffff_ffff_ffffn).toString(16).padStart(12, "0")}${idOf("x", ...words).slice(2, 16)}`

const idsOf = (denied: Lapsed[]) => denied.map(({ id }) => id).sort().join(" ")

const words = (problem: unknown) => {
	const found = problem as { message?: string; data?: { message?: string } }
	return found?.data?.message || found?.message || String(problem)
}

export class Manager {
	readonly harness = new Harness(() => this.#ctx(), (directory) => [...this.#contexts].find((ctx) => ctx.location.directory === directory))
	readonly duels: Duels
	/** The requests for permission that the user doesn't answer. */
	readonly lapses = new Lapses({
		limit: () => this.#policy.request_minutes * MINUTE,
		running: () => performance.now(),
		now: () => Date.now(),
		root: async (session) => (await this.#above(session)).id,
		folder: async (session) => (await this.harness.session(session))?.location.directory ?? "/",
		deny: (session, request, text) => this.harness.again(session, request, text),
		decided: (root, one, allowed, same) => this.#decided(root, one, allowed, same),
		isThere: (root) => this.#canHear(root),
		keep: async (id, one) => void (one ? await this.#storage.set(`denied:${id}`, one as any) : await this.#storage.remove(`denied:${id}`)),
		kept: () => this.#stored<Lapsed>("denied:"),
		changed: (told) => {
			const [tell] = this.#windows.values()
			void tell?.(told).catch((problem) => this.#say(problem))
		},
		words: () => unheard(this.#policy.request_minutes),
		problem: (problem) => this.#say(problem),
	})

	constructor(readonly tracker = new Tracker()) {
		this.duels = new Duels(this.#forDuels())
		this.tracker.saw = (task) => {
			this.#follow(task)
			this.#give(task.id, given(this.#given.get(task.id), task, this.#historyOf(task), this.#begins.get(task.id)?.session))
		}
	}

	readonly #contexts = new Set<Plugin.Context>()
	/** How each of them tells the windows what waits and what was denied. All windows hear any of them. */
	readonly #windows = new Map<Plugin.Context, (told: ToldOfLapses) => Promise<unknown>>()
	readonly #locks = new Map<string, Promise<unknown>>()
	/** What a session waits for the user with. */
	readonly #waits = new Map<string, Map<string, string>>()
	/** The steps of each Worker and its subagents that are asked about because a change was missed. */
	readonly #paused = new Map<string, Map<string, string>>()
	/** The ended tasks that were looked at, with their revision. */
	readonly #seen = new Map<string, string>()
	#made: Map<string, Made> | undefined
	#said: { of?: unknown; words: Map<string, Word> } = { words: new Map() }
	/** The last revision at which each task was seen open. */
	readonly #open = new Map<string, { revision: number; history: string }>()
	/** Merges that a call waits for right now. */
	readonly #landing = new Set<string>()
	/** Who tries the merges that wait: one for each folder that ../pull-requests runs in, and any of them does. */
	readonly #mergers = new Set<Merger>()
	/** When each of them is tried next, and since when nobody answered for it. A restart tries all at once. */
	readonly #tries = new Map<string, Tries>()
	#merging = false
	/** Tasks that the user started, while that is looked at. */
	readonly #starting = new Set<string>()
	/** The Workers that sessions work for, which never changes. */
	readonly #workers = new Map<string, { session: string; task: string }>()
	/** Sessions whose last message says that it is the user's, and when it came. */
	readonly #spoken = new Map<string, number>()
	/** What the user wrote to each conversation and its agent hasn't read, by the ids of the messages. */
	readonly #unread = new Map<string, Set<string>>()
	/** The message with which the user had the Worker of a task go on, while nothing else did since (`sent`). */
	readonly #wentOn = new Map<string, { sent: number; message: string }>()
	/** What went wrong the last time that a task was looked after, so that it is said once. */
	readonly #troubles = new Map<string, string>()
	/** What sessions left running when they ended their turn. */
	readonly #background = new Background()
	/** The sessions whose run tries a used-up limit again. */
	readonly #limited = new Set<string>()
	/** Workers that have ended their task, and when, until their run is over. */
	readonly #ending = new Map<string, number>()
	/** Workers whose last run was ended by `#endLate`, and not by the user. */
	readonly #cutShort = new Set<string>()
	/** What is known of the tasks whose Workers began here. It is written down a little later, and a kill before that only makes a
	 * change count as missed. */
	#followed = new Map<string, Followed>()
	#unwritten = new Set<string>()
	/** What the user said that each task gives, and who gave it more. */
	readonly #given = new Map<string, Given>()
	readonly #ungiven = new Set<string>()
	/** The Workers that are just being named in their tasks. */
	readonly #begins = new Map<string, Beginning>()
	#policy!: Policy
	#timer: ReturnType<typeof setInterval> | undefined
	#seconds: ReturnType<typeof setInterval> | undefined
	/** Ends hearing of tokens that come. */
	#hearsTokens: (() => void) | undefined
	#listening: { to: Plugin.Context; end: AbortController } | undefined
	#looking = false
	#checked = 0
	#heldAt = 0
	#complained = ""

	/** The one of this server. The plugin is loaded once for each folder. */
	static of(): Manager {
		const all = globalThis as { [name: symbol]: unknown }
		return (all[Symbol.for("projectile-committing.tasks")] ??= new Manager()) as Manager
	}

	join(ctx: Plugin.Context, policy: Policy, home: string, tell: (told: ToldOfLapses) => Promise<unknown>) {
		this.#policy = policy
		this.#contexts.add(ctx)
		this.#windows.set(ctx, tell)
		this.harness.projects.set(ctx.location.directory, ctx.location.project.id)
		this.harness.homes.set(ctx.location.directory, home)
		if (this.#contexts.size === 1) this.#listen(ctx)
		tokens().sentAway = (session, which) => this.#sentAway(session, which)
		this.#hearsTokens ??= tokens().onChange(() => void this.#tokensCame().catch((problem) => this.#say(problem)))
		this.#timer ??= setInterval(() => void this.look(), policy.look_every_seconds * SECOND)
		this.#seconds ??= setInterval(() => void this.lapses.tick(), TICK_MS)
		return () => {
			this.#contexts.delete(ctx)
			this.#windows.delete(ctx)
			if (this.#listening?.to !== ctx) return
			if (this.#contexts.size > 0) return this.#listen(this.#ctx())
			this.#listening.end.abort()
			this.#listening = undefined
			clearInterval(this.#timer)
			clearInterval(this.#seconds)
			this.#timer = this.#seconds = undefined
			this.#hearsTokens?.()
			this.#hearsTokens = undefined
		}
	}

	get policy() {
		return this.#policy
	}

	#ctx(): Plugin.Context {
		const [first] = this.#contexts
		if (!first) throw new Unreachable("OpenCode is stopping.")
		return first
	}

	get #storage() {
		return this.#ctx().storage
	}

	#forDuels() {
		const manager = this
		return {
			tracker: this.tracker,
			harness: this.harness,
			get policy() {
				return manager.#policy
			},
			get storage() {
				return manager.#storage
			},
			tasks: () => manager.#tasks(),
			task: (id: string) => manager.#task(id),
			stored: <T>(prefix: string) => manager.#stored<T>(prefix),
			one: <T>(key: string, work: () => Promise<T>) => manager.#one(key, work),
			do: (about: string, steps: Step[]) => manager.#do(about, steps),
			withModel,
			endedByUser: (task: Kept<Task>) => manager.#endedByUser(task),
			works,
			runsBehind: (session: string) => manager.#background.of(session).running.size > 0,
			message,
			home: async (project: string) => (await manager.tracker.all<Project>("project")).find(({ id }) => id === project)?.fields.directory,
		}
	}

	/** One after the other for the same key. */
	async #one<T>(key: string, work: () => Promise<T>): Promise<T> {
		const before = this.#locks.get(key) ?? Promise.resolve()
		const mine = before.catch(() => {}).then(work)
		this.#locks.set(key, mine)
		try {
			return await mine
		} finally {
			if (this.#locks.get(key) === mine) this.#locks.delete(key)
		}
	}

	async #stored<T>(prefix: string): Promise<T[]> {
		return (await this.#entries(prefix)).map(({ value }) => value as T)
	}

	async #entries(prefix: string): Promise<{ key: string; value: unknown }[]> {
		const all: { key: string; value: unknown }[] = []
		for (let after: string | undefined; ; ) {
			const { entries, next } = await this.#storage.scan({ prefix, limit: 100, ...(after !== undefined && { after }) })
			all.push(...entries)
			if (next === undefined) return all
			after = next
		}
	}

	// Starting

	/** Starts one task for each model that is named, or one with the model of who starts it. */
	async start(wish: Wish): Promise<PromiseSettledResult<Started>[]> {
		const plans = await this.#plans(wish)
		for (const plan of plans) await this.#storage.set(`start:${plan.task}`, plan as any)
		return Promise.allSettled(plans.map((plan) => this.#one(`task:${plan.task}`, () => this.#carryOut(plan))))
	}

	/** Suggests a duel to the user: the same task for each of several models. It uses the limits that many times, so it starts
	 * only by their click, and what starts then is their own word. */
	async suggest(wish: Wish & { starter: string; models: Choice[]; kind_of_work: string }): Promise<string> {
		const { home, starter, goal, models, kind_of_work, why } = wish
		const { most } = this.#policy.duel
		if (models.length > most) throw new Refused(`A duel is between ${most} models at most.`)
		const project = await this.tracker.project(home)
		const role = wish.agent ?? "builder"
		await this.harness.agent(home, role)
		const mode = await this.mode(starter, wish.permissions ?? this.#policy.ready[role]?.permissions, home, role)
		const known = await this.harness.models(home)
		for (const model of models) mustExist(model, known)
		const place = await this.#place({ ...wish, where: wish.where ?? "worktree" }, await this.harness.project(home), models.length)
		if ("folder" in place) throw new Refused("In a duel each attempt has a worktree of its own. Leave `where` and `folder` out.")
		await this.#countStarts(starter, 1)
		const last = Math.max(0, ...(await this.tracker.tasks()).filter(({ fields }) => fields.project === project.id).map(({ fields }) => fields.position))
		const task: Task = { project: project.id, goal, agent: role, ...(mode && { permissions: mode }), ...(wish.issue && { issue: wish.issue }), place, check: wish.check ?? this.#policy.ready[role]?.check ?? "", state: "next", position: last + 1 }
		const [given, duel, ...attempts] = [newId("task"), newId("duel"), ...models.map(() => newId("task"))] as [string, string, ...string[]]
		// The duel comes first, because without it these would be tasks like any other.
		await this.#do(duel, [
			{ save: { as: starter, id: duel, fields: { project: project.id, task: given, attempts, kind_of_work } } },
			{ save: { as: starter, id: given, fields: task } },
			...models.map((model, at) => ({ save: { as: starter, id: attempts[at]!, fields: { ...task, model } } })),
			event(starter, { project: project.id, task: given, who: starter, what: "asked", text: `Suggests a duel of ${models.length} models: ${line(goal)}`, why }, duel, "suggested"),
		])
		return duel
	}

	/** Checks everything that can be checked before anything is written down. */
	async #plans(wish: Wish): Promise<Plan[]> {
		const { home, starter, record } = wish
		const project = await this.tracker.project(home)
		if (starter && record) await this.mayGoOn(record.id)
		if (record && (wish.models?.length ?? 0) > 1) throw new Refused("A task that is in the tracker already can only be started with one model so far. Name one, or start a new task with these models.")
		const session = starter ? await this.harness.session(starter) : undefined
		if (starter && !session) throw new Refused("The session that starts the task isn't there.")
		const parent = session ?? (await this.harness.coordinator(home))
		const role = record?.fields.agent ?? wish.agent ?? "builder"
		const ready = this.#policy.ready[role]
		const projectID = await this.harness.project(home)
		await this.harness.agent(home, role)
		if (role === "coordinator") throw new Refused("A project has one Coordinator, and a task is for a Worker.")

		const asked = wish.permissions ?? record?.fields.permissions ?? ready?.permissions
		let mode: Mode | undefined
		// The user's word is what the task said when they made it. The tracker only names who changed a record last, so what it
		// says differently now may be by an agent, also when the user saved it since.
		const theirs = record !== undefined && (await this.#isTheirs(record))
		// What an agent may have written is held to what the Coordinator may give, which `task_start` asks for whoever calls it.
		if (record && !starter) {
			const pass = await this.#mayRun(record, home, "new")
			if (typeof pass === "string") throw new NotTheirs(pass)
		}
		if (theirs && (record.fields.permissions && !wish.permissions || !parent)) mode = asked
		else mode = await this.mode(parent?.id, asked, home, role)

		const inherited = parent?.model && { provider: parent.model.providerID, id: parent.model.id, ...(parent.model.variant && parent.model.variant !== DEFAULT && { effort: parent.model.variant }) }
		const chosen = record?.fields.model ? [record.fields.model] : wish.models?.length ? wish.models : [ready?.model ?? inherited]
		if (chosen.some(Boolean)) {
			const known = await this.harness.models(home)
			for (const model of chosen) if (model && model !== inherited) mustExist(model, known)
		}

		const place = await this.#place(wish, projectID, chosen.length)
		const duel = record && (await this.duels.open(record.id))
		if (duel && !duel.duel.models[record.id]) throw new Refused("An attempt in a duel names a model.")
		if (starter) await this.#countStarts(starter, chosen.length)
		const tasks = await this.#tasks()
		const last = Math.max(0, ...tasks.filter(({ fields }) => fields.project === project.id).map(({ fields }) => fields.position))
		return chosen.map((model, at): Plan => {
			const id = record?.id ?? newId("task")
			const worker = `${duel ? DUEL : "ses_"}${randomBytes(16).toString("hex")}`
			const { session: former, model: __, ...before } = record?.fields ?? {}
			return {
				task: id,
				revision: record?.revision ?? 0,
				fields: {
					position: last + 1 + at,
					goal: wish.goal,
					...(wish.issue && { issue: wish.issue }),
					...before,
					project: project.id,
					agent: role,
					...(model && !duel && { model }),
					...(mode && { permissions: mode }),
					place,
					check: record?.fields.check || wish.check || ready?.check || "",
					state: "working",
					session: worker,
				},
				home,
				as: starter ?? parent?.id ?? worker,
				...(parent && { parent: parent.id }),
				...(starter && { starter }),
				...(mode && { mode }),
				...(wish.why && { why: wish.why }),
				...(wish.undo && { undo: wish.undo }),
				...(theirs && !starter && { theirs }),
				...(duel && { attempt: { letter: duel.letter, model: duel.duel.models[record.id]!, ...(duel.duel.base && { base: duel.duel.base }) } }),
				// An attempt is the first that works on its task, whatever an agent wrote into it.
				...(former && !duel && { before: former }),
				...(starter && record && !record.fields.check && wish.check && { added: true }),
				at: Date.now(),
			}
		})
	}

	/** Whether what a task says is the user's word. It is when they made it, when they changed it on top of their own word, and
	 * when they started it after they were shown what it gives. A change that nobody saw in between
	 * may be an agent's. */
	async #isTheirs(record: Kept<Task>): Promise<boolean> {
		if (!isUser(record.changed.by)) return false
		if (unchanged(record)) return true
		const [known, shown] = (await Promise.all(["theirs", "shown"].map((key) => this.#storage.get(`${key}:${record.id}`)))) as unknown as (Seen | undefined)[]
		// Every step since then has to be known. That it says the same again isn't enough: an agent may have put back what the user
		// had just taken away.
		const now = (seen: Seen | undefined): seen is Seen => seen !== undefined && seen.history === this.#historyOf(record)
		const on = (seen: Seen | undefined) => now(seen) && record.changed_from !== undefined && record.changed_from === seen.revision
		// What they were shown is theirs only when they start it then. They may also move it or put it back, which says nothing about it.
		const word = await this.#word(record.id)
		const started = record.fields.state === "working" && shown !== undefined && word !== undefined && !word.stopped && word.revision > shown.revision && word.revision < record.revision
		return (now(known) && known.revision === record.revision) || on(known) || (started && on(shown) && shown.says === saying(record.fields))
	}

	/** Remembers what the user's word is, also while the task is stopped. An agent's change right on top of it leaves it as it is when
	 * the task still says the same, such as when it was only moved. Whether the task is the user's word now. */
	async #noteTheirs(record: Kept<Task>): Promise<boolean> {
		const key = `theirs:${record.id}`
		const now = this.#seenAs(record)
		const shown = (await this.#storage.get(`shown:${record.id}`)) as unknown as Seen | undefined
		const known = (await this.#storage.get(key)) as unknown as Seen | undefined
		if (known?.revision === now.revision && known.history === now.history) return known.says === now.says
		const kept = known !== undefined && known.history === now.history && known.revision === record.changed_from && known.says === now.says
		if (!kept && !(await this.#isTheirs(record))) {
			// It still says what they were shown, so starting it counts from here too.
			if (shown && shown.history === now.history && shown.revision === record.changed_from && shown.says === now.says) await this.#note("shown", record)
			return false
		}
		await this.#note("theirs", record)
		const gives = this.#given.get(record.id)
		if (gives) this.#give(record.id, agreed(gives, record))
		return true
	}

	/** What this plugin writes down itself leaves the user's word as it was, and what they were shown. */
	async #carries(before: number, saved: Kept<Task>) {
		for (const key of ["theirs", "shown"] as const) {
			const known = (await this.#storage.get(`${key}:${saved.id}`)) as unknown as Seen | undefined
			if (known?.revision === before && known.history === this.#historyOf(saved)) await this.#note(key, saved)
		}
	}

	/** Writes down what is the user's word, or what they were shown. Whoever still has an older task doesn't write over a newer one. */
	async #note(key: "theirs" | "shown", record: Kept<Task>) {
		const name = `${key}:${record.id}`
		await this.#one(name, async () => {
			const [now, known] = [this.#seenAs(record), (await this.#storage.get(name)) as unknown as Seen | undefined]
			if (known?.history === now.history && known.revision > now.revision) return
			await this.#storage.set(name, now as any)
		})
	}

	/** The row of changes that a record's number belongs to. A backup may have come back since it was read. */
	#historyOf({ history }: Kept<Task>): string {
		return history ?? this.tracker.history
	}

	#seenAs(record: Kept<Task>): Seen {
		return { revision: record.revision, says: saying(record.fields), history: this.#historyOf(record) }
	}

	/** Whether the settings let the Coordinator have a task done by `role`. */
	async #mayStart(home: string, parent: Session | undefined, role: string): Promise<boolean> {
		const { permissions } = await this.harness.agent(home, parent?.agent ?? "coordinator")
		return permissions.findLast((rule) => match("task_start", rule.action) && match(role, rule.resource))?.effect === "allow"
	}

	/** The mode that the agent of `session` can give a task of `role` when it wants `asked`. Nobody can give what an agent
	 * without a mode couldn't. */
	async mode(session: string | undefined, asked: Mode | undefined, home: string, role: string): Promise<Mode | undefined> {
		const own = session === undefined ? undefined : await this.harness.mode(session)
		const grant = granted(asked, own)
		const user = `The project's Coordinator may not give "${asked}".`
		if ("refused" in grant) throw new Refused(grant.refused, user)
		if (own === undefined && grant.mode && loosens((await this.harness.agent(home, role)).permissions))
			throw new Refused(`The user's settings ask about more than "${grant.mode}" does, such as about reading a file, and this conversation has no permission mode that says otherwise. Leave \`permissions\` out, and the settings hold for the Worker too.`, user)
		return grant.mode
	}

	async #place({ record, home, where, folder, branch, agent }: Wish, projectID: string, models: number): Promise<Task["place"]> {
		const kept = record?.fields.place
		const known = async (path: string) => {
			let real: string
			try {
				real = realpathSync(path)
			} catch {
				throw new Refused(`There is no folder ${path}.`)
			}
			// A Worker gets the variables and secrets of the project that its folder belongs to, so that has to be this one. That
			// holds for the user's own tasks too.
			const inside = (root: string) => !relative(root, real).startsWith("..") && !relative(root, real).startsWith("/")
			const foreign = new Refused(`${path} isn't in this project, so its tasks can't work there. A task for another project is asked of its Coordinator, with \`message_send\`.`, `${path} isn't in this project, so its tasks can't work there. Add the task to the project that the folder belongs to.`)
			const roots = [realpathSync(home), ...(await this.harness.trees(projectID))]
			if (!roots.some(inside)) throw foreign
			const others = (await this.tracker.all<Project>("project")).map(({ fields }) => fields.directory).filter((other) => other !== home && existsSync(other)).map((other) => realpathSync(other))
			if (others.some((other) => inside(other) && roots.every((root) => !inside(root) || other.startsWith(`${root}/`)))) throw foreign
			if ((await this.harness.home(real)) !== home) throw foreign
			return real
		}
		const role = this.#policy.ready[record?.fields.agent ?? agent ?? "builder"]
		if (kept && !where && !folder) {
			// `/task` in the text box names the project's folder, because the user didn't say anything about it.
			if ("folder" in kept && !(kept.folder === home && !record?.fields.agent && role?.where === "worktree")) return { folder: await known(kept.folder) }
			if ("new_worktree" in kept) return { new_worktree: { ...kept.new_worktree, of: await known(kept.new_worktree.of) } }
		}
		if (folder || (where ?? role?.where) === "folder") {
			if (models > 1) throw new Refused("Several models can't work in the same folder. Leave `folder` out, and each gets a worktree of its own.")
			if (branch) throw new Refused("A branch is for a new worktree. In a folder, the Worker works on what is checked out there.")
			return { folder: folder ? await known(folder) : home }
		}
		if (projectID === "global") throw new Refused(`${home} is no Git repository with a commit, so there can be no worktree of it. Start the task with \`where: "folder"\`.`, `${home} is no Git repository with a commit, so there can be no worktree of it.`)
		return { new_worktree: { of: home, ...(branch && { branch }) } }
	}

	/** Has a Worker begin or go on, as far as the limits allow it. */
	async #countStarts(starter: string, more: number, worker?: string) {
		// Delivery holds their messages back, so this would only go around it.
		const between = worker && ["between", ...[starter, worker].sort()].join(" ")
		if (Object.keys(this.#heldBack()).some((name) => name === between || name === `from ${starter}`)) throw new Refused("You started others again and again without anything from the user in between, so your messages are held back until the user decides. Don't try again: tell the user what goes on and what is left.")
		const key = `starts:${starter}`
		// One after the other: a model can call the tool many times in one turn, and each has to count those before it.
		await this.#one(key, async () => {
			const now = Date.now()
			const recent = (((await this.#storage.get(key)) as number[] | undefined) ?? []).filter((at) => now - at < HOUR && at <= now)
			const most = this.#policy.starts_an_hour
			if (recent.length + more > most) throw new Refused(`You had Workers begin or go on ${recent.length} times within an hour, and ${most} is the limit, so that nothing goes on by itself without end. Don't try again now: tell the user what goes on and what is left.`)
			await this.#storage.set(key, [...recent, ...Array.from({ length: more }, () => now)])
		})
	}

	/** Does what is left of a plan. The task is locked. */
	async #carryOut(plan: Plan): Promise<Started> {
		const key = `start:${plan.task}`
		const keep = () => this.#storage.set(key, plan as any)
		const { session, project } = plan.fields
		if (!plan.saved) {
			this.#begins.set(plan.task, beginningOf(plan))
			try {
				const saved = await this.tracker.save(plan.as, plan.task, plan.revision, plan.fields)
				await this.#sawOpen(saved)
				if (plan.theirs) await this.#note("theirs", saved)
			} catch (problem) {
				if (problem instanceof Unreachable) throw problem
				// It is ours when the answer of an earlier try got lost and somebody changed something else since.
				if (problem instanceof Conflict && (problem.now as Kept<Task> | undefined)?.fields.session === session) this.#follow(problem.now as Kept<Task>)
				else {
					this.#begins.delete(plan.task)
					await this.#storage.remove(key)
					throw problem instanceof Conflict ? new Changed(`The task ${plan.task} was changed or started meanwhile, so this didn't start it. Look at it again with \`task_list\`.`) : problem
				}
			}
			const made: Made = { task: plan.task, project, session }
			await this.#storage.set(`made:${plan.task}`, made as any)
			;(await this.#makes()).set(plan.task, made)
			await this.#heardStart(plan.task)
			// Its own save was read by now. Without that, nobody knows what came after it.
			const followed = this.#followed.get(plan.task)
			if (followed?.session !== session) this.#begin(beginningOf(plan), { revision: followed?.revision ?? plan.revision, history: followed?.history, fields: plan.fields }, true)
			await this.#writeFollowed()
			// Whatever ended or stopped it before is over.
			for (const [name, value] of [["state", "working"], ["stop", ""], ["question", ""], ["over", ""], ["nudged", "0"], ["revived", ""], ["held", ""], ["begun", beginning(plan.fields)]]) await this.#storage.set(`${name}:${plan.task}`, value!)
			this.#begins.delete(plan.task)
			plan.saved = true
			await keep()
		}
		// It may still wait for an approval. Two would work on the task when the user gives that.
		if (plan.before) await this.#stopWorker(plan.before)
		const still = async () => {
			const now = await this.#task(plan.task)
			if (now?.fields.state === "working" && now.fields.session === session && !(await this.#ended(now))) return now
			await this.#storage.remove(key)
			throw new NotStarted(`The task ${plan.task} was ended before its Worker began.`)
		}
		const record = await still()
		try {
			if (!plan.directory) await this.#prepare(plan, keep)
			// That can take minutes.
			await still()
			// The folder may be another one by now, such as behind a link.
			if ((await this.harness.home(plan.directory!)) !== plan.home) throw new Error(`${plan.directory} belongs to another project.`)
			const agent = await this.harness.agent(plan.directory!, plan.fields.agent!)
			await this.#passes(await still(), key)
			// Before the conversation is there: when the server ends in between, nothing would hold back whoever goes on in it.
			const worker: Worker = { task: plan.task, project, directory: plan.directory!, alone: "new_worktree" in plan.fields.place }
			await this.#storage.set(`worker:${session}`, worker as any)
			await this.harness.create({
				id: session,
				directory: plan.directory!,
				agent: agent.id,
				title: plan.attempt ? `Attempt ${plan.attempt.letter}: ${line(plan.fields.goal, 70)}` : line(plan.fields.goal, 80),
				...((plan.attempt?.model ?? plan.fields.model) && { model: plan.attempt?.model ?? plan.fields.model }),
				...(plan.mode && { mode: plan.mode, permissions: rules(plan.mode, agent.permissions) }),
				...(plan.parent && { parent: plan.parent }),
			})
		} catch (problem) {
			// When the server ends, everything fails, and the next one goes on with it.
			if (problem instanceof Unreachable || problem instanceof NotStarted || this.#contexts.size === 0) throw problem
			const why = forUser(problem)
			await this.#do(plan.task, [
				{ change: { as: plan.as, task: plan.task, session, set: { state: "failed" } } },
				event(plan.as, { project, task: plan.task, who: plan.as, what: "failed", text: `Couldn't start: ${line(plan.fields.goal)}`, why }, plan.task, session, "not started"),
				...(plan.parent && !plan.starter && !plan.attempt ? [{ tell: { session: plan.parent, id: message(plan.at, plan.task, session, "not started"), text: happened(record, "couldn't be started", why), label: inShort(record, "couldn't be started", why), wake: true, about: session } }] : []),
			])
			await this.#storage.remove(key)
			throw new NotStarted(`The task ${plan.task} couldn't be started, and counts as failed. ${why}`)
		}
		const text = plan.attempt ? briefForAttempt(plan.task, plan.fields, branchOf(session)) : brief({ id: plan.task, task: plan.fields, from: plan.starter, parent: plan.parent, prepared: plan.prepared, added: plan.added })
		await this.#do(plan.task, [
			...(plan.undo ? [{ keep: { key: `undoes:${plan.task}`, value: { of: plan.undo.of, commits: plan.undo.look.commits } } }] : []),
			event(plan.as, { project, task: plan.task, who: plan.starter ?? session, what: "started", text: `Started: ${line(plan.fields.goal)}`, why: plan.added ? `${plan.why ? `${plan.why} ` : ""}The Coordinator added when it is done: ${line(plan.fields.check, 500)}` : (plan.why ?? (plan.starter ? undefined : "The user started it")), leads_to: { session } }, plan.task, session, "started"),
		])
		await this.harness.begin(await this.#passes(await still(), key), session, message(plan.at, plan.task, session, "brief"), text)
		await this.#storage.remove(key)
		return { task: plan.task, session, directory: plan.directory! }
	}

	/** The pass for a Worker that is about to begin. Its rights may have been taken away while its folder was prepared. */
	async #passes(record: Kept<Task>, plan: string): Promise<Pass> {
		const pass = await this.#mayRun(record, undefined, "same")
		if (pass instanceof Pass) return pass
		await this.#storage.remove(plan)
		this.#asksInstead(record, pass)
		throw new NotStarted(`The task ${record.id} was changed before its Worker began, so the user is asked first. ${pass}`)
	}

	/** The one place that decides whether a Worker may run. Every way there needs its pass:
	 * - "new", for one that the user started: what the task gives is their word, or no more than the Coordinator may give.
	 * - "again", when the user has the same Worker go on: that, and what follows.
	 * - "same", for one that goes on by itself or because of an agent. It keeps what it began with, so nobody may have taken any of
	 *   that away since.
	 * Otherwise the answer is why not, for the user. */
	async #mayRun(record: Kept<Task>, home: string | undefined, way: "new" | "again" | "same"): Promise<Pass | string> {
		const theirs = await this.#noteTheirs(record)
		if (way !== "new") {
			const begun = await this.#storage.get(`begun:${record.id}`)
			const had = typeof begun === "string" ? begunWith(begun) : undefined
			if (!had) return "It isn't known what its Worker began with."
			// One that came just as its Worker began wasn't followed yet.
			this.#follow(record)
			if (theirs) await this.#followFrom(record, had, this.#followed.get(record.id)?.back)
			const followed = this.#followed.get(record.id)
			if (way === "same" && followed?.back) return BACK
			// Also when an agent put it back.
			if (followed && followed.session === record.fields.session && followed.taken.length > 0) return "Its permission mode, its role or its place was changed after its Worker began, and a Worker keeps those."
			if (!followed || followed.missed || followed.session !== record.fields.session) return MISSED
		}
		if (way !== "same" && !theirs) {
			const more = await this.#exceedsCoordinator(record, home!)
			if (more) return more
		}
		return new Pass("a Worker")
	}

	/** Every change names the one that it was made from, so a missing one shows. An agent may put back in a moment what the user took
	 * away, and the last change alone wouldn't tell. */
	#follow(record: Kept<Task>) {
		const { id, revision, changed_from, changed, fields } = record
		const known = this.#followed.get(id)
		const history = this.#historyOf(record)
		const begins = this.#begins.get(id)
		// The save that names a new Worker, whoever reads it first. Whatever comes after it is measured by what that one begins with.
		if (begins && begins.session === fields.session && known?.session !== begins.session) return this.#begin(begins, { revision, history, fields }, changed_from !== begins.from)
		if (!known || (known.history === history && known.revision >= revision)) return
		const last = rightsOf(fields)
		const taken = new Set(known.taken)
		for (const what of RIGHTS) {
			// Only what was changed right here: the rest of what the user saved may be an agent's.
			if (same(last[what], known.last[what])) continue
			if (isUser(changed.by)) taken.delete(what)
			if (takesAway(what, known.had, last)) taken.add(what)
		}
		const missed = known.history !== history || known.revision !== changed_from
		const phase = phaseOf(fields)
		const turned = missed || phase !== known.phase || RIGHTS.some((what) => !same(last[what], known.last[what])) ? revision : known.turned
		const mode = fields.permissions
		const chosen = isUser(changed.by) && !same(last.permissions, known.last.permissions)
		// An agent may lower it, and what it puts back afterwards doesn't count.
		const least = chosen || !mode ? mode : known.least && MODES[Math.min(MODES.indexOf(known.least), MODES.indexOf(mode))]
		this.#followed.set(id, { ...known, phase, turned, revision, history, last, least, taken: [...taken], back: known.back || fields.state === "next", missed: known.missed || missed })
		this.#unwritten.add(id)
	}

	/** A new Worker's changes count from the save that names it. When only a later one was seen, some may have gone by. */
	#begin({ task, session, had }: Beginning, { revision, history = this.tracker.history, fields }: Pick<Kept<Task>, "revision" | "history" | "fields">, missed: boolean) {
		this.#followed.set(task, { session, revision, history, last: rightsOf(fields), had, least: fields.permissions, taken: RIGHTS.filter((what) => takesAway(what, had, fields)), back: fields.state === "next", phase: phaseOf(fields), turned: revision, missed })
		this.#unwritten.add(task)
	}

	/** From here on nothing was missed: what the task says is the user's word. */
	async #followFrom(record: Kept<Task>, had: Rights, back = false) {
		const { id, revision, fields } = record
		const history = this.#historyOf(record)
		const known = this.#followed.get(id)
		// Something newer came meanwhile, and that counts.
		if (known?.history === history && known.revision > revision) return
		const now: Followed = { session: fields.session!, revision, history, last: rightsOf(fields), had: rightsOf(had), least: fields.permissions, taken: RIGHTS.filter((what) => takesAway(what, had, fields)), back, phase: phaseOf(fields), turned: known?.turned ?? revision, missed: false }
		if (known && same(known, now)) return
		this.#followed.set(id, now)
		this.#unwritten.add(id)
		await this.#writeFollowed()
	}

	#give(id: string, now: Given) {
		if (this.#given.get(id) === now) return
		this.#given.set(id, now)
		this.#ungiven.add(id)
	}

	/** Puts into the timeline who gave a task more than the user had said. */
	async #tellRaises(tasks: Kept<Task>[]) {
		for (const { id, fields } of tasks) {
			const { raises = [] } = this.#given.get(id) ?? {}
			if (raises.length === 0) continue
			const home = (await this.tracker.all<Project>("project")).find((one) => one.id === fields.project)?.fields.directory
			// Never in the name of what the record says, because an agent can write anything there.
			const as = (await this.#makes()).get(id)?.session ?? (home && (await this.harness.coordinator(home))?.id) ?? "tasks"
			await this.#do(id, raises.map((raise) => {
				const { by, missed, revision } = raise
				const text = `${missed ? "Gives something else, and it isn't known who changed it" : "Gives more than you said"}: ${line(fields.goal)}`
				return event(as, { project: fields.project, task: id, who: !missed && typeof by === "object" && "agent" in by ? by.agent : as, what: "decided", text, why: raised(raise, who(by)) }, id, revision, "raised")
			}))
			// Others may have come meanwhile.
			const now = this.#given.get(id)
			if (now) this.#give(id, { ...now, raises: now.raises.filter((raise) => !raises.includes(raise)) })
		}
		const there = new Set(tasks.map(({ id }) => id))
		for (const id of [...this.#given.keys()].filter((id) => !there.has(id))) {
			// Added after these were read.
			if (await this.#task(id)) continue
			this.#given.delete(id)
			this.#ungiven.delete(id)
			await this.#storage.remove(`given:${id}`)
		}
		await this.#writeFollowed()
	}

	async #writeFollowed() {
		for (const id of [...this.#ungiven]) {
			this.#ungiven.delete(id)
			await this.#storage.set(`given:${id}`, this.#given.get(id) as any)
		}
		for (const id of [...this.#unwritten]) {
			this.#unwritten.delete(id)
			await this.#storage.set(`followed:${id}`, this.#followed.get(id) as any)
		}
	}

	/** What holds a session back that works on a task, asked at every tool call: whoever woke a Worker, such as the window after a
	 * restart, a post or the user, it does nothing with what was taken away, and nothing by itself for a task that was ended.
	 * The user can still allow each thing. Subagents of a Worker count as the Worker. */
	async holds(session: string): Promise<{ effect: "ask" | "deny"; why: string; mode?: Mode; reads?: true } | undefined> {
		// Its model answered.
		this.#limited.delete(session)
		for (const end = Date.now() + TRACKER_MS; ; await Bun.sleep(200)) {
			try {
				// An attempt at a duel gets nothing from its own task once the user has ended or taken back the whole.
				const over = await this.duels.isOver(session)
				if (over) return { effect: this.#spoken.has(session) ? "ask" : "deny", why: `${over} It does nothing more by itself. End your turn.` }
			} catch (problem) {
				if (!(problem instanceof Unreachable)) throw problem
				// Below it is waited for, and then the user is asked.
			}
			const found = await this.standing(session)
			// Also when something was taken away from it: here nobody is asked. One that somebody opened again in the tracker is on Home
			// with its "Stop", so nothing is hidden there.
			if (found && found.now !== "ended" && found.state !== "working" && (await this.#storage.get(`over:${found.task}`)) === found.session && !(await this.#wrote(found.task, found.session))) {
				await this.#endLate(found.session)
				return { effect: "deny", reads: true, why: "You ended your task with `task_end`, so you change and run nothing more. End your turn now, with one short sentence. The user can have you go on, and the Coordinator with `task_go_on`. If another agent asked you for more, tell it that with `message_send`." }
			}
			if (!found || found.now === "runs") return undefined
			const { now, why } = found
			// Whoever wrote last is only a claim, which any agent with a shell can make. It gets no more than a question.
			if (now === "ended") return { effect: this.#spoken.has(session) || this.#spoken.has(found.session) ? "ask" : "deny", why: `${why} Its Worker does nothing more by itself. End your turn.` }
			// Its session keeps the rules that it began with, so the lower mode is only looked at here.
			if (now === "less" && found.mode) return { effect: "ask", mode: found.mode, why: `${why} The mode “${found.mode}” holds now, and doesn't allow this step by itself. To end that, stop the task and start it again.` }
			if (now === "less") return { effect: "ask", why: `${why} So you are asked before each step. To end that, ${why === MISSED ? "use “Continue” where it is offered, or " : ""}stop the task and start it again.` }
			if (Date.now() > end) return { effect: "ask", why: `So you are asked before each step, until it is known whether you took something away from this task: ${why}` }
		}
	}

	/** Whether a Worker has read something of the user since it ended its task, which was on its way to it at that moment. Their word
	 * counts more than "done", whenever it arrives. What comes later lifts the hold at once (`spoke`). */
	async #wrote(task: string, session: string): Promise<boolean> {
		const late = String((await this.#storage.get(`unread:${task}`)) ?? "").split(" ").filter(Boolean)
		if (late.length === 0) return false
		// OpenCode says a moment later that it handed them over.
		for (const end = Date.now() + HANDED_MS; late.every((id) => this.#unread.get(session)?.has(id)); await Bun.sleep(20)) if (Date.now() > end) return false
		await this.#storage.set(`unread:${task}`, "")
		await this.#storage.set(`over:${task}`, LIFTED)
		await this.#storage.set(`halted:${task}`, "")
		this.#ending.delete(session)
		return true
	}

	/** Ends the run of a Worker that goes on although it has ended its task, once it had the time for a last sentence. Otherwise it
	 * would work where nobody looks any more. Returns whether it still runs. */
	async #endLate(session: string): Promise<boolean> {
		const worker = await this.harness.session(session)
		if (!worker || !works(worker)) return false
		const task = (await this.#workerOf(session))?.task
		// The Coordinator, or the user, has it go on since.
		if (task && ((await this.#storage.get(`over:${task}`)) !== session || (await this.#task(task))?.fields.state === "working")) return false
		const since = Math.max(this.#ending.get(session) ?? 0, worker.time.busy!)
		// The clock may have been set back.
		if (Math.abs(Date.now() - since) < this.#policy.last_words_seconds * SECOND) return true
		// The user may have written to it just now.
		if ((this.#spoken.get(session) ?? 0) <= since && !(task && (await this.#wrote(task, session)))) {
			this.#cutShort.add(session)
			await this.harness.stop(session)
		}
		return true
	}

	/** How the task of a session stands right now. Nothing when it is no Worker and no subagent of one. */
	async standing(session: string): Promise<Standing | undefined> {
		const worker = await this.#workerOf(session)
		if (!worker) return undefined
		try {
			// Both are asked about the same reading. Otherwise another Worker may get the task in between, and this one would be measured
			// by what that one may do.
			const record = await this.#task(worker.task)
			const over = await this.#isOver(worker.session, record)
			if (!record) return { ...worker, now: "ended", why: REMOVED }
			const followed = this.#followed.get(worker.task)
			const mark = followed?.turned !== undefined && `${followed.history} ${followed.turned} ${(await this.#word(worker.task))?.revision ?? 0}`
			const about = { ...worker, goal: record.fields.goal, state: record.fields.state, ...(mark && { mark }) }
			if (over) return { ...about, now: "ended", why: over }
			const pass = await this.#mayRun(record, undefined, "same")
			if (pass instanceof Pass) return { ...about, now: "runs", why: "" }
			// The user may have stopped it since the first look, and an agent's change on top of that looks like a missed one.
			const since = await this.#isOver(worker.session, await this.#task(worker.task))
			return since ? { ...about, now: "ended", why: since } : { ...about, now: "less", why: pass, ...this.#lowered(worker) }
		} catch (problem) {
			if (!(problem instanceof Unreachable)) throw problem
			return { ...worker, now: "unknown", why: problem.message }
		}
	}

	/** The mode that holds for a Worker when nothing but its mode was taken away, and every change since is known. */
	#lowered({ session, task }: { session: string; task: string }): { mode?: Mode } {
		const { taken, missed, back, least, session: of } = this.#followed.get(task) ?? {}
		return of === session && !missed && !back && least && taken?.length === 1 && taken[0] === "permissions" ? { mode: least } : {}
	}

	/** Why the Worker `session` has nothing to do for a task any more, by what that says in `record`. */
	async #isOver(session: string, record: Kept<Task> | undefined): Promise<string | undefined> {
		if (!record) return REMOVED
		if (record.fields.session !== session) return "Another Worker has its task now."
		if (await this.#ended(record)) return "Its task was ended, and only the user starts it again."
		return record.fields.state === "next" || this.#followed.get(record.id)?.back ? BACK : undefined
	}

	/** The Worker that a session is, or that it works for as a subagent. */
	async #workerOf(session: string): Promise<{ session: string; task: string } | undefined> {
		const known = this.#workers.get(session)
		if (known) return known
		for (let id: string | undefined = session; id !== undefined; id = (await this.harness.session(id))?.parentID) {
			const worker = (await this.#storage.get(`worker:${id}`)) as unknown as Worker | undefined
			if (!worker) continue
			const found = { session: id, task: worker.task }
			this.#workers.set(session, found)
			return found
		}
		return undefined
	}

	/** Who wrote to a session last, as far as the message says. */
	heardFrom(session: string, user: boolean, id: string) {
		if (user) {
			this.lapses.back()
			this.#spoken.set(session, Date.now())
			this.#unread.set(session, (this.#unread.get(session) ?? new Set()).add(id))
		} else this.#spoken.delete(session)
	}

	/** Starts a session with something that this program says, when it may run. Otherwise the user is asked. */
	async #wake(session: string, id: string, text: string, label: string, about?: string): Promise<boolean> {
		const record = await this.taskOf(session)
		// The user has just stopped it, and an agent may have changed it since. There is nothing to ask them either.
		if (record && (await this.#ended(record))) return false
		const pass = record ? await this.#mayRun(record, undefined, "same") : new Pass("a Coordinator")
		if (typeof pass === "string") {
			this.#asksInstead(record!, pass)
			return false
		}
		// The regular check looks after a Worker, and knows whether it may still work.
		await this.harness.tell(session, id, text, label, pass, !record, about)
		return true
	}

	/** Not waited for, because the task may be locked by whoever wanted it to run. */
	#asksInstead(record: Kept<Task>, why: string) {
		// Nothing to ask: the next look sets the record right, and says so.
		if (why === BACK) return
		void (async () => {
			const home = (await this.tracker.all<Project>("project")).find(({ id }) => id === record.fields.project)?.fields.directory
			if (home) await this.#shows(record, home, await this.#differs(record, why))
		})().catch((problem) => this.#say(problem))
	}

	/** Makes the folder that the Worker works in. */
	async #prepare(plan: Plan, keep: () => Promise<void>) {
		const { place, session } = plan.fields
		if ("folder" in place) {
			if (!existsSync(place.folder)) throw new Error(`There is no folder ${place.folder}.`)
			plan.directory = place.folder
			return keep()
		}
		const { of, branch } = place.new_worktree
		const project = await this.harness.project(of)
		const name = `task-${session.replace(/^ses_/, "").slice(0, 16)}`
		if (plan.making) {
			// A kill left it somewhere in the middle, and nobody has worked in it.
			await this.harness.lookForTrees(project)
			for (const tree of await this.harness.trees(project)) if (basename(tree) === name) await this.harness.removeTree(project, tree)
		}
		plan.making = true
		await keep()
		const directory = await this.harness.tree(project, of, name, plan.attempt?.base ?? branch)
		if (plan.attempt) await ownBranch(directory, branchOf(session!))
		if (plan.undo) {
			const own = `undo-${name.slice("task-".length)}`
			const made = await undo(directory, plan.undo.look, own, line(plan.fields.goal, 60).split(":")[0]!, `Role: ${plan.fields.agent}\nSession: ${session}`)
			plan.prepared = prepared(own, made.done, made.left)
		}
		plan.directory = directory
		await keep()
	}

	/** Prepares a task that takes back all commits of another one. */
	async undo(home: string, starter: string, id: string, why: string) {
		// One after the other, so that two calls at once don't take it back twice.
		return this.#one(`undo:${id}`, () => this.#undo(home, starter, id, why))
	}

	/** The commits of a task that were merged here. The record can be changed by any agent. */
	async #commitsOf(id: string): Promise<string[]> {
		return ((await this.#storage.get(`merged:${id}`)) as string[] | undefined) ?? []
	}

	/** The commits of a task that hold: not taken back, or taken back by a task that was taken back itself. `by` are the merged
	 * tasks that took back the others. */
	async #holding(id: string): Promise<{ commits: string[]; by: string[] }> {
		const gone = new Set<string>()
		const by: string[] = []
		for (const { key, value } of await this.#entries("undoes:")) {
			const { of, commits } = value as Undoes
			const task = key.slice("undoes:".length)
			if (of !== id || (await this.#holding(task)).commits.length === 0) continue
			by.push(task)
			for (const commit of commits) gone.add(commit)
		}
		return { commits: (await this.#commitsOf(id)).filter((commit) => !gone.has(commit)), by }
	}

	/** A task that is on its way to take back one of these commits. */
	async #takesBack(id: string, commits: string[]): Promise<string | undefined> {
		// One that is still prepared is only in its plan, also when a kill came in between.
		const plans = (await this.#stored<Plan>("start:")).flatMap(({ task, undo }) => (undo ? [{ task, of: undo.of, commits: undo.look.commits }] : []))
		const planned = plans.find((plan) => plan.of === id && plan.commits.some((commit) => commits.includes(commit)))
		if (planned) return planned.task
		for (const { key, value } of await this.#entries("undoes:")) {
			const undoes = value as Undoes
			const task = key.slice("undoes:".length)
			if (undoes.of !== id || !undoes.commits.some((commit) => commits.includes(commit)) || (await this.#commitsOf(task)).length > 0) continue
			if (["working", "needs_user", "done"].includes((await this.#task(task))?.fields.state ?? "")) return task
		}
		return undefined
	}

	async #undo(home: string, starter: string, id: string, why: string) {
		const record = await this.#task(id)
		const project = await this.tracker.project(home)
		if (!record || record.fields.project !== project.id) throw new Refused(`This project has no task ${id}.`)
		if ((await this.#commitsOf(id)).length === 0) throw new Refused(`No commit of the task ${id} was merged here, so there is nothing to take back${record.fields.pull_requests?.length ? `. Its pull requests are ${record.fields.pull_requests.join(", ")}` : ""}.`)
		const { commits, by } = await this.#holding(id)
		if (commits.length === 0) throw new Refused(`The task ${id} was taken back already, by ${by.join(" and ")}. To have it again, take that back.`)
		const other = await this.#takesBack(id, commits)
		if (other) throw new Refused(`The task ${other} takes back ${id} already, and isn't merged yet. Have its Worker go on with \`task_go_on\` if something is missing.`)
		const look = await lookAtUndo(home, this.#policy.base, commits)
		const [started] = await this.start({ home, starter, goal: undoing(record, look.commits), agent: "builder", check: `The pull request takes back exactly ${look.commits.join(", ")}, and the project's checks pass.`, why, undo: { of: id, look } })
		if (started?.status === "rejected") throw started.reason
		return { ...started!.value, later: look.later, commits: look.commits }
	}

	// What takes several steps

	/** Writes the steps down, then does them. False: the user has ended the task meanwhile, so nothing was done. */
	async #do(about: string, steps: Step[]): Promise<boolean> {
		const job: Job = { id: newId("job"), at: Date.now(), about, steps, next: 0 }
		await this.#storage.set(`job:${job.id}`, job as any)
		try {
			return await this.#goOn(job)
		} catch (problem) {
			throw problem instanceof Unreachable ? new Later(problem.message) : problem
		}
	}

	async #goOn(job: Job): Promise<boolean> {
		const key = `job:${job.id}`
		while (job.next < job.steps.length) {
			const step = job.steps[job.next]!
			let still = true
			try {
				still = await this.#step(step)
			} catch (problem) {
				if (problem instanceof Unreachable || this.#contexts.size === 0) throw problem
				// It would be refused again. What comes after it still counts.
				console.error(`tasks: a step for ${job.about} was refused (${JSON.stringify(step).slice(0, 500)}):`, words(problem))
			}
			if (!still) {
				await this.#storage.remove(key)
				return false
			}
			job.next++
			await this.#storage.set(key, job as any)
		}
		await this.#storage.remove(key)
		return true
	}

	async #step(step: Step): Promise<boolean> {
		if ("keep" in step) {
			const { key, value } = step.keep
			// Not between the reading and the writing of `#note`.
			await this.#one(key, () => this.#storage.set(key, value as any))
		} else if ("tell" in step) {
			const { session, id, text, label, wake, about } = step.tell
			if (!(await this.harness.session(session))) return true
			if (wake) await this.#wake(session, id, text, label, about)
			else await this.harness.tell(session, id, text, label, undefined, false, about)
		} else if ("save" in step) {
			const { as, id, fields } = step.save
			if (await this.duels.takes(id, fields)) return true
			try {
				await this.tracker.save(as, id, 0, fields)
			} catch (problem) {
				// It is there, or somebody removed it since.
				if (!(problem instanceof Conflict)) throw problem
			}
		} else {
			const { as, task, session, yields, set, add } = step.change
			for (;;) {
				const now = await this.#task(task)
				if (!now) return false
				const ended = yields ? await this.#endedByUser(now) : await this.#ended(now)
				await this.#sawOpen(now)
				if (session && now.fields.session !== session) return false
				const fields: Task = { ...now.fields, ...set }
				if (add) for (const list of ["commits", "pull_requests"] as const) fields[list] = [...new Set([...(now.fields[list] ?? []), ...add[list]])]
				if (JSON.stringify(sorted(fields)) === JSON.stringify(sorted(now.fields))) {
					if (set?.state && !ended) await this.#storage.set(`state:${task}`, set.state)
					// Also when an earlier try saved it and something else was changed since. What belongs to it is still to be told.
					return true
				}
				// The user's word is newer.
				if (set?.state && ended) return false
				// Otherwise the change before this one would count as missed, when the server ends just after this save.
				this.#follow(now)
				await this.#writeFollowed()
				if (set?.state) await this.#storage.set(`saving:${task}`, { as, from: now.revision, state: set.state, history: this.#historyOf(now) } satisfies Saving as any)
				try {
					const saved = await this.tracker.save(as, task, now.revision, fields)
					await this.#sawOpen(saved)
					if (set?.state) await this.#storage.set(`state:${task}`, set.state)
					await this.#carries(now.revision, saved)
					return true
				} catch (problem) {
					if (!(problem instanceof Conflict)) throw problem
				}
			}
		}
		return true
	}

	/** Changes a task by what it is now. Jobs about it from before are done first. */
	async #change<T>(id: string, decide: (record: Kept<Task>) => { steps: Step[]; answer: T } | Promise<{ steps: Step[]; answer: T }>): Promise<T | undefined> {
		return this.#one(`task:${id}`, async () => {
			for (const job of await this.#jobs()) if (job.about === id) await this.#goOn(job)
			const record = await this.#task(id)
			if (!record) throw new Refused(`There is no task ${id}.`)
			const { steps, answer } = await decide(record)
			if (steps.length > 0 && !(await this.#do(id, steps))) return undefined
			return answer
		})
	}

	/** Whether somebody ended it in the tracker, and not through here. That holds until the user starts it again, whatever is
	 * changed in it meanwhile. */
	async #ended(record: Kept<Task>): Promise<boolean> {
		const { id, fields, changed } = record
		if (await this.#storage.get(`stop:${id}`)) return true
		const word = await this.#word(id)
		if (word?.stopped) {
			// It holds as long as the event is there. The window takes it back when it hears that there was nothing to stop.
			// The task may have ended between the reading of the record and that of the user's word, so it is read once more.
			if (await this.#cameLate((await this.#task(id)) ?? record, word)) return true
			await this.#stopped(id, "user")
			return true
		}
		const [ours, saving] = [await this.#storage.get(`state:${id}`), (await this.#storage.get(`saving:${id}`)) as unknown as Saving | undefined]
		// Whoever read the task before the last change from here compares an old state with a new one. That change was made on top of
		// this one, or of a later one, and only after this was asked for that.
		if (saving && saving.history === this.#historyOf(record) && saving.from >= record.revision && (await this.#task(id))?.revision !== record.revision) return false
		if (fields.state === "next") {
			// An agent that takes back an open task may hide with it that the user has just stopped it.
			if (isUser(changed.by) || (ours !== "working" && ours !== "needs_user")) return false
		} else {
			if (fields.state !== "done" && fields.state !== "failed") return false
			if (ours === undefined ? !isUser(changed.by) : ours === fields.state) return false
			if (saving && saving.history === this.#historyOf(record) && saving.from === record.changed_from && saving.state === fields.state && !isUser(changed.by) && "agent" in changed.by && changed.by.agent === saving.as) {
				await this.#storage.set(`state:${id}`, fields.state)
				return false
			}
		}
		await this.#stopped(id, (await this.#endedRightHere(record)) ? changed.by : undefined)
		return true
	}

	/** Whether the user ended the task or put it back, whatever an agent wrote into it since. */
	async #endedByUser({ id, fields, changed }: Kept<Task>): Promise<boolean> {
		return (isUser(changed.by) && ["next", "done", "failed"].includes(fields.state)) || (await this.#word(id))?.stopped !== undefined
	}

	/** Remembers a stop that nobody carried out yet, and by whom it was, when that is known. Later the record may say something else. */
	async #stopped(id: string, by: Author | undefined) {
		await this.#storage.set(`stopper:${id}`, by ?? "")
		await this.#storage.set(`stop:${id}`, "new")
	}

	/** Whether the last change of a task is the one that ended it. When more was changed between two looks, that isn't known, and only
	 * the last change says who made it. */
	async #endedRightHere(record: Kept<Task>): Promise<boolean> {
		const open = (await this.#storage.get(`open:${record.id}`)) as unknown as { revision: number; history: string } | undefined
		return open !== undefined && open.history === this.#historyOf(record) && open.revision === record.changed_from
	}

	async #word(task: string): Promise<Word | undefined> {
		return (await this.#words()).get(task)
	}

	/** The user's newest word on each task. It is worked out only when there are other events than the last time. */
	async #words(): Promise<Map<string, Word>> {
		const events = await this.tracker.all<{ task?: string; what: What }>("event")
		if (this.#said.of === events) return this.#said.words
		const words = new Map<string, Word>()
		for (const { fields: { task, what }, made, changed, revision } of events) {
			if (!task || !isUser(made.by) || !isUser(changed.by) || !["started", "finished", "failed"].includes(what) || (words.get(task)?.revision ?? 0) > revision) continue
			words.set(task, { revision, at: made.at, ...(what !== "started" && { stopped: what === "finished" ? ("done" as const) : ("failed" as const) }) })
		}
		this.#said = { of: events, words }
		return words
	}

	/** Remembers the last revision at which a task was still open. Only a change made right on top of it is known to be the one
	 * that ended the task. */
	async #sawOpen(record: Kept<Task>) {
		const { id, revision, fields } = record
		if (fields.state !== "working" && fields.state !== "needs_user") return
		const history = this.#historyOf(record)
		const known = this.#open.get(id)
		if (known?.history === history && known.revision >= revision) return
		this.#open.set(id, { revision, history })
		await this.#storage.set(`open:${id}`, { revision, history })
	}

	async #jobs() {
		return (await this.#stored<Job>("job:")).sort((a, b) => a.at - b.at)
	}

	/** The task that a session was made for. */
	async taskOf(session: string): Promise<Kept<Task> | undefined> {
		const made = [...(await this.#makes()).values()].find((one) => one.session === session)
		return made && this.#task(made.task)
	}

	/** The Workers that this plugin made, by their tasks. */
	async #makes(): Promise<Map<string, Made>> {
		if (!this.#made) {
			const all = await this.#stored<Made>("made:")
			const followed = await this.#entries("followed:")
			const gave = await this.#entries("given:")
			const plans = await this.#stored<Plan>("start:")
			// Before anything is read: its save may have arrived without an answer.
			if (!this.#made) for (const plan of plans) if (!plan.saved) this.#begins.set(plan.task, beginningOf(plan))
			if (!this.#made) for (const { key, value } of followed) this.#followed.set(key.slice("followed:".length), value as Followed)
			if (!this.#made) for (const { key, value } of gave) this.#given.set(key.slice("given:".length), value as Given)
			this.#made ??= new Map(all.map((made) => [made.task, made]))
		}
		return this.#made
	}

	/** The tasks, each with the Worker that this plugin made for it, whatever the record says. */
	async #tasks(): Promise<Kept<Task>[]> {
		// First what is known of them, so that nothing is missed in what comes.
		const made = await this.#makes()
		const tasks = await this.tracker.tasks()
		return tasks.map((task) => withWorker(task, made.get(task.id)))
	}

	async #task(id: string) {
		return (await this.#tasks()).find((task) => task.id === id)
	}

	async #parentOf(record: Kept<Task>): Promise<string | undefined> {
		if (await this.duels.isSilent(record.id)) return undefined
		const parent = (await this.harness.session(record.fields.session!))?.metadata?.["projectile-committing-parent"]
		return typeof parent === "string" ? parent : undefined
	}

	// Ending

	/** A Worker says how its task ended. */
	async end(session: string, says: "done" | "failed" | "needs_user", summary: string, check: string | undefined, pulls: string[]): Promise<string> {
		// It didn't fail at what the user can still allow.
		const denied = says === "failed" ? await this.lapses.open(session) : []
		const state = denied.length > 0 ? "needs_user" : says
		const record = await this.taskOf(session)
		if (!record) throw new Refused("This conversation has no task, so there is none to end.")
		if (question(summary) === "") throw new Refused(state === "needs_user" ? "The question is empty, so the user couldn't answer it. Say in `summary` what you want to know, with everything that is needed to answer it." : "Nothing was written down, because `summary` is empty. Say what came out.")
		const parent = await this.#parentOf(record)
		for (const pull of pulls) await this.#storage.set(`opened:${session}:${pull}`, true)
		const ended = "This task was ended in the tracker already, and that stays. Stop working on it."
		const answer = await this.#change(record.id, async (now) => {
			if (await this.#ended(now)) return { steps: [], answer: ended }
			const closes: Step[] = [
				{ keep: { key: `over:${now.id}`, value: session } },
				{ keep: { key: `halted:${now.id}`, value: "" } },
				{ keep: { key: `unread:${now.id}`, value: [...(this.#unread.get(session) ?? [])].join(" ") } },
			]
			// The user may have had it do something more.
			if (now.fields.state === "done") return { steps: closes, answer: "Your task is done already, and nothing was changed. The Coordinator can have you go on with it. End your turn now, with one short sentence." }
			const set = { state: state as State, ...(pulls.length > 0 && { pull_requests: [...new Set([...(now.fields.pull_requests ?? []), ...pulls])] }) }
			const goal = line(now.fields.goal)
			const what = { done: "finished", failed: "failed", needs_user: "asked" }[state] as What
			const id = newId("post")
			return {
				steps: [
					...(await this.#waitsNoMore(session)),
					// The whole of it, for the comparison.
					...((await this.duels.isSilent(now.id)) ? [{ keep: { key: `words:${now.id}`, value: { summary: summary.trim(), ...(check && { check: check.trim() }), at: Date.now() } } }] : []),
					{ change: { as: session, task: now.id, session, set } },
					{ keep: { key: `question:${now.id}`, value: state === "needs_user" ? "open" : "" } },
					// Then a "No" has it go on too, to end its task. A question of its own waits for more than that.
					{ keep: { key: `stays:${now.id}`, value: idsOf(denied) } },
					...closes,
					event(session, { project: now.fields.project, task: now.id, who: session, what, text: `${goal}: ${state === "needs_user" ? question(summary) : line(summary, 300)}`, why: state === "needs_user" ? undefined : check && line(check, 500), ...(state === "needs_user" && { asks: "answer" as const }), leads_to: pulls[0] ? { pull_request: pulls[0] } : { session } }, id),
					...(parent ? [{ save: { as: session, id, fields: { to: { session: parent }, text: result({ ...now, fields: { ...now.fields, ...set } }, state, summary, check) } } }] : []),
				],
				said: true,
				answer: `Written down: ${state}.${parent ? " The Coordinator gets what you said." : ""} End your turn now, with one short sentence.`,
			}
		})
		if ((await this.#storage.get(`over:${record.id}`)) === session) this.#ending.set(session, Date.now())
		return answer ?? ended
	}

	/** Refuses when a Worker may not go on with this task. */
	async mayGoOn(id: string) {
		if (await this.duels.holds(id)) throw new Refused("This task belongs to a duel: several models do the same one, and the user compares them. Only the user starts it, and nobody else has an attempt go on. You are told when they have chosen.")
		const record = await this.#task(id)
		if (record && (await this.#ended(record))) throw new Refused("This task was ended in the tracker, so it doesn't go on. Only the user can take it up again.")
		if (record && record.fields.state !== "working" && (await this.#storage.get(`halted:${id}`))) throw new Refused(HALTED)
	}

	/** The Coordinator has a Worker go on with its task. */
	async goOn(home: string, session: string, id: string, text: string, allowed?: string): Promise<string> {
		const project = await this.tracker.project(home)
		await this.mayGoOn(id)
		const known = await this.#task(id)
		if (!known || known.fields.project !== project.id) throw new Refused(`This project has no task ${id}.`)
		const worker = known.fields.session
		if (!worker || !(await this.harness.session(worker))) throw new Refused(`The task ${id} has no Worker that could go on. Start it with \`task_start\`.`)
		if ((await this.outranks(session, worker)) && allowed !== worker) throw new Refused("That Worker may do more than you, and the user hasn't approved this message.")
		await this.mayGoOn(id)
		const pass = await this.#mayRun(known, home, "same")
		if (pass === BACK) throw new Refused(`${BACK} Start it with \`task_start\`, and another Worker begins.`)
		if (typeof pass === "string") {
			this.#asksInstead(known, pass)
			throw new Refused(`That Worker can't go on. ${pass} The user is asked now whether another one should begin. Don't try again.`)
		}
		await this.#countStarts(session, 1, worker)
		const answer = await this.#change(id, async (now) => {
			if (await this.#ended(now)) return { steps: [], answer: "This task was ended in the tracker, so it doesn't go on. Only the user can take it up again." }
			if (now.fields.state !== "working" && (await this.#storage.get(`halted:${id}`))) return { steps: [], answer: HALTED }
			const post = newId("post")
			return {
				steps: [
					{ keep: { key: `sent:${id}`, value: String(Date.now()) } },
					{ keep: { key: `nudged:${id}`, value: "0" } },
					{ keep: { key: `question:${id}`, value: "" } },
					{ keep: { key: `over:${id}`, value: "" } },
					...(await this.#waitsNoMore(worker)),
					// As long as it waits for an approval, the task waits for the user. Their answer has it go on.
					...(this.#waits.get(worker)?.size ? [] : [{ change: { as: session, task: id, session: worker, set: { state: "working" as State } } }]),
					event(session, { project: project.id, task: id, who: session, what: "wrote", text: `${(await this.#storage.get(`question:${id}`)) ? "Answered in the user's place" : `To the Worker of “${line(now.fields.goal, 60)}”, to go on`}: ${line(text, 300)}`, leads_to: { session: worker } }, post),
					letter(pass, session, post, { session: worker }, text),
				],
				answer: this.#waits.get(worker)?.size
					? `The Worker ${worker} gets it, but it goes on only when the user has answered what it asks them: ${[...this.#waits.get(worker)!.values()].join("; ")}. End your turn: you are woken when it is through.`
					: `The Worker ${worker} goes on with the task ${id}. End your turn: you are woken when it is through.`,
			}
		})
		return answer ?? "This task was ended in the tracker meanwhile, so it doesn't go on."
	}

	/** The run is over in which a Worker did what the user wrote to it after the end of its task. From now on it does nothing more
	 * again, or the next message of another agent would have it work where nobody looks. One that failed isn't over
	 * in that sense: the window can have it go on, when a limit renews for example, and that message doesn't count as the user's. */
	async #restsAgain({ id, fields }: Kept<Task>, session: string, { at, unread }: End, halted = false) {
		if (fields.state === "working" || (await this.#storage.get(`over:${id}`)) !== LIFTED) return
		const spoke = () => (this.#spoken.get(session) ?? 0) > at
		if (spoke()) return
		// The next words of the user may be on their way already, or come right now.
		await this.#storage.set(`unread:${id}`, unread.join(" "))
		await this.#storage.set(`over:${id}`, session)
		if (halted) await this.#storage.set(`halted:${id}`, "yes")
		if (!spoke()) return
		await this.#storage.set(`over:${id}`, LIFTED)
		await this.#storage.set(`halted:${id}`, "")
	}

	/** What is known at the moment when a run of `session` ends. */
	#ends(session: string, at = Date.now()): End {
		return { at, unread: [...(this.#unread.get(session) ?? [])] }
	}

	/** A run of `session` is over, and it left this running in the background. */
	async leaves(session: string, work: readonly Work[]) {
		this.#background.idle(session, work)
		const worker = (await this.#storage.get(`worker:${session}`)) as unknown as Worker | undefined
		if (!worker) return
		const [key, waits] = [`behind:${session}`, work.length > 0]
		// Known after a restart too, which ends all of it.
		const waited = (await this.#storage.get(key)) === true
		if (waited !== waits) await this.#storage.set(key, waits)
		await this.#one(`waited:${session}`, async () => {
			if (waits || (await this.#storage.get(`waited:${session}`))) await this.#storage.set(`waited:${session}`, (await this.#waited(session, worker, waited)) as any)
		})
	}

	/** How long a Worker has waited until now. OpenCode says when it last rested: from the end of its last run (`idle`) to the start
	 * of the next one (`busy`), or until now. So no work is counted, also when a question at the end of a turn has the same run go
	 * on, which changes neither of the two. `behind`: whether something ran in the background while it rested. */
	async #waited(session: string, { task, alone, directory }: Worker, behind: boolean): Promise<Waited> {
		const sent = Number((await this.#storage.get(`sent:${task}`)) ?? 0)
		const known = (await this.#storage.get(`waited:${session}`)) as unknown as Waited | undefined
		// It begins anew when the Worker is told to go on, whether or not that message ever comes.
		const { sum, until, commits } = known?.sent === sent ? known : { sum: 0, until: sent, commits: alone ? await commitsIn(directory) : 0 }
		const { busy = 0, idle = 0 } = (await this.harness.session(session))?.time ?? {}
		// What ran before this server ended with the one before.
		const rested = behind && idle >= BORN ? (busy > idle ? busy : Date.now()) - Math.max(idle, until) : 0
		return { sum: sum + Math.max(0, rested), until: Date.now(), sent, commits }
	}

	/** Whether the message that has a Worker go on may still be on its way, so that the turn before says nothing about its task.
	 * `busy`: when its last turn began. */
	async #isSent(task: string, busy = 0): Promise<boolean> {
		const sent = Number((await this.#storage.get(`sent:${task}`)) ?? 0)
		// The clock may have been set back.
		return Math.abs(Date.now() - sent) < ARRIVES_MS && busy <= sent
	}

	/** Whether a Worker stopped to wait for something in the background that ended with an earlier server. Nothing wakes it any
	 * more, unless somebody has just had it go on. */
	async #waitsForNothing(task: string, { id, time }: Session): Promise<boolean> {
		return time.idle !== undefined && time.idle < BORN && (time.busy ?? 0) <= time.idle && (await this.#storage.get(`behind:${id}`)) === true && !(await this.#isSent(task, time.busy))
	}

	/** How often a Worker was asked why it stopped, and how many commits it had made by then. With a new one it has got on since, so
	 * the count begins anew. Only a commit counts: with steps alone, one that looks at something and stops again each time would be
	 * asked forever. In a folder where others work too, it isn't known whose a commit is. */
	async #askedBefore({ id }: Kept<Task>, session: string): Promise<{ count: number; commits: number }> {
		const worker = (await this.#storage.get(`worker:${session}`)) as unknown as Worker | undefined
		const commits = worker?.alone ? await commitsIn(worker.directory) : 0
		const [count = 0, before = commits] = String((await this.#storage.get(`nudged:${id}`)) ?? 0).split(" ").map(Number)
		return { count: commits > before ? 0 : count, commits }
	}

	/** A run of `session` is over, and it went well. Asks a Worker that didn't end its task about it, and gives it up after
	 * some times. `busy`: it left something running in the background, which wakes it. */
	async settle(session: string, busy: boolean) {
		const end = this.#ends(session)
		const record = await this.taskOf(session)
		if (record && !busy) await this.#restsAgain(record, session, end)
		if (!record || record.fields.state !== "working" || this.#waits.get(session)?.size) return
		if (await this.#storage.get(`start:${record.id}`)) return
		// This run is from before that start. Asked why it stopped, the Worker would be given up before it hears that it goes on.
		if (await this.#startsSoon(record)) return
		// The turn before may end just then. When the message came into that turn, `#check` looks after the Worker later.
		const { busy: began = 0 } = (await this.harness.session(session))?.time ?? {}
		if (await this.#isSent(record.id, began)) return
		const awaits = await this.#awaits(session)
		if (awaits.length > 0) {
			const over: Waiting[] = []
			for (const one of awaits) if (await this.#over(one)) over.push(one)
			if (over.length === 0) return
			const whom = over.map(({ to }) => to)
			if (!(await this.#wake(session, message(over[0]!.at, record.id, ...whom, "no answer"), unanswered(record.id, whom.join(" and ")), "No answer came"))) return
			for (const to of whom) await this.#storage.set(`awaits:${session}:${to}`, "")
			return
		}
		// It waits for a token, and goes on when that comes. That isn't its fault, so it isn't counted.
		if (await this.#waitsForToken(session)) return
		// It stopped to wait for a command, whose result wakes it.
		const { running, ended } = this.#background.of(session)
		const minutes = this.#policy.command_minutes
		const worker = (await this.#storage.get(`worker:${session}`)) as unknown as Worker | undefined
		const again = (waited: Waited) => this.#one(`waited:${session}`, () => this.#storage.set(`waited:${session}`, { ...waited, sum: 0, until: Date.now() } as any))
		const waited = running.size > 0 && worker ? await this.#waited(session, worker, true) : undefined
		if (waited) {
			if (waited.sum < minutes * MINUTE) return
			const commits = worker!.alone ? await commitsIn(worker!.directory) : 0
			// It has got on since.
			if (commits > waited.commits) return void (await again({ ...waited, commits }))
		}
		if (running.size === 0 && Math.abs(Date.now() - ended) < ARRIVES_MS && began < ended) return
		// What the user didn't answer keeps it from its end, so it isn't asked about that, and never given up for it.
		const denied = await this.lapses.open(session)
		if (denied.length > 0) return this.#staysPut(record, denied)
		const { count, commits } = await this.#askedBefore(record, session)
		if (count < this.#policy.nudges) {
			// With `sent`, because the user's words begin a new count without changing the task, and OpenCode takes each id only once. The
			// same goes for a new commit.
			const same = [record.id, record.revision, Number((await this.#storage.get(`sent:${record.id}`)) ?? 0), count, commits]
			if (!(await this.#wake(session, message(record.changed.at, ...same), nudge(record.id, [...running.values()], minutes), "Asked how the task ended"))) return
			await this.#storage.set(`nudged:${record.id}`, `${count + 1} ${commits}`)
			if (!waited) return
			await again({ ...waited, commits })
			await this.#tellOfWait(record, [...running.values()], same)
		} else if (running.size > 0) await this.#fell(record, "failed", "ended without a result", `It stopped several times without saying whether the task is done, and has waited ${minutes} minutes more for what it had in the background: ${line([...running.values()].join("; "), 300)}`)
		else await this.#fell(record, "failed", "ended without a result", "It stopped several times without saying whether the task is done.")
	}

	/** The user and the Coordinator hear that a Worker waits for something that may never come. */
	async #tellOfWait(record: Kept<Task>, running: string[], same: (string | number)[]) {
		const session = record.fields.session!
		const parent = await this.#parentOf(record)
		const what = `waits for what it has in the background, for ${this.#policy.command_minutes} minutes in all without a new commit`
		const why = `Its Worker was asked whether that leads anywhere. This runs now: ${line(running.join("; "), 300)}`
		await this.#do(record.id, [
			event(session, { project: record.fields.project, task: record.id, who: session, what: "decided", text: `${line(record.fields.goal)}: ${what}`, why, leads_to: { session } }, ...same, "waits"),
			...(parent ? [{ tell: { session: parent, id: message(Date.now(), ...same, "waits"), text: happened(record, what, why), label: inShort(record, what, why), wake: false, about: session } }] : []),
		])
	}

	/** A Worker has nothing left to do but what the user didn't answer. It isn't asked why it stopped, and waits until they are
	 * back. The Coordinator hears of each request once. */
	async #staysPut(record: Kept<Task>, denied: Lapsed[]) {
		const session = record.fields.session!
		const parent = await this.#parentOf(record)
		const ids = idsOf(denied)
		await this.#change(record.id, async (now) => {
			if (now.fields.session !== session || now.fields.state !== "working" || (await this.#ended(now)) || (await this.#startsSoon(now))) return { steps: [], answer: undefined }
			const heard = (await this.#storage.get(`stays:${now.id}`)) === ids
			const what = "waits for the user, who is away"
			const why = `Nobody answered ${denied.length === 1 ? "this request" : `these ${denied.length} requests`} for permission in time: ${line(denied.map(({ about }) => about).join("; "), 300)}. Its Worker has nothing else to do. It goes on by itself when the user answers, so don't have it go on.`
			return {
				steps: [
					{ keep: { key: `question:${now.id}`, value: "open" } },
					{ keep: { key: `stays:${now.id}`, value: ids } },
					{ change: { as: session, task: now.id, session, set: { state: "needs_user" } } },
					...(heard ? [] : [event(session, { project: now.fields.project, task: now.id, who: session, what: "asked", text: `${line(now.fields.goal)}: waits for you`, why: line(why, 500), leads_to: { session } }, now.id, ids, "stays")]),
					...(parent && !heard ? [{ tell: { session: parent, id: message(Date.now(), now.id, ids, "stays"), text: happened(now, what, why), label: inShort(now, what, why), wake: true, about: session } }] : []),
				],
				answer: undefined,
			}
		})
	}

	/** The user answered a request after it was denied for lack of an answer, and the agent of `root` hears it. With a yes it goes on. */
	async #decided(root: string, one: Lapsed, allowed: boolean, same: boolean) {
		const text = answeredLate(one.about, allowed, same)
		const label = `${allowed ? "You allowed" : "You said no to"}: ${line(one.about, 80)}`
		const id = message(Date.now(), one.id, "answered late")
		if (!(await this.#workerOf(root))) return this.harness.tell(root, id, text, label, allowed ? new Pass("a Coordinator") : undefined, allowed)
		const record = await this.taskOf(root)
		if (!record || (await this.#ended(record))) throw new Refused("The task of this agent was ended, so it doesn't go on.")
		// One that waits for nothing else has to hear a no too, to end its task.
		const wakes = allowed || (record.fields.state === "needs_user" && (await this.#storage.get(`stays:${record.id}`)) && (await this.lapses.open(root)).length === 0)
		if (!wakes) return this.harness.tell(root, id, text, label)
		const pass = await this.#mayRun(record, undefined, "same")
		if (typeof pass === "string") {
			this.#asksInstead(record, pass)
			throw new Refused(`The agent can't go on: ${pass}`)
		}
		const parent = await this.#parentOf(record)
		const heard = await this.#change(record.id, async (now) => {
			if (await this.#ended(now)) return { steps: [], answer: false }
			const [done, waits] = [now.fields.state === "done", now.fields.state === "needs_user"]
			return {
				steps: [
					...Object.entries({ sent: String(Date.now()), nudged: "0", question: "", halted: "", stays: "", over: done ? LIFTED : "" }).map(([name, value]) => ({ keep: { key: `${name}:${now.id}`, value } })),
					...((await this.duels.isSilent(now.id)) ? [{ keep: { key: `words:${now.id}`, value: "" } }] : []),
					...(done || this.#waits.get(root)?.size ? [] : [{ change: { as: root, task: now.id, session: root, set: { state: "working" as State } } }]),
					event(root, { project: now.fields.project, task: now.id, who: root, what: "answered", text: `${line(now.fields.goal)}: ${allowed ? "allowed" : "refused"} afterwards: ${line(one.about, 200)}`, leads_to: { session: root } }, one.id, "answered late"),
					...(parent && waits ? [{ tell: { session: parent, id: message(Date.now(), one.id, "answered"), text: answered(now), label: `Answered: ${line(now.fields.goal, 80)}`, wake: false, about: root } }] : []),
					{ tell: { session: root, id, text, label, wake: true } },
				],
				answer: true,
			}
		})
		if (!heard) throw new Refused("The task of this agent was ended meanwhile, so it doesn't go on.")
		this.#ending.delete(root)
	}

	/** Whether the agent of `root` can still go on with what the user answers. */
	async #canHear(root: string): Promise<boolean> {
		const session = await this.harness.session(root)
		if (!session || (session.time as { archived?: number }).archived) return false
		const worker = await this.#workerOf(root)
		if (!worker) return true
		const record = await this.#task(worker.task)
		return record !== undefined && record.fields.session === root && !(await this.#ended(record))
	}

	/** The conversation that `session` works for as a subagent, or itself. */
	async #above(session: string): Promise<{ id: string }> {
		let found = { id: session }
		for (let id: string | undefined = session; id !== undefined; id = (await this.harness.session(id))?.parentID) found = { id }
		return found
	}

	/** A command of `session` was refused because a token isn't there yet. A subagent isn't woken by itself, so whoever started it is. */
	async #sentAway(session: string, which: Which) {
		const worker = await this.#workerOf(session)
		let top = worker?.session ?? session
		if (!worker) for (let up = (await this.harness.session(top))?.parentID; up !== undefined; up = (await this.harness.session(up))?.parentID) top = up
		await this.#storage.set(`token:${which}:${top}`, Date.now())
	}

	/** Whether `session` was sent away for a token that may still come by itself. */
	async #waitsForToken(session: string): Promise<boolean> {
		for (const which of WHICH) if (tokens().expected(which) && (await this.#storage.get(`token:${which}:${session}`))) return true
		return false
	}

	/** Has everybody go on that was sent away for a token which is there now. */
	async #tokensCame() {
		for (const which of WHICH) {
			const stands = tokens().stands(which)
			if (stands !== "there" && stands !== "none") continue
			for (const { key, value } of await this.#entries(`token:${which}:`)) {
				if (!value) continue
				await this.#one(key, async () => {
					if (!(await this.#storage.get(key))) return
					const session = key.slice(`token:${which}:`.length)
					const now = await this.harness.session(session)
					const record = now && (await this.taskOf(session))
					// The user may have stopped it since, and then it is theirs to have it go on. Without the token there is nothing to say, and
					// its task is looked after as always.
					const goes = stands === "there" && now && (works(now) || now.outcome === "succeeded") && (!record || record.fields.state === "working")
					if (goes) await this.#wake(session, message(Number(value), session, which, "token"), arrived(NAMES[which]), `The ${NAMES[which]} is there`)
					await this.#storage.set(key, "")
				})
			}
		}
	}

	/** The server ended while a Worker worked. It goes on, unless the user doesn't want that, it is long ago, or it happens again
	 * and again. The adapter of the window does the same for all conversations (crates/opencode/README.md, "Sessions that stand
	 * still"), and usually comes first. */
	async #revive(record: Kept<Task>, worker: Session) {
		const { id } = record
		const session = worker.id
		const now = await this.harness.session(session)
		if (!now || !(died(now) || (await this.#waitsForNothing(id, now))) || (await this.#storage.get(`start:${id}`)) || (await this.#storage.get(`question:${id}`))) return
		const { created, busy, idle, updated } = now.time
		const cut = String(busy ?? created)
		const why = staysCut() ?? (Date.now() - Math.max(created, busy ?? 0, idle ?? 0, updated) > DAY ? "Nothing has happened in it for more than a day." : undefined)
		if (why) {
			if ((await this.#storage.get(`cut:${id}`)) === cut) return
			const parent = await this.#parentOf(record)
			const what = "was cut off when OpenCode ended"
			const reason = `${why} It goes on when the user writes to its Worker, or starts the task again.`
			await this.#change(id, async (task) => ({
				steps: task.fields.session !== session || !["working", "needs_user"].includes(task.fields.state) || (await this.#ended(task)) ? [] : [
					event(session, { project: task.fields.project, task: id, who: session, what: "asked", text: `${line(task.fields.goal)}: ${what}`, why: reason, leads_to: { session } }, id, cut, "cut"),
					{ change: { as: session, task: id, session, set: { state: "needs_user" } } },
					...(parent ? [{ tell: { session: parent, id: message(Number(cut), id, "cut"), text: happened(task, what, reason), label: inShort(task, what, reason), wake: false, about: session } }] : []),
					{ keep: { key: `cut:${id}`, value: cut } },
				],
				answer: undefined,
			}))
			return
		}
		const known = await this.#storage.get(`revived:${id}`)
		const times = (Array.isArray(known) ? (known as number[]) : []).filter((at) => Date.now() - at < DAY)
		if (times.length >= this.#policy.restarts_a_day) return this.#fell(record, "failed", "ended without a result", `OpenCode ended ${times.length} times within a day while the Worker worked, so it wasn't started once more.`)
		// The same id would start nothing a second time, so each server has its own.
		if (await this.#wake(session, message(Number(cut), id, Math.round(BORN), "died"), interrupted(id), "Goes on after OpenCode was started again")) await this.#storage.set(`revived:${id}`, [...times, Date.now()])
	}

	/** Everybody whose answer a Worker waits for. */
	async #awaits(session: string): Promise<Waiting[]> {
		return (await this.#stored<Waiting | "">(`awaits:${session}:`)).filter((one) => one !== "")
	}

	async #waitsNoMore(session: string): Promise<Step[]> {
		return (await this.#awaits(session)).map(({ to }) => ({ keep: { key: `awaits:${session}:${to}`, value: "" } }))
	}

	/** Whether no answer is to be expected any more: it took too long, or whoever was asked has stopped without one. */
	async #over({ to, at }: Waiting): Promise<boolean> {
		if (Date.now() - at > this.#policy.answer_minutes * MINUTE) return true
		if (!to.startsWith("ses")) return false
		const other = await this.harness.session(to)
		if (!other) return true
		// It asked somebody itself, so it goes on when that is answered.
		if (works(other) || (await this.#awaits(to)).length > 0 || this.#waits.get(to)?.size) return false
		const { idle } = other.time
		// The message may still be on its way right after a run.
		return idle !== undefined && idle > at && Date.now() - idle > this.#policy.check_every_seconds * SECOND
	}

	/** The user wrote to a Worker, which answers its question if it has one. */
	async spoke(session: string, id: string) {
		if (!this.tracker.runs) return
		const record = await this.taskOf(session)
		if (!record) return
		// The turn before may only end now, and doesn't tell how this one goes (`settle`). What came before isn't counted any more.
		const sent = Date.now()
		// OpenCode says when it hands this message to the Worker, so a run that breaks after that isn't one from before
		// (`#brokeBefore`). It may have said so already. Before `sent` is written, so that nobody reads that with an older note.
		this.#wentOn.set(record.id, { sent, message: id })
		await this.#storage.set(`sent:${record.id}`, String(sent))
		await this.#storage.set(`nudged:${record.id}`, "0")
		await this.#storage.set(`halted:${record.id}`, "")
		// While the task is being ended, `#wrote` sees to it.
		if (await this.#storage.get(`over:${record.id}`)) await this.#storage.set(`over:${record.id}`, LIFTED)
		this.#ending.delete(session)
		if (!(await this.#storage.get(`question:${record.id}`))) return
		const parent = await this.#parentOf(record)
		await this.#change(record.id, async (now) => ({
			steps: now.fields.state !== "needs_user" || (await this.#ended(now)) ? [] : [
				{ keep: { key: `question:${now.id}`, value: "" } },
				// The question is no result, however this ends.
				...((await this.duels.isSilent(now.id)) ? [{ keep: { key: `words:${now.id}`, value: "" } }] : []),
				{ change: { as: session, task: now.id, session, set: { state: "working" } } },
				// Without the answer, which may be a password. And not by whom: an agent with a shell can write there too.
				event(session, { project: now.fields.project, task: now.id, who: session, what: "answered", text: `${line(now.fields.goal)}: answered in the Worker's conversation`, leads_to: { session } }, id, "answered"),
				...(parent ? [{ tell: { session: parent, id: message(Date.now(), id, "answered"), text: answered(now), label: `Answered: ${line(now.fields.goal, 80)}`, wake: false, about: session } }] : []),
			],
			answer: undefined,
		}))
	}

	/** Something ended or stopped the work that the Worker didn't say itself. `at`: when the user stopped it. */
	async #fell(record: Kept<Task>, state: "failed" | "needs_user", what: string, why: string, wake = true, at = 0, broke?: { heard: number }) {
		const session = record.fields.session!
		const parent = await this.#parentOf(record)
		await this.#change(record.id, async (now) => {
			// What came before the user's start doesn't count against it.
			if (await this.#startsSoon(now, at)) return { steps: [], answer: undefined }
			// Nor does a run that broke off before the Worker went on. Only here, where nobody has it go on at the same time.
			if (broke && (await this.#brokeBefore(now, session, broke.heard))) return { steps: [], answer: undefined }
			// One that was put back isn't about this Worker any more.
			if (now.fields.session !== session || !["working", "needs_user"].includes(now.fields.state) || now.fields.state === state || this.#followed.get(now.id)?.back) return { steps: [], answer: undefined }
			const id = newId("post")
			return {
				steps: [
					{ change: { as: session, task: now.id, session, set: { state } } },
					event(session, { project: now.fields.project, task: now.id, who: session, what: state === "failed" ? "failed" : "asked", text: `${line(now.fields.goal)}: ${what}`, why: line(why, 500), leads_to: { session } }, id),
					...(parent ? [{ tell: { session: parent, id: message(Date.now(), id), text: happened(now, what, why), label: inShort(now, what, why), wake, about: session } }] : []),
				],
				answer: undefined,
			}
		})
	}

	/** Whether a run that ended with an error is one from before the Worker was told to go on, so that it says nothing about what
	 * comes. `heard`: when that end was heard, or 0 when somebody only looked at the session. A run that began after that moment is
	 * another one. Without such a run, the message may still be on its way, as in `settle`: `#check` looks again, so one that stays
	 * broken fails when that time is over. */
	async #brokeBefore({ id }: Kept<Task>, session: string, heard: number): Promise<boolean> {
		const busy = (await this.harness.session(session))?.time.busy ?? 0
		if (heard > 0 && busy > heard) return true
		if (!(await this.#isSent(id, busy))) return false
		// The clock can't tell which run had the message: the user's own starts a run before this program hears of it. But
		// OpenCode says when it handed that message over. Then nothing is on its way any more, and the run that had it broke.
		const went = this.#wentOn.get(id)
		if (went?.sent !== Number((await this.#storage.get(`sent:${id}`)) ?? 0)) return true
		// It says so a moment later.
		for (const end = Date.now() + HANDED_MS; this.#unread.get(session)?.has(went.message); await Bun.sleep(20)) if (Date.now() > end) return true
		// Unless it was handed to a run that began since, which goes on.
		const now = await this.harness.session(session)
		return now !== undefined && (works(now) || (heard > 0 && (now.time.busy ?? 0) > heard))
	}

	// What sessions do

	#listen(ctx: Plugin.Context) {
		this.#listening?.end.abort()
		const listening = new AbortController()
		this.#listening = { to: ctx, end: listening }
		const types = ["session.execution.started", "session.execution.failed", "session.execution.interrupted", "permission.asked", "permission.replied", "form.created", "form.replied", "form.cancelled", "session.inbox.delivered", "session.inbox.cancelled", "session.retry.scheduled", "experimental.job.updated"] as const
		void (async () => {
			for await (const event of ctx.event.subscribe({ types: [...types], signal: listening.signal } as any)) {
				const { type, data, created } = event as unknown as { type: string; data: any; created: number }
				if (type === "experimental.job.updated") {
					this.#background.hears(data.info.sessionID, data.info, data.info.status === "running")
					continue
				}
				const session = data.sessionID ?? data.form?.sessionID
				if (type.startsWith("session.inbox.")) {
					this.#unread.get(session)?.delete(data.inboxID)
					continue
				}
				// What is delivered next belongs to the next run.
				const end = this.#ends(session, created)
				// In their order for each session, and none waits for another session.
				if (typeof session === "string") void this.#one(`session:${session}`, () => this.#heard(type, session, data, end)).catch((problem) => this.#say(problem))
			}
		})().catch((problem) => {
			if (!listening.signal.aborted) console.error("tasks: what sessions do isn't heard any more, only looked up:", problem)
		})
	}

	async #heard(type: string, session: string, data: any, end: End) {
		if (type === "permission.asked") await this.lapses.asked(data).catch((problem) => this.#say(problem))
		if (type === "permission.asked" || type === "form.created") return this.#asks(session, data)
		if (type.startsWith("session.execution.")) this.lapses.ended(session)
		if (type === "form.replied") this.lapses.back()
		if (type === "permission.replied" || type === "form.replied" || type === "form.cancelled") {
			const id = data.requestID ?? data.id
			if (type === "permission.replied") await this.lapses.answered(id, data.reply !== "reject")
			for (const steps of this.#paused.values()) steps.delete(id)
			for (const [worker, waits] of this.#waits) if (waits.delete(id)) await this.#answered(worker)
			return
		}
		if (!this.tracker.runs) return
		const record = await this.taskOf(session)
		if (!record) return
		if (type === "session.execution.started") {
			this.#waits.delete(session)
			this.#limited.delete(session)
			this.#cutShort.delete(session)
			await this.#answered(session)
		} else if (type === "session.execution.failed") {
			await this.#failed(record, data.error, end.at)
		} else if (type === "session.retry.scheduled") {
			if (isUsedUp(data.error)) this.#limited.add(session)
			else this.#limited.delete(session)
		} else if (data.reason === "user") {
			// "Go on" ends a run first that still tries a used-up limit, and what the user wants isn't over then. Otherwise they stopped it.
			if (!this.#limited.has(session)) await this.#restsAgain(record, session, end, true)
			// OpenCode calls every end of a run the user's. Whoever has it go on in the moment of that end has to read what really happened.
			if (this.#cutShort.delete(session)) await this.#fell(record, "needs_user", "was stopped", "The Worker still ran some time after it had ended its task, so its run was ended. It goes on when the user says so.", false)
			else await this.#fell(record, "needs_user", "was stopped by the user", "The user stopped the Worker. It goes on when the user says so.", false, end.at)
		}
	}

	/** The run of a Worker ended with an error. When a limit is used up, the user decides how it goes on. */
	async #failed(record: Kept<Task>, failure: Failure = {}, heard = 0) {
		const { type = "", message = "" } = failure
		if (isUsedUp(failure)) await this.#fell(record, "needs_user", LIMIT, `${message} The user is asked whether to wait or to go on with another model.`, false, 0, { heard })
		else await this.#fell(record, "failed", "stopped with an error", message || type || "Its last run failed. The conversation of the Worker says why.", true, 0, { heard })
	}

	/** A session waits for an approval or an answer. */
	async #asks(session: string, data: any) {
		if (!this.tracker.runs) return
		let worker: Session | undefined = await this.harness.session(session)
		let record = await this.taskOf(session)
		// A Worker's own subagent asks for it.
		for (let up = 0; !record && worker?.parentID && up < 10; up++) {
			worker = await this.harness.session(worker.parentID)
			if (worker) record = await this.taskOf(worker.id)
		}
		if (!record || !worker) return
		const what = data.form ? `a question: ${data.form.title ?? data.form.fields?.[0]?.label ?? "see its conversation"}` : `an approval: ${data.action} ${(data.resources ?? []).join(", ")}`
		const id = data.form?.id ?? data.id
		const waits = this.#waits.get(worker.id) ?? new Map<string, string>()
		this.#waits.set(worker.id, waits.set(id, line(what, 200)))
		if (!data.form && String(data.message ?? "").startsWith(MISSED)) this.#paused.set(worker.id, (this.#paused.get(worker.id) ?? new Map<string, string>()).set(id, session))
		await this.#waiting(record)
	}

	async #waiting(record: Kept<Task>) {
		const session = record.fields.session!
		await this.#change(record.id, async (now) => {
			const [what] = this.#waits.get(session)?.values() ?? []
			if (!what || now.fields.session !== session || now.fields.state !== "working") return { steps: [], answer: undefined }
			// There is nothing to ask about a task that the user has just stopped, and its Worker is stopped in a moment.
			if (await this.#ended(now)) return { steps: [], answer: undefined }
			// The user has just had it go on, which the next look carries out. Asked again now, their word would be lost.
			if (await this.#startsSoon(now)) return { steps: [], answer: undefined }
			const begun = await this.#storage.get(`begun:${now.id}`)
			// With another model, for example, another Worker has to begin. An attempt in a duel is only asked about step by step: its question
			// would name the model, so it isn't told, and the user can't agree to what they weren't shown.
			if (!(await this.duels.isSilent(now.id)) && this.#paused.get(session)?.size && typeof begun === "string" && onlyWords(begun, now.fields) && (await this.#mayRun(now, undefined, "same")) === MISSED) {
				// The window shows beside it what the task gives.
				const why = `${this.#asking(now, MISSED)} If you want it like this, the Worker can go on.`
				return {
					steps: [
						event(session, { project: now.fields.project, task: now.id, who: session, what: "asked", asks: "go_on", text: `Continue anyway? ${line(now.fields.goal)}`, why, leads_to: { session } }, now.id, now.revision, "go on"),
						{ keep: { key: `shown:${now.id}`, value: this.#seenAs(now) } },
						{ keep: { key: `held:${now.id}`, value: session } },
						{ change: { as: session, task: now.id, session, set: { state: "needs_user" } } },
					],
					answer: undefined,
				}
			}
			return {
				steps: [
					{ change: { as: session, task: now.id, session, set: { state: "needs_user" } } },
					event(session, { project: now.fields.project, task: now.id, who: session, what: "asked", text: `${line(now.fields.goal)}: waits for ${what}`, leads_to: { session } }, newId("post")),
				],
				answer: undefined,
			}
		})
	}

	/** The session goes on, so its task doesn't wait for the user any more. */
	async #answered(session: string) {
		const record = await this.taskOf(session)
		if (record?.fields.state !== "needs_user") return
		await this.#change(record.id, async (now) => ({
			// A question is answered by the user, and not by a run that another agent's message started.
			steps: now.fields.state === "needs_user" && !(await this.#storage.get(`question:${now.id}`)) && !(await this.#ended(now)) && !this.#waits.get(session)?.size ? [{ keep: { key: `held:${now.id}`, value: "" } }, { change: { as: session, task: now.id, session, set: { state: "working" } } }] : [],
			answer: undefined,
		}))
	}

	// Messages, decisions and reports

	/** Whether `other` may do more than `session`, by their modes. Without a mode the settings hold, and how much that is isn't
	 * known, so it counts as more than any mode but full access, and as the same as another one without. The first mode is
	 * more than that only where the settings ask about reading. */
	async outranks(session: string, other: string | undefined): Promise<boolean> {
		const [mine, theirs] = await Promise.all([session, other].map((id) => (id === undefined ? undefined : this.harness.session(id))))
		const own = modeOf(mine?.metadata)
		if (own === "full_access") return false
		const kept = theirs?.metadata?.[MODE]
		if (!theirs || (kept !== undefined && !MODES.includes(kept as Mode))) return true
		const more = modeOf(theirs.metadata)
		if (own === undefined && more === "ask_first") return !theirs.agent || loosens((await this.harness.agent(theirs.location.directory, theirs.agent)).permissions)
		if (own === undefined || more === undefined) return own !== more
		return MODES.indexOf(more) > MODES.indexOf(own)
	}

	/** Whether a message to `other` has to be shown to the user first, because it may do more than `session`, by its role or its
	 * mode. Only the mode counts for a Coordinator, which everybody has to be able to reach, and for Workers whose role the
	 * Coordinator that writes to them may start. */
	async exceeds(home: string, session: string, other: string | undefined): Promise<boolean> {
		const [mine, theirs] = await Promise.all([session, other].map((id) => (id === undefined ? undefined : this.harness.session(id))))
		if (!mine || !theirs?.agent || !mine.agent) return true
		const here = theirs.projectID === mine.projectID
		// The one of another project takes what it gets as a request (../agents/coordinator.md), so its role doesn't count either.
		if (theirs.agent === "coordinator") return this.outranks(session, other)
		if (here && mine.agent === "coordinator" && (await this.#mayStart(home, mine, theirs.agent))) return this.outranks(session, other)
		const [own, its] = await Promise.all([mine, theirs].map(({ agent, location }) => this.harness.agent(location.directory, agent!)))
		// The same comparison as for OpenCode's own tools. That another project gets it isn't what is asked here.
		const why = await refused("opencode_session_prompt", { sessionID: theirs.id }, {
			caller: { ...mine, agent: "sender" },
			thread: async () => ({ ...theirs, projectID: mine.projectID, agent: "receiver" }),
			agents: [{ ...own!, id: "sender" }, { ...its!, id: "receiver" }],
			folders: [],
			made: async () => undefined,
		})
		return why !== undefined
	}

	/** Sends a message to the Coordinator or a Worker of this project, or to the main channel of another one. `ask` has the user
	 * approve that it reaches somebody who may do more, and throws when they don't. */
	async send(home: string, session: string, to: string, text: string, why: string | undefined, ask: (receiver: string) => Promise<void>): Promise<string> {
		const project = await this.tracker.project(home)
		const [projects, tasks, coordinator, sender] = await Promise.all([this.tracker.all<Project>("project"), this.#tasks(), this.harness.coordinator(home), this.taskOf(session)])
		const mine = sender && (await this.#parentOf(sender))
		const target = to === "coordinator" ? (mine ?? coordinator?.id) : to
		if (sender && (await this.duels.isSilent(sender.id))) throw new Refused("You work on this alone: others got the same task, and the user compares the results. So you write to nobody until they have chosen. When only the user can answer something, end your task with `needs_user`.")
		if (!target) throw new Refused("This project has no Coordinator yet. The user starts one.")
		if (target === session) throw new Refused("That is you.")
		let other: Kept<Project> | undefined
		const worker = tasks.findLast(({ fields }) => fields.session === target)
		const isCoordinator = target === coordinator?.id || target === mine
		if (worker && (await this.duels.isSilent(worker.id))) throw new Refused(`${target} works on an attempt in a duel, and nobody writes to it until the user has chosen.`)
		if (!target.startsWith("ses")) {
			const named = projects.filter(({ id, fields }) => id === target || fields.name === target || fields.directory === target)
			if (named.length !== 1) throw new Refused(`${named.length === 0 ? "There is no" : "There is more than one"} project "${target}". Name it by its id: ${projects.map(({ id, fields }) => `${id} (${line(fields.name, 40)})`).join(", ")}.`)
			other = named[0]!
			if (other.id === project.id) return this.send(home, session, "coordinator", text, why, ask)
		} else if (worker && worker.fields.project !== project.id) throw new Refused(`${target} works for another project. Write to that project's main channel instead: ${worker.fields.project}.`)
		else if (!worker && !isCoordinator) throw new Refused(`${target} is no Worker of this project. \`task_list\` shows who there is.`)
		if (worker && !isCoordinator && (await this.#ended(worker))) throw new Refused(`The task of ${target} was ended, so nobody may have it go on, also not with a message. Only the user can take it up again.`)

		// Only now, because nobody should be asked about a message that is refused anyway.
		const receiver = async () => (other ? (await this.harness.coordinator(other.fields.directory))?.id : target)
		const reached = await receiver()
		if (await this.exceeds(home, session, reached)) {
			await ask(reached ?? target)
			// The user may have taken a while.
			if ((await receiver()) !== reached) throw new Refused("Whoever gets this is another one by now than the one that the user let it reach. Send it again.")
		}

		const pass = worker && !isCoordinator ? await this.#mayRun(worker, home, "same") : new Pass("a Coordinator")
		if (typeof pass === "string") throw new Refused(`That Worker gets no messages any more. ${pass} Start a new task, or ask the Coordinator to.`)
		const own = await this.taskOf(session)
		const id = newId("post")
		// It may end its turn until the answer comes. What it says to somebody who waits for it is that answer, which may ask
		// something back, so whoever gives it may wait too. Right after an approval the task still says that it waits for the user.
		const answers = other ? [] : (await this.#awaits(target)).filter(({ to }) => [session, project.id].includes(to))
		const waits: Step[] = [
			// The answer is on its way from here on. A turn of the one who waits that ends until it is there says nothing (`settle`).
			// Before it waits no more, so that one of the two always holds.
			...(answers.length > 0 && worker ? [{ keep: { key: `sent:${worker.id}`, value: String(Date.now()) } }] : []),
			...answers.map(({ to }) => ({ keep: { key: `awaits:${target}:${to}`, value: "" } })),
			...(own && ["working", "needs_user"].includes(own.fields.state) ? [{ keep: { key: `awaits:${session}:${target}`, value: { to: target, at: Date.now() } } }] : []),
		]
		const listens = mine ?? coordinator?.id
		const rests = worker !== undefined && !isCoordinator && worker.fields.state !== "working" && (await this.#storage.get(`over:${worker.id}`)) === target
		const whom = other ? `the project ${line(other.fields.name, 60)}` : isCoordinator ? "the Coordinator" : `the Worker of “${line(worker!.fields.goal, 60)}”`
		await this.#do(id, [
			...waits,
			letter(pass, session, id, other ? { project: other.id } : { session: target }, other ? abroad(project, text) : text),
			event(session, { project: project.id, ...(own && { task: own.id }), who: session, what: "wrote", text: `To ${whom}: ${line(text, 300)}`, why: why && line(why, 500), leads_to: { session: other ? session : target } }, id),
			// The user can follow it in both projects.
			...(other ? [event(session, { project: other.id, who: session, what: "wrote", text: `From the project ${line(project.fields.name, 60)}: ${line(text, 300)}`, why: why && line(why, 500), leads_to: { session } }, id, "there")] : []),
			// The Coordinator hears of what Workers settle, and isn't woken for it.
			...(own && !other && worker && listens && listens !== target ? [{ tell: { session: listens, id: message(Date.now(), id, "settled"), text: settled(session, target, text, why), label: `Settled between two Workers: ${line(text, 120)}`, wake: false, about: target } }] : []),
		])
		return `${other ? "Its Coordinator gets it, with who sent it." : isCoordinator ? "The Coordinator gets it." : "That Worker gets it."}${rests ? " It has ended its task, so it only answers and does no more work. Only the Coordinator can have it go on, with `task_go_on`." : ""} An answer comes as a message, so don't wait for it.`
	}

	async decided(home: string, session: string, text: string, why: string, task: string | undefined, pull?: string) {
		const project = await this.tracker.project(home)
		const mine = (await this.taskOf(session))?.id
		if (mine && (await this.duels.isSilent(mine))) throw new Refused("Your task is an attempt in a duel, so this doesn't go into the timeline now. Say it when you end your task: the user reads it there.")
		const own = task ?? mine
		if (task && (await this.#task(task))?.fields.project !== project.id) throw new Refused(`This project has no task ${task}.`)
		const id = newId("post")
		await this.#do(id, [event(session, { project: project.id, ...(own && { task: own }), who: session, what: "decided", text: line(text, 500), why: line(why, 1000), leads_to: pull ? { pull_request: pull } : { session } }, id)])
	}

	/** Another part of the program did something about a task by itself, such as pausing what its Worker had set up. It stands in the
	 * timeline, and the Coordinator reads it in its next run. The same `id` counts once. */
	async notice(home: string, id: string, { task, session, text, label }: { task?: string; session: string; text: string; label: string }) {
		const about = `notice:${id}`
		await this.#one(about, async () => {
			// One that a kill interrupted.
			for (const job of await this.#jobs()) if (job.about === about) await this.#goOn(job)
			if (await this.#storage.get(`noticed:${id}`)) return
			const project = await this.tracker.project(home)
			const parent = (await this.harness.session(session))?.metadata?.["projectile-committing-parent"]
			const coordinator = typeof parent === "string" ? parent : (await this.harness.coordinator(home))?.id
			// The tracker refuses an event of a task that isn't there any more.
			const there = task !== undefined && (await this.#task(task)) !== undefined
			await this.#do(about, [
				event(session, { project: project.id, ...(there && { task }), who: session, what: "decided", text: line(text, 500), leads_to: { session } }, about),
				...(coordinator ? [{ tell: { session: coordinator, id: message(Date.now(), about), text: noticed(text), label, wake: false } }] : []),
				{ keep: { key: `noticed:${id}`, value: "told" } },
			])
		})
	}

	async reported(home: string, session: string, now: string, waits: string, next: string) {
		const project = await this.tracker.project(home)
		await this.#do(project.id, [{ save: { as: session, id: newId("report"), fields: { project: project.id, now, waits, next } } }])
	}

	/** Asks the project's Coordinator for a report. */
	async askForReport(home: string, asked: boolean, at = Date.now()): Promise<void> {
		await this.tracker.project(home)
		const coordinator = await this.harness.coordinator(home)
		if (!coordinator) throw new Refused("This project has no Coordinator yet, so nobody can say how it stands. Start a conversation with the agent `coordinator`.")
		await this.harness.tell(coordinator.id, message(at, home, String(asked)), report(asked), asked ? "Ask for a report" : "Time for a report", new Pass("a Coordinator"))
	}

	async list(home: string, session?: string): Promise<{ tasks: Kept<Task>[]; settled: { at: number; from: string; text: string }[]; waits: Wait[] }> {
		const project = await this.tracker.project(home)
		const [tasks, events] = await Promise.all([this.#tasks(), this.tracker.all<{ project: string; what: What; who: { agent?: string }; text: string; at: number; leads_to?: { session?: string } }>("event")])
		const own = session === undefined ? undefined : await this.duels.attemptOf(session)
		const alone = own && tasks.findLast(({ fields }) => fields.session === own)
		if (alone && (await this.duels.isSilent(alone.id))) return { tasks: [alone], settled: [], waits: [] }
		const hidden = await this.duels.hidden(tasks)
		const ours = tasks.filter(({ id, fields }) => fields.project === project.id && !hidden.has(id))
		const workers = new Set(ours.map(({ fields }) => fields.session).filter(Boolean))
		const between = events.filter(({ fields }) => fields.project === project.id && fields.what === "wrote" && workers.has(fields.who.agent) && workers.has(fields.leads_to?.session))
		return { tasks: ours, settled: between.slice(-20).map(({ fields }) => ({ at: fields.at, from: fields.who.agent!, text: fields.text })), waits: await this.#waitingMerges(home) }
	}

	// Merging

	/** The sessions that made these commits. A commit counts for one that it names when it was made in the folder of its task.
	 * Where others work too, that session also has to have reported the pull request. */
	async makers(commits: { sha: string; sessions: string[] }[], pull: string): Promise<string[]> {
		const makers = new Set<string>()
		const logs = new Map<string, Set<string>>()
		for (const { sha, sessions } of commits) {
			let by = 0
			for (const session of new Set(sessions)) {
				const worker = (await this.#storage.get(`worker:${session}`)) as unknown as Worker | undefined
				if (!worker) continue
				if (await this.duels.isSilent(worker.task)) throw new Refused(`The commit ${sha.slice(0, 7)} is from an attempt in a duel that the user didn't choose or hasn't chosen yet, so it isn't merged.`)
				if (!logs.has(session)) logs.set(session, await madeIn(worker.directory))
				if (!logs.get(session)!.has(sha) || !(worker.alone || (await this.#storage.get(`opened:${session}:${pull}`)))) continue
				makers.add(session)
				by++
			}
			const known = await Promise.all(sessions.map((session) => this.#storage.get(`worker:${session}`)))
			if (by === 0 && !known.some(Boolean)) throw new Refused(`The commit ${sha.slice(0, 7)} names the session ${sessions.join(", ")}, which has no task here, so nobody could tell later which task to undo. It isn't merged. Start a task for a builder that makes the same change on a branch of its own, or leave this one to the user.`)
			if (by === 0) throw new Refused(`The commit ${sha.slice(0, 7)} names the session ${sessions.join(", ")}, but it wasn't made by the task of that session, as far as can be told from its folder. So nobody could tell later which task to undo, and it isn't merged. Have the Worker that made it go on with \`task_go_on\`: it has to sign the commit with its own session, push it again and end its task with the address of the pull request. Then it needs a new review.`)
		}
		return [...makers]
	}

	/** Before GitHub is asked: after a kill in between, it is asked whether the merge went through. */
	async landing(landing: Landing) {
		const key = `merge:${landing.repository}#${landing.pull}`
		this.#landing.add(key)
		await this.#storage.set(key, landing as any)
	}

	/** GitHub gave no clear answer. It is asked soon. */
	unsure({ repository, pull }: { repository: string; pull: number }) {
		this.#landing.delete(`merge:${repository}#${pull}`)
		this.#checked = 0
	}

	/** GitHub answered. Without a commit it refused. */
	async landed(landing: Landing, commit: string | undefined) {
		const key = `merge:${landing.repository}#${landing.pull}`
		try {
			if (commit) {
				const project = await this.tracker.project(landing.home)
				const workers = (await Promise.all(landing.makers.map((session) => this.#storage.get(`worker:${session}`)))) as unknown as (Worker | undefined)[]
				const found = new Set(workers.flatMap((worker) => (worker ? [worker.task] : [])))
				for (const id of found) await this.#one(`task:${id}`, () => this.#merged(landing, commit, project.id, id))
				if (found.size === 0) await this.#merged(landing, commit, project.id)
			}
			await this.#storage.remove(key)
		} catch (problem) {
			if (!(problem instanceof Refused)) throw problem
			await this.#storage.remove(key)
			throw problem
		} finally {
			this.#landing.delete(key)
		}
	}

	async #merged({ repository, pull, url, title, coordinator, why }: Landing, commit: string, project: string, task?: string) {
		const about = task ?? project
		const undoes = task && ((await this.#storage.get(`undoes:${task}`)) as unknown as Undoes | undefined)
		const same = [repository, pull, about]
		if (task) {
			const before = ((await this.#storage.get(`merged:${task}`)) as string[] | undefined) ?? []
			await this.#storage.set(`merged:${task}`, [...new Set([...before, commit])])
		}
		await this.#do(about, [
			...(task ? [{ change: { as: coordinator, task, add: { commits: [commit], pull_requests: [url] } } }] : []),
			event(coordinator, { project, ...(task && { task }), who: coordinator, what: "merged", text: line(title, 300), why, leads_to: { pull_request: url } }, "merged", ...same),
			...(undoes ? [event(coordinator, { project, task: undoes.of, who: coordinator, what: "undone", text: `Taken back: ${line(title, 300)}`, why, leads_to: { pull_request: url } }, "undone", ...same)] : []),
		])
	}

	async #askWhatMerged() {
		const token = gitHub()
		if (!token) return
		for (const landing of await this.#stored<Landing>("merge:")) {
			if (this.#landing.has(`merge:${landing.repository}#${landing.pull}`)) continue
			await this.#whatMerged(landing, token).catch((problem) => this.#say(problem))
		}
	}

	async #whatMerged(landing: Landing, token: string) {
		await this.#becameOf(landing, token)
	}

	/** Asks GitHub what became of a pull request that it was, or may have been, asked to merge at `head`, without asking for the
	 * merge again. The commit when it is merged, "not" when it is closed or merged at another commit, "open" when it can still be
	 * merged, and nothing while GitHub doesn't say the commit yet. A note of the merge is settled with it. */
	async #becameOf({ repository, pull: number, head }: { repository: string; pull: number; head: string }, token: string): Promise<{ commit: string } | "not" | "open" | undefined> {
		const github = new GitHub(repository, token, process.env.PROJECTILE_COMMITTING_GITHUB_API)
		const pull = await github.pull(number, AbortSignal.timeout(GITHUB_MS))
		// It may only say so a moment later.
		if (pull.merged && !pull.merge_commit_sha) return undefined
		// As long as it is open, it can still be merged, so the note stays.
		if (!pull.merged && pull.state === "open") return "open"
		const commit = pull.merged && pull.head.sha === head ? pull.merge_commit_sha! : undefined
		const landing = (await this.#storage.get(`merge:${repository}#${number}`)) as unknown as Landing | undefined
		if (landing && !this.#landing.has(`merge:${repository}#${number}`)) await this.landed(landing, landing.head === head ? commit : undefined)
		return commit ? { commit } : "not"
	}

	// Merges that wait for their checks

	/** ../pull-requests says how a merge is tried. Returns how to take that back. */
	mergesWith(merger: Merger) {
		this.#mergers.add(merger)
		return () => void this.#mergers.delete(merger)
	}

	/** One after the other for a pull request: the call of a Coordinator, and the look at a merge that waits. */
	merging<T>(repository: string, pull: number, work: () => Promise<T>): Promise<T> {
		return this.#one(`merge-wait:${repository}#${pull}`, work)
	}

	/** The checks still run, so the merge is tried again with each look, until it is certain what becomes of it. One that waits for
	 * the same commit already keeps the time that it has waited, and goes to whoever asks now. Inside `merging`. */
	async wait(wait: Wait) {
		const key = `merge-wait:${wait.repository}#${wait.pull}`
		const before = (await this.#storage.get(key)) as unknown as Wait | undefined
		// What became of the one before is told first: it has the same place.
		if (before?.end) await this.#tellOfMerge(before)
		else if (before?.head === wait.head) return void (await this.#storage.set(key, { ...wait, at: before.at, ...(before.run && { run: before.run }), ...((wait.why ?? before.why) && { why: wait.why ?? before.why }) } as any))
		await this.#storage.set(key, wait as any)
		const [{ every } = { every: 0 }] = this.#mergers
		this.#tries.set(key, { next: Date.now() + every, failed: 0, silent: 0, pause: every })
	}

	/** The call of a Coordinator has merged or was refused, so nothing waits any more. Inside `merging`. */
	async waitsNoMore(repository: string, pull: number) {
		const key = `merge-wait:${repository}#${pull}`
		this.#tries.delete(key)
		if (await this.#storage.get(key)) await this.#storage.remove(key)
	}

	/** Whether GitHub was asked to merge a pull request and hasn't said what became of it. */
	async unanswered(repository: string, pull: number): Promise<boolean> {
		return (await this.#storage.get(`merge:${repository}#${pull}`)) !== undefined
	}

	/** The Coordinator takes a waiting merge back. Says what became of it. */
	callOff(repository: string, pull: number): Promise<string> {
		return this.merging(repository, pull, async () => {
			const key = `merge-wait:${repository}#${pull}`
			const wait = (await this.#storage.get(key)) as unknown as Wait | undefined
			if (!wait) throw new Refused(`No merge of pull request ${pull} waits for its checks, so there is nothing to call off.`)
			const off = `Called off. Pull request ${pull} isn't merged by itself any more: ${wait.url}`
			if (wait.end) {
				await this.waitsNoMore(repository, pull)
				return `It was over already. ${wait.end.merged ? "It is merged" : "It wasn't merged"}: ${wait.end.text}`
			}
			// GitHub may have been asked to merge already, without an answer. Then it is too late to take it back, and only GitHub
			// knows what became of it.
			const token = gitHub()
			const became = (await this.#storage.get(`merge:${repository}#${pull}`)) === undefined ? "open" : token ? await this.#becameOf(wait, token).catch(() => undefined) : undefined
			if (became === undefined) {
				await this.#storage.set(key, { ...wait, off: true } satisfies Wait as any)
				return `Too late to be sure: GitHub was asked to merge pull request ${pull} already and hasn't said what became of it. It isn't asked to merge again. A message says whether it is merged, as soon as GitHub answers: ${wait.url}`
			}
			await this.waitsNoMore(repository, pull)
			return typeof became === "object" ? `Too late: it was merged before this call, as ${became.commit}. ${wait.url}` : off
		})
	}

	/** The merges of a project that wait for their checks. */
	async #waitingMerges(home: string): Promise<Wait[]> {
		return (await this.#stored<Wait>("merge-wait:")).filter((wait) => wait.home === home && !wait.end).sort((a, b) => a.at - b.at)
	}

	/** Fails when the user has stopped or removed a task whose commits wait to be merged, since that was asked for. Their word
	 * counts more than the Coordinator's call. */
	async stillWanted(sessions: string[], since: number) {
		for (const session of sessions) {
			const worker = (await this.#storage.get(`worker:${session}`)) as unknown as Worker | undefined
			if (!worker) continue
			const record = await this.#task(worker.task)
			if (!record) throw new Refused(`The task ${worker.task}, which made these commits, was removed while its merge waited, so it isn't merged. Don't ask for it again unless the user says so.`)
			const word = await this.#word(record.id)
			const { fields, changed } = record
			if ((word?.stopped === "failed" && word.at >= since) || (["failed", "next"].includes(fields.state) && isUser(changed.by) && changed.at >= since))
				throw new Refused(`The user ${fields.state === "next" ? "put back" : "stopped"} the task ${record.id}, which made these commits, while its merge waited, so it isn't merged. Don't ask for it again unless the user says so.`)
		}
	}

	/** Tries the merges that wait. Not waited for, because GitHub may take long to answer. */
	#lookAtWaits() {
		if (this.#merging || this.#mergers.size === 0) return
		this.#merging = true
		void (async () => {
			for (const { repository, pull } of await this.#stored<Wait>("merge-wait:"))
				await this.merging(repository, pull, () => this.#lookAtWait(`merge-wait:${repository}#${pull}`)).catch((problem) => this.#say(problem))
		})()
			.catch((problem) => this.#say(problem))
			.finally(() => (this.#merging = false))
	}

	async #lookAtWait(key: string) {
		const wait = (await this.#storage.get(key)) as unknown as Wait | undefined
		const [merger] = this.#mergers
		if (!wait || !merger) return
		if (!wait.end) {
			const tries = this.#tries.get(key) ?? { next: 0, failed: 0, silent: 0, pause: 0 }
			if (Date.now() < tries.next) return
			this.#tries.set(key, tries)
			const end = await this.#tryToMerge(key, wait, tries, merger)
			if (!end) return
			// Before anybody is told: after a kill it is told and not tried again.
			wait.end = { ...end, at: Date.now() }
			await this.#storage.set(key, wait as any)
		}
		await this.#tellOfMerge(wait)
		this.#tries.delete(key)
		await this.#storage.remove(key)
	}

	/** One try. Returns what became of the merge, or nothing as long as that isn't certain. */
	async #tryToMerge(key: string, wait: Wait, tries: Tries, { attempt, every, silent }: Merger): Promise<{ merged: boolean; text: string } | undefined> {
		const { repository, pull, coordinator } = wait
		const sent = async () => ((await this.#storage.get(`merge:${repository}#${pull}`)) as unknown as Landing | undefined) !== undefined
		// Nobody would hear of it, and whoever asked for it may have been removed for a reason.
		const gone = !(await this.harness.session(coordinator))
		const unwanted = gone ? `The conversation ${coordinator}, which asked for it, is gone.` : wait.off ? "The Coordinator called it off." : undefined
		const tried = await (async (): Promise<Tried> => {
			// GitHub was asked to merge, by a try before this one or before a kill, and may have done it without saying so. That is
			// found out first, and nobody who doesn't want the merge any more has it asked for again.
			if (unwanted || (await sent())) {
				if (unwanted && !wait.off && !(await sent())) return { refused: unwanted }
				const token = gitHub()
				if (!token) return { later: "GitHub's token is missing." }
				const became = await this.#becameOf(wait, token)
				if (became === undefined) return { later: "GitHub doesn't say yet as which commit it was merged." }
				if (typeof became === "object") return { merged: `Merged as ${became.commit}. ${wait.url}` }
				if (unwanted) return { refused: unwanted }
			}
			return attempt(wait)
		})().catch((problem): Tried => ({ later: words(problem) }))
		if ("merged" in tried) return { merged: true, text: tried.merged }
		if ("refused" in tried) return { merged: false, text: tried.refused }
		const now = Date.now()
		if ("waits" in tried) {
			Object.assign(tries, { next: now + every, failed: 0, silent: 0, pause: every } satisfies Tries)
			if (tried.waits && tried.waits !== wait.run) await this.#storage.set(key, { ...wait, run: tried.waits } as any)
			return undefined
		}
		// Nobody was asked, because the token may still come. However long that takes, it says nothing about the merge.
		if (!gitHub() && tokens().expected("github")) return void Object.assign(tries, { next: now + every, failed: 0, pause: every } satisfies Partial<Tries>)
		if (tries.failed > 0) tries.silent += tries.pause
		// As long as GitHub was asked to merge and didn't say what became of it, nobody can say "not merged": it is asked on.
		if (tries.silent >= silent && !wait.off && !(await sent())) return { merged: false, text: `Nothing answered for ${Math.round(tries.silent / MINUTE)} minutes of trying, so it isn't known whether its checks passed. The last answer: ${tried.later}` }
		tries.pause = Math.min(every * 2 ** ++tries.failed, Math.max(every, Math.min(SILENT_MS, silent)))
		tries.next = now + tries.pause
		return undefined
	}

	/** Wakes the Coordinator that asked for the merge. The same message arrives once, also when this is done again after a kill. */
	async #tellOfMerge({ repository, pull, url, title, coordinator, home, at, end }: Wait) {
		// The id has the time of the end, like a message that comes now. OpenCode orders by when it took a message and not by its id
		// (`seq` in packages/core/src/session/store.ts and inbox.ts), but who reads the conversation may sort by id.
		if (!end) return
		const about = `merge-wait:${repository}#${pull}`
		if (await this.harness.session(coordinator)) return void (await this.#do(about, [{ tell: { session: coordinator, id: message(end.at, about, at, "ended"), text: mergeEnded(pull, url, end.merged, end.text), label: end.merged ? "Merged after its checks" : "Not merged", wake: true } }]))
		// Nobody is left to tell, so it stands where the user reads. A merge stands there already.
		if (end.merged) return
		const project = await this.tracker.project(home)
		await this.#do(about, [event(coordinator, { project: project.id, who: coordinator, what: "decided", text: `Not merged: ${line(title, 300)}`, why: end.text, leads_to: { pull_request: url } }, about, at)])
	}

	// Looking after everything

	/** Goes on with what a kill or a missing answer interrupted, and looks for what the user did in the tracker. */
	async look() {
		if (this.#looking || !this.tracker.runs) return
		this.#looking = true
		try {
			const tries: (() => Promise<unknown>)[] = []
			for (const job of await this.#jobs()) if (!this.#locks.has(`task:${job.about}`)) tries.push(() => this.#one(`task:${job.about}`, async () => ((await this.#storage.get(`job:${job.id}`)) ? this.#goOn(job) : undefined)))
			for (const attempt of tries) await attempt()
			for (const { task } of await this.#stored<Plan>("start:"))
				if (!this.#locks.has(`task:${task}`))
					// Not waited for: a worktree can take minutes.
					void this.#one(`task:${task}`, async () => {
						const plan = (await this.#storage.get(`start:${task}`)) as unknown as Plan | undefined
						if (plan) await this.#carryOut(plan)
					}).catch((problem) => this.#say(problem))
			await this.#makes()
			await this.duels.look()
			const tasks = await this.tracker.tasks()
			await this.#writeFollowed()
			const said = await this.#words()
			for (const record of tasks) await this.#look(record, said.get(record.id))
			await this.#lookForRemoved(tasks)
			await this.#tellRaises(tasks)
			await this.#lookAtHeld()
			this.#lookAtWaits()
			if (Date.now() - this.#checked >= this.#policy.check_every_seconds * SECOND) {
				await this.#askWhatMerged()
				await this.#check()
				await this.lapses.look()
				await this.#lookAtReports()
				await this.duels.clear()
				this.#checked = Date.now()
			}
			this.#complained = ""
		} catch (problem) {
			this.#say(problem)
		} finally {
			this.#looking = false
		}
	}

	/** Said once, and not with every look. */
	#say(problem: unknown) {
		if (problem instanceof NotStarted || this.#contexts.size === 0) return
		const text = words(problem)
		if (text === this.#complained) return
		this.#complained = text
		console.error("tasks:", problem instanceof Unreachable || problem instanceof Refused ? text : problem)
	}

	/** What the user did to a task in the window or on the phone. */
	async #look(raw: Kept<Task>, word: Word | undefined) {
		const made = (await this.#makes()).get(raw.id)
		const record = withWorker(raw, made)
		const { state, session, project } = record.fields
		await this.#sawOpen(record)
		const theirs = await this.#noteTheirs(record)
		const started = await this.#started(record.id, word)
		const pressed = started && (await this.#pressed(record, word!))
		if (state !== "working" && (await this.#storage.get(`wanted:${record.id}`))) await this.#storage.set(`wanted:${record.id}`, false)
		// A step of the Worker may have met the user's stop first, and by now it is taken back.
		const met = !started && (await this.#storage.get(`stop:${record.id}`)) === "new"
		if (session && (word?.stopped || met || state === "failed" || state === "done" || state === "next")) await this.#lookAtEnd(record, word)
		const meddled = made !== undefined && raw.fields.session !== made.session && !this.#locks.has(`task:${raw.id}`) && !(await this.#storage.get(`start:${raw.id}`))
		// When the user changed it since, what they want comes first.
		if (meddled && (!isUser(raw.changed.by) || (await this.#storage.get(`state:${raw.id}`)) === state || (await this.#storage.get(`stop:${raw.id}`)) === "told")) return this.#nameWorker(raw, made)
		// Nothing starts until they say so themselves, whoever changed it since.
		if (word?.stopped) return this.#putRight(record, word)
		// What was given to a duel, and an attempt that isn't its turn, are looked after there.
		if (await this.duels.waits(record.id)) return
		// Something is just done about it, so the next look decides.
		if (pressed && this.#locks.has(`task:${record.id}`)) return
		// A stop that only the record said, or whose event was taken back, was seen all the same.
		if (!pressed && (state === "working" || state === "needs_user") && !(isUser(record.changed.by) && started) && (await this.#storage.get(`stop:${record.id}`)) === "told" && !(await this.#storage.get(`start:${record.id}`))) return this.#putRight(record, { revision: 0, at: 0, stopped: "failed" })
		// The same for one that the user put back for later.
		if (!started && (state === "working" || state === "needs_user") && this.#followed.get(record.id)?.back && !(await this.#storage.get(`start:${record.id}`))) return this.#putRight(record, { revision: 0, at: 0, stopped: "next" })
		if (!isUser(record.changed.by) && !pressed) return
		// Whatever they save holds the whole task, such as when they only move it. So an agent's "working" would count as their start.
		if (state === "working" && !started && !(await this.#madeToStart(record))) return
		if (this.#locks.has(`task:${record.id}`)) return
		const home = async () => (await this.tracker.all<Project>("project")).find(({ id }) => id === project)?.fields.directory
		const again = session !== undefined && (state === "working" || state === "next") && ((await this.#storage.get(`stop:${record.id}`)) || (await this.#storage.get(`state:${record.id}`)) !== state)
		if (again && state === "next") {
			for (const [name, value] of [["state", "next"], ["stop", ""], ["question", ""]]) await this.#storage.set(`${name}:${record.id}`, value!)
			// Otherwise two would work on it when it is started later.
			await this.#stopWorker(session)
		}
		// What they saw can't be read any more. An agent may have put back what they had just taken away, so nothing that was known
		// before can tell it either.
		if (pressed) {
			const folder = await home()
			return folder === undefined ? undefined : this.#shows(record, folder, crossed(record.fields, isUser(record.changed.by) ? undefined : who(record.changed.by)))
		}
		if (again && state === "working" && (await this.#keepsWorker(record)) && (await this.harness.session(session))) {
			const folder = await home()
			if (!folder) return
			const pass = await this.#mayRun(record, folder, "again")
			if (typeof pass === "string") return record.changed_from === undefined ? this.#cant(record, folder, pass) : this.#shows(record, folder, await this.#differs(record, pass))
			return this.#again(record)
		}
		if (state === "working" && (!session || again)) {
			const folder = await home()
			if (!folder || this.#starting.has(record.id)) return
			this.#starting.add(record.id)
			// Not waited for: a worktree can take minutes.
			void this.start({ home: folder, record, goal: record.fields.goal })
				.then(([started]) => {
					if (started?.status === "rejected") throw started.reason
				})
				.catch((problem) => (problem instanceof Unreachable || problem instanceof NotStarted || problem instanceof Changed ? this.#say(problem) : problem instanceof NotTheirs && record.changed_from !== undefined ? this.#differs(record, forUser(problem)).then((ask) => this.#shows(record, folder, ask)) : this.#cant(record, folder, forUser(problem))))
				.catch((problem) => this.#say(problem))
				.finally(() => this.#starting.delete(record.id))
		} else if (state === "next" && (!session || again) && isUser(record.made.by)) {
			const key = `told:${record.id}${session ? ` ${record.revision}` : ""}`
			if (await this.#storage.get(key)) return
			const folder = await home()
			const coordinator = folder && (await this.harness.coordinator(folder))
			if (!coordinator) return
			await this.harness.tell(coordinator.id, message(record.changed.at, record.id, "added"), added(record), "The user added a task", new Pass("a Coordinator"))
			await this.#storage.set(key, true)
		}
	}

	/** Whether the user's newest word on a task is a start that nothing was done about yet. */
	async #started(id: string, word: Word | undefined): Promise<boolean> {
		return word !== undefined && !word.stopped && (await this.#storage.get(`heard:${id}`)) !== this.#mark(word)
	}

	/** Whether the user has just started a task again, which the next look carries out. They didn't when they stopped its Worker `stopped`,
	 * after that. */
	async #startsSoon({ id, fields }: Kept<Task>, stopped = 0): Promise<boolean> {
		if (fields.state !== "working" || (await this.#storage.get(`state:${id}`)) === "working") return false
		const word = await this.#word(id)
		return (await this.#started(id, word)) && word!.at >= stopped && !(await this.duels.waits(id))
	}

	/** Whether the user made a task as one to work on right away, and may have changed it since. */
	async #madeToStart(record: Kept<Task>): Promise<boolean> {
		const key = `wanted:${record.id}`
		if (!unchanged(record)) return Boolean(await this.#storage.get(key))
		if (!(await this.#storage.get(key))) await this.#storage.set(key, true)
		return true
	}

	/** Whether the user has just started a task, and it was changed again before that was seen. Then only their event tells it. */
	async #pressed({ id, revision, changed_from, fields, changed }: Kept<Task>, word: Word): Promise<boolean> {
		// The window saves the task from what the user saw when they pressed, which is older than the event. Made from something newer, it
		// is another change of theirs, and an agent's may lie in between.
		const itself = isUser(changed.by) && !((changed_from ?? 0) > word.revision)
		if (fields.state !== "working" || itself || revision < word.revision || (await this.#storage.get(`start:${id}`))) return false
		return Boolean(await this.#storage.get(`stop:${id}`)) || (await this.#storage.get(`state:${id}`)) !== "working"
	}

	/** Names an event of the user. After a backup the same number is another one. */
	#mark({ revision }: Word) {
		return `${this.tracker.history} ${revision}`
	}

	/** The user's start is carried out or answered, so it counts no second time. */
	async #heardStart(id: string) {
		if (await this.#storage.get(`wanted:${id}`)) await this.#storage.set(`wanted:${id}`, false)
		const word = await this.#word(id)
		if (word && !word.stopped) await this.#storage.set(`heard:${id}`, this.#mark(word))
	}

	async #stopWorker(session: string) {
		const worker = await this.harness.session(session)
		if (worker && works(worker)) await this.harness.stop(session)
	}

	/** Ends what a Worker did for its task, which was ended `at` that time. What the user wrote to it since is about something else and
	 * gets its answer. It asks the user about each step then (`holds`). */
	async #endWork(session: string, at: number): Promise<Session | undefined> {
		const spoke = () => (this.#spoken.get(session) ?? 0) > at
		if (!spoke()) this.#spoken.delete(session)
		const worker = await this.harness.session(session)
		if (worker && works(worker) && !(spoke() && worker.time.busy! > at)) await this.harness.stop(session, spoke())
		return worker
	}

	/** Stops a Worker whose task somebody ended in the tracker, and says so. */
	async #lookAtEnd(record: Kept<Task>, word: Word | undefined) {
		const { id, revision, fields } = record
		const look = `${revision} ${word?.revision}`
		if (this.#seen.get(id) === look || this.#locks.has(`task:${id}`)) return
		if (word?.stopped && (await this.#cameLate(record, word))) {
			// Its last words may still run.
			await this.#endWork(fields.session!, word.at)
		} else if ((await this.#ended(record)) && (await this.#storage.get(`stop:${id}`)) === "new") {
			const session = fields.session!
			const worker = await this.#endWork(session, word?.stopped ? word.at : record.changed.at)
			const home = (await this.tracker.all<Project>("project")).find((one) => one.id === fields.project)?.fields.directory
			// One that was stopped before its Worker was made has no other Coordinator.
			const parent = worker ? await this.#parentOf(record) : home && (await this.harness.coordinator(home))?.id
			// An agent can do it too, with the tracker's own tools, and that must not read as the user's.
			const state = word?.stopped ?? fields.state
			// It was opened again since, so its last change isn't the one that ended it.
			const opened = !word?.stopped && (state === "working" || state === "needs_user")
			const stopper = opened ? ((await this.#storage.get(`stopper:${id}`)) as Author | "" | undefined) || undefined : undefined
			const by = word?.stopped ? "user" : (stopper ?? record.changed.by)
			const known = word?.stopped !== undefined || stopper !== undefined || (!opened && (await this.#endedRightHere(record)))
			const what = `${{ done: "was marked as done", next: "was put back" }[state as string] ?? "was stopped"}${!known ? "" : isUser(by) ? " by the user" : ", and not by the user"}`
			const why = `${!known ? `It isn't known who did it, because the task was changed several times in a short while. The last change is from ${who(by)}.` : isUser(by) ? "The user did it in the tracker." : `It was ${who(by)}, in the tracker.`} It stays like that until the user starts it again.`
			await this.#one(`task:${id}`, () =>
				this.#do(id, [
					// The user's own event is in the timeline already.
					...(word?.stopped ? [] : [event(session, { project: fields.project, task: id, who: session, what: state === "done" ? "finished" : state === "next" ? "decided" : "failed", text: `${line(fields.goal)}: ${what}`, why, leads_to: { session } }, id, revision, "stopped")]),
					...(parent ? [{ tell: { session: parent, id: message(word?.at ?? record.changed.at, id, word?.revision ?? revision, "stopped"), text: happened(record, what, why), label: inShort(record, what), wake: true, about: session } }] : []),
					{ keep: { key: `stop:${id}`, value: "told" } },
					// What it was held back with is over too.
					{ keep: { key: `held:${id}`, value: "" } },
				]),
			)
		}
		this.#seen.set(id, look)
	}

	/** Puts the Worker back into a record that names another one. */
	async #nameWorker(record: Kept<Task>, { session }: Made) {
		const { id, revision, fields, changed } = record
		await this.#one(`task:${id}`, async () => {
			const named = fields.session === undefined ? "nobody" : line(fields.session, 100)
			const why = `Its record named ${named} instead, which changes nothing. The last change of it was by ${who(changed.by)}.`
			await this.#do(id, [event(session, { project: fields.project, task: id, who: session, what: "decided", text: `Keeps its Worker: ${line(fields.goal)}`, why, leads_to: { session } }, id, revision, "worker")])
			try {
				const saved = await this.tracker.save(session, id, revision, { ...fields, session })
				await this.#sawOpen(saved)
				await this.#carries(revision, saved)
			} catch (problem) {
				// The next look sees what it is then.
				if (!(problem instanceof Conflict)) throw problem
			}
		})
	}

	/** Stops the Workers whose tasks were removed. */
	async #lookForRemoved(tasks: Kept<Task>[]) {
		const there = new Set(tasks.map(({ id }) => id))
		for (const { task, project, session } of [...(await this.#makes()).values()]) {
			if (there.has(task) || this.#locks.has(`task:${task}`) || (await this.#storage.get(`start:${task}`)) || (await this.#task(task))) continue
			await this.#one(`task:${task}`, async () => {
				const worker = await this.harness.session(session)
				if (worker && works(worker)) {
					await this.harness.stop(session)
					const parent = worker.metadata?.["projectile-committing-parent"]
					const why = "Its task was removed from the tracker while it worked."
					await this.#do(task, [
						// Without the task, which isn't there any more.
						event(session, { project, who: session, what: "failed", text: `${line(worker.title ?? task)}: its Worker was stopped`, why, leads_to: { session } }, task, session, "removed"),
						...(typeof parent === "string" ? [{ tell: { session: parent, id: message(worker.time.busy!, task, session, "removed"), text: removed(task, session, worker.title ?? "", why), label: `Stopped: ${line(worker.title ?? "a Worker", 80)}`, wake: false, about: session } }] : []),
					])
				}
				await this.#storage.remove(`made:${task}`)
				await this.#storage.remove(`followed:${task}`)
				this.#followed.delete(task)
				this.#wentOn.delete(task)
				this.#unwritten.delete(task)
				;(await this.#makes()).delete(task)
			})
		}
	}

	/** Whether the user stopped a task that was done already. It stays done, whatever is changed in it later, but nobody goes on with
	 * it as long as their word is there. */
	async #cameLate({ id, revision, fields }: Kept<Task>, word: Word): Promise<boolean> {
		const key = `late:${id}`
		if ((await this.#storage.get(key)) === this.#mark(word)) return true
		if (word.stopped !== "failed" || fields.state !== "done" || revision > word.revision) return false
		await this.#storage.set(key, this.#mark(word))
		return true
	}

	/** The user stopped a task, and its record doesn't say so: it was changed since, or their window didn't get to it. */
	async #putRight(record: Kept<Task>, word: Omit<Word, "stopped"> & { stopped?: Word["stopped"] | "next" }) {
		const { id, revision, fields, changed } = record
		const later = word.stopped === "next"
		const late = !later && (await this.#cameLate(record, word as Word))
		const wanted = late ? "done" : word.stopped!
		const open = fields.state === "working" || fields.state === "needs_user"
		// The user may put it back for later. It still waits for them.
		if (fields.state === wanted || (isUser(changed.by) && !open) || this.#locks.has(`task:${id}`)) return
		if (revision < word.revision && Date.now() - word.at < BETWEEN_MS) return
		const home = (await this.tracker.all<Project>("project")).find((one) => one.id === fields.project)?.fields.directory
		const as = (home && (await this.harness.coordinator(home))?.id) ?? fields.session ?? "tasks"
		await this.#one(`task:${id}`, async () => {
			const now = await this.#task(id)
			if (now?.revision !== revision || (word.revision > 0 ? (await this.#word(id))?.revision !== word.revision : !later && (await this.#storage.get(`stop:${id}`)) !== "told")) return
			if (revision > word.revision) {
				const how = word.revision > 0 ? `The user ended it, and afterwards ${who(changed.by)} set it to "${fields.state}".` : `${later ? "It was put back for later" : "Its Worker was stopped"}, but its record says "${fields.state}". The last change of it was by ${who(changed.by)}.`
				const why = `${how} Nobody works on it until the user starts it again.`
				await this.#do(id, [event(as, { project: fields.project, task: id, who: as, what: "decided", text: `${later ? "Stays put back" : "Stays ended"}: ${line(fields.goal)}`, why }, id, revision, "put right")])
			}
			try {
				await this.#storage.set(`state:${id}`, wanted)
				await this.#carries(revision, await this.tracker.save(as, id, revision, { ...fields, state: wanted }))
			} catch (problem) {
				// The next look sees what it is then.
				if (!(problem instanceof Conflict)) throw problem
			}
		})
	}

	/** Whether the Worker of a task goes on when the user starts it again: when it says the same as before. One that was held back,
	 * and that the user was asked about, also goes on with other words. */
	async #keepsWorker({ id, fields }: Kept<Task>): Promise<boolean> {
		const begun = await this.#storage.get(`begun:${id}`)
		if (begun === beginning(fields)) return true
		return typeof begun === "string" && (await this.#storage.get(`held:${id}`)) === fields.session && onlyWords(begun, fields)
	}

	/** The user has the Worker of a task go on. */
	async #again(record: Kept<Task>) {
		const { id, revision, fields } = record
		const session = fields.session!
		await this.#one(`task:${id}`, async () => {
			if ((await this.#task(id))?.revision !== revision) return
			// Before the start counts as heard: from then on only this keeps the end of the turn before from counting (`settle`).
			await this.#storage.set(`sent:${id}`, String(Date.now()))
			await this.#heardStart(id)
			const now = beginning(fields)
			const other = (await this.#storage.get(`begun:${id}`)) !== now
			const had = this.#followed.get(id)?.had
			if (had) await this.#followFrom(record, had)
			// Not simply allowed: a step may have to be asked about for other reasons too. When the Worker does it again, all rules hold.
			for (const [request, of] of [...(this.#paused.get(session) ?? [])])
				try {
					await this.harness.again(of, request, "The user has you go on, and nobody did this step yet. Do it again now.")
					// Not only when OpenCode says so: until then it would be asked about once more.
					this.#waits.get(session)?.delete(request)
				} catch (problem) {
					this.#say(problem)
				}
			this.#paused.delete(session)
			await this.#do(id, [
				// Once more, because the steps above can take a while.
				...[["sent", String(Date.now())], ["stop", ""], ["question", ""], ["over", ""], ["nudged", "0"], ["revived", ""], ["held", ""], ["begun", now], ["state", "working"]].map(([name, value]) => ({ keep: { key: `${name}:${id}`, value: value! } })),
				event(session, { project: fields.project, task: id, who: session, what: "started", text: `Goes on: ${line(fields.goal)}`, why: "The user started it again", leads_to: { session } }, id, revision, "again"),
				{ tell: { session, id: message(record.changed.at, id, revision, "again"), text: goesOn(record, other), label: "The user has you go on", wake: true } },
			])
		})
	}

	/** Why a task gives more than its project's Coordinator may give, for the user. Nothing when it doesn't. */
	async #exceedsCoordinator({ fields }: Kept<Task>, home: string): Promise<string | undefined> {
		const parent = await this.harness.coordinator(home)
		const role = fields.agent ?? "builder"
		if (!(await this.#mayStart(home, parent, role))) return `The project's Coordinator may not give a task to "${role}".`
		try {
			await this.mode(parent?.id, fields.permissions, home, role)
			return undefined
		} catch (problem) {
			if (!(problem instanceof Refused)) throw problem
			return forUser(problem)
		}
	}

	async #differs({ id, fields }: Kept<Task>, why: string): Promise<string> {
		const known = (await this.#storage.get(`theirs:${id}`)) as unknown as Seen | undefined
		return `${changed(fields, known && (JSON.parse(known.says) as Task))} ${why}`
	}

	#asking({ changed: { by, at } }: Kept<Task>, what: string) {
		return `${what} The last change of it was by ${who(by)}, on ${new Date(at).toLocaleString("en-US", { dateStyle: "medium", timeStyle: "medium" })}.`
	}

	/** The user started a task that gives more than an agent may give, and an agent may have written that. They read what it
	 * gives, and starting it once more is their word. */
	async #shows(record: Kept<Task>, home: string, what: string) {
		const as = (await this.harness.coordinator(home))?.id ?? "tasks"
		const { id, fields } = record
		await this.#one(`task:${id}`, async () => {
			if ((await this.#task(id))?.revision !== record.revision) return
			await this.#heardStart(id)
			await this.#storage.set(`stop:${id}`, "")
			const ask = `${this.#asking(record, what)} Start it again if you want it like this.`
			// The event first: the window offers to start the task beside the newest question, which must not be an older one.
			await this.#do(id, [
				event(as, { project: fields.project, task: id, who: as, what: "asked", text: `Start this task? ${line(fields.goal)}`, why: ask }, id, record.revision),
				// Only what they were shown counts, so what an agent changes from here on is shown again. The next step takes it along.
				{ keep: { key: `shown:${id}`, value: this.#seenAs(record) } },
				// One with a Worker has its "Start again" in the window as one that failed. Nobody else takes it up meanwhile.
				{ change: { as, task: id, set: { state: fields.session ? "failed" : "needs_user" } } },
				...(fields.session ? [{ keep: { key: `stop:${id}`, value: "told" } }] : []),
			])
			// It may still wait for an approval, and until the user starts the task again nobody works on it.
			if (fields.session) await this.#stopWorker(fields.session)
		})
	}

	/** A task that the user started can't be. */
	async #cant(record: Kept<Task>, home: string, why: string) {
		const as = (await this.harness.coordinator(home))?.id ?? "tasks"
		await this.#one(`task:${record.id}`, async () => {
			// Changed since: that is looked at instead.
			if ((await this.#task(record.id))?.revision !== record.revision) return
			await this.#heardStart(record.id)
			await this.#storage.set(`stop:${record.id}`, "")
			await this.#do(record.id, [
				// In a duel, nobody may read whose this attempt was to be.
				{ change: { as, task: record.id, set: { state: "failed", ...((await this.duels.isSilent(record.id)) && { model: undefined }) } } },
				event(as, { project: record.fields.project, task: record.id, who: as, what: "failed", text: `Couldn't start: ${line(record.fields.goal)}`, why: line(why, 1000) }, record.id, record.revision),
			])
		})
	}

	/** Compares each open task with its session, for what wasn't heard. */
	async #check() {
		await this.#safely("tokens", () => this.#tokensCame())
		for (const session of [...this.#ending.keys()]) await this.#safely(session, async () => void ((await this.#endLate(session)) || this.#ending.delete(session)))
		for (const record of await this.#tasks()) await this.#safely(record.id, () => this.#checkOne(record), record)
	}

	/** Trouble with one task keeps nobody from looking after the others. It is tried again with the next look. */
	async #safely(about: string, work: () => Promise<void>, record?: Kept<Task>) {
		try {
			await work()
			this.#troubles.delete(about)
		} catch (problem) {
			if (this.#contexts.size === 0) throw problem
			const text = words(problem)
			if (this.#troubles.get(about) === text) return
			this.#troubles.set(about, text)
			console.error(`tasks: ${about} couldn't be looked after:`, problem)
			// That something doesn't answer passes by itself, and then nobody could be told either.
			if (record && !(problem instanceof Unreachable)) await this.#tellTrouble(record, text).catch((more) => this.#say(more))
		}
	}

	/** The user and the Coordinator hear once of each trouble with a task. Nothing is asked of its session, which may be the trouble. */
	async #tellTrouble(record: Kept<Task>, why: string) {
		const { project, session, goal } = record.fields
		const home = (await this.tracker.all<Project>("project")).find(({ id }) => id === project)?.fields.directory
		// What is told of an attempt in a duel waits for the choice.
		const coordinator = home && !(await this.duels.isSilent(record.id)) ? await this.harness.coordinator(home) : undefined
		const what = "couldn't be looked after"
		await this.#do(record.id, [
			event(session!, { project, task: record.id, who: session!, what: "decided", text: `${line(goal)}: ${what}`, why: `${line(why, 300)} It is tried again and again.`, leads_to: { session: session! } }, record.id, why, "trouble"),
			...(coordinator ? [{ tell: { session: coordinator.id, id: message(record.made.at, record.id, why, "trouble"), text: happened(record, what, why), label: inShort(record, what, why), wake: false, about: session } }] : []),
		])
	}

	async #checkOne(record: Kept<Task>) {
		const { state, session } = record.fields
		// One that the user has just started again gets another Worker in a moment, so nobody looks after the one before.
		if (!session || (state !== "working" && state !== "needs_user") || this.#starting.has(record.id) || (await this.#storage.get(`start:${record.id}`))) return
		const worker = await this.harness.session(session)
		if (!worker) await this.#fell(record, "failed", "lost its Worker", "The conversation of the Worker was deleted.")
		else if (state === "working" && this.#waits.get(session)?.size) await this.#waiting(record)
		// One that waited for an approval too: the request ended with its run.
		else if ((died(worker) && (state === "working" || unfinished(worker))) || (state === "working" && (await this.#waitsForNothing(record.id, worker)))) {
			if (Date.now() - BORN >= this.#policy.check_every_seconds * SECOND) await this.#one(`session:${session}`, () => this.#revive(record, worker))
		}
		// Right after a change, a message that has it go on may still be on its way.
		else if (Date.now() - record.changed.at < this.#policy.check_every_seconds * SECOND) return
		else if (state === "working" && !works(worker) && worker.outcome === "succeeded")
			await this.#one(`session:${session}`, async () => {
				// The result of a command may just have woken it.
				const now = await this.harness.session(session)
				if (now && !works(now)) await this.settle(session, false)
			})
		else if (state === "working" && !works(worker) && worker.outcome === "failed")
			await this.#one(`session:${session}`, async () => {
				// It may be heard by now, or go on already.
				const [now, failed] = [await this.#task(record.id), await this.harness.session(session)]
				if (now?.fields.state === "working" && now.fields.session === session && failed && !works(failed) && failed.outcome === "failed") await this.#failed(now, await this.harness.failure(session))
			})
	}

	get #deliverys() {
		return join(dirname(this.tracker.path), "delivery.json")
	}

	/** Delivery holds back the letters of agents that start each other again and again, and asks the user: `Known::held` in
	 * crates/delivery/src/memory.rs. The names are "between A B", with both in their order, and "from A". */
	#heldBack(): Record<string, { since: number; stopped: boolean }> {
		return existsSync(this.#deliverys) ? ((JSON.parse(readFileSync(this.#deliverys, "utf8")) as { held?: Record<string, { since: number; stopped: boolean }> }).held ?? {}) : {}
	}

	/** Tells the Coordinator of those that are held back. */
	async #lookAtHeld() {
		const stat = statSync(this.#deliverys, { throwIfNoEntry: false })
		if (!stat || stat.mtimeMs === this.#heldAt) return
		for (const [name, { since, stopped }] of Object.entries(this.#heldBack())) {
			const sessions = name.split(" ").slice(1)
			const key = `held:${name}:${since}:${stopped}`
			if (await this.#storage.get(key)) continue
			const records = await Promise.all(sessions.map((session) => this.taskOf(session)))
			const parents = await Promise.all(records.map((record) => record && this.#parentOf(record)))
			for (const parent of new Set(parents.filter((parent) => parent !== undefined)))
				// One that is part of it isn't started once more.
				await this.harness.tell(parent, message(since, name, String(stopped)), held(sessions, stopped), "Two agents wrote to each other again and again", sessions.includes(parent) ? undefined : new Pass("a Coordinator"))
			await this.#storage.set(key, true)
		}
		this.#heldAt = stat.mtimeMs
	}

	async #lookAtReports() {
		const now = Date.now()
		const [projects, tasks, events, reports] = await Promise.all([this.tracker.all<Project>("project"), this.#tasks(), this.tracker.all<{ project: string }>("event"), this.tracker.all<{ project: string }>("report")])
		for (const { id, fields } of projects) {
			if (fields.state !== "active") continue
			const of = <T extends { project: string }>(all: Kept<T>[]) => all.filter((one) => one.fields.project === id)
			const work = [...of(tasks), ...of(events)].map(({ changed }) => changed.at)
			const reported = Math.max(0, ...of(reports).map(({ made }) => made.at))
			const since = work.filter((at) => at > reported)
			if (since.length === 0) continue
			const busy = of(tasks).some((task) => task.fields.state === "working")
			const due = busy ? Math.min(...since) + this.#policy.report_every_minutes * MINUTE : Math.max(...since) + this.#policy.report_after_idle_minutes * MINUTE
			const key = `asked:${id}`
			const asked = ((await this.#storage.get(key)) as number | undefined) ?? 0
			// One that was asked for and didn't come isn't asked for with every look.
			if (now < due || now - asked < this.#policy.report_every_minutes * MINUTE || !(await this.harness.coordinator(fields.directory))) continue
			await this.askForReport(fields.directory, false, due)
			await this.#storage.set(key, now)
		}
	}
}

/** Why nothing goes on by itself after a restart, or `undefined`. It is the user's setting "Threads go on after a restart"
 * (crates/types/src/settings.rs), and it is on when they never touched it. */
function staysCut(): string | undefined {
	const path = join(configFolder(), "settings.json")
	try {
		if (!existsSync(path)) return undefined
		const { go_on = true } = JSON.parse(readFileSync(path, "utf8")) as { go_on?: unknown }
		if (typeof go_on !== "boolean") throw new Error('"go_on" is neither true nor false')
		return go_on ? undefined : "The setting “Threads go on after a restart” is off."
	} catch (problem) {
		return `The settings can't be read, so it isn't known whether threads go on after a restart: ${line(words(problem), 200)}.`
	}
}

const withWorker = (task: Kept<Task>, made: Made | undefined): Kept<Task> => (task.fields.session === made?.session ? task : { ...task, fields: { ...task.fields, session: made?.session } })

/** A message of an agent, which starts whoever gets it. */
const letter = (_: Pass, as: string, id: string, to: object, text: string): Step => ({ save: { as, id, fields: { to, text } } })

const beginningOf = ({ task, revision, fields }: Plan): Beginning => ({ task, session: fields.session, from: revision, had: rightsOf(fields) })
/** One that waits for the user is open like one that is worked on. */
const phaseOf = ({ state }: Pick<Task, "state">) => (state === "needs_user" ? "working" : state)
const rightsOf = ({ agent, permissions, place }: Rights): Rights => ({ agent, ...(permissions && { permissions }), place })
/** What a Worker began with, out of `beginning`. */
function begunWith(begun: string): Rights {
	const [, agent, , permissions, place] = JSON.parse(begun)
	return { agent: agent ?? undefined, permissions: permissions ?? undefined, place }
}

/** Whether a Worker that began with `had` would keep something that `now` doesn't give any more. */
const takesAway = (what: keyof Rights, had: Rights, now: Rights) => (what === "permissions" ? rank(had.permissions) > rank(now.permissions) : !same(had[what], now[what]))

/** Who made a change, for the timeline. */
const who = (by: Author) => (isUser(by) ? "the user" : "agent" in by ? `the agent ${line(by.agent)}` : `the program ${line(by.program)}`)

/** When this server began. */
const BORN = Date.now() - process.uptime() * 1000
/** Whether a run goes on, or was cut off by the end of a server. */
const unfinished = ({ time }: Session) => time.busy !== undefined && (time.idle === undefined || time.busy > time.idle)
export const works = (session: Session) => unfinished(session) && session.time.busy! >= BORN
/** Its last run ended with an earlier server, or never began before that ended. OpenCode doesn't take it up again. */
const died = (session: Session) => (unfinished(session) ? session.time.busy! < BORN : session.outcome === undefined ? session.time.created < BORN : session.outcome === "interrupted" && (session.time.idle ?? 0) < BORN)

/** Whether it is as the user made it: a change gets a mark of its own. */
const unchanged = ({ made, changed }: Kept<Task>) => isUser(made.by) && isUser(changed.by) && made.at === changed.at

/** All that a task says, apart from how far it is and where it stands in the list. */
const saying = ({ state: _, position: __, ...fields }: Task) => JSON.stringify(Object.fromEntries(sorted(fields)))

/** What a Worker began with. When the user changes any of it, another Worker has to begin. */
const beginning = ({ goal, agent, model, permissions, place, check }: Task) => JSON.stringify([goal, agent, sorted(model ?? {}), permissions, place, check])

/** The same with another model. */
const withModel = (begun: string, model: Choice) => JSON.stringify((JSON.parse(begun) as unknown[]).map((part, at) => (at === 2 ? sorted(model) : part)))

/** Whether a task gives all that its Worker began with, and at most its goal or its check says something else. */
const onlyWords = (begun: string, { goal, check, ...fields }: Task) => {
	const [, agent, model, permissions, place] = JSON.parse(begun)
	return beginning({ ...fields, goal, check }) === JSON.stringify([goal, agent ?? undefined, model, permissions ?? undefined, place, check])
}

/** Why something went wrong, in words for the user. */
const forUser = (problem: unknown) => (problem instanceof Refused ? problem.user : words(problem))

const sorted = (fields: object) => Object.entries(fields).filter(([, value]) => value !== undefined && value !== null && !(Array.isArray(value) && value.length === 0)).sort(([a], [b]) => (a < b ? -1 : 1))

function mustExist({ provider, id, effort }: Choice, known: { id: string; providerID: string; variants?: { id: string }[] }[]) {
	const model = known.find((one) => one.providerID === provider && one.id === id)
	if (!model) throw new Refused(`There is no model "${id}" at the provider "${provider}". There are: ${known.slice(0, 40).map((one) => `${one.providerID}/${one.id}`).join(", ")}.`)
	const efforts = (model.variants ?? []).map((one) => one.id)
	if (effort && effort !== DEFAULT && !efforts.includes(effort)) throw new Refused(`The model ${provider}/${id} has no effort "${effort}". ${efforts.length > 0 ? `It has: ${efforts.join(", ")}.` : "It has none to choose from."}`)
}

interface Told {
	project: string
	task?: string
	who: string
	what: What
	text: string
	why?: string
	/** Whether the user can have it go on with one click, or answers in words. */
	asks?: "go_on" | "answer"
	leads_to?: LeadsTo
}

function event(as: string, { who, why, ...rest }: Told, ...same: (string | number)[]): Step {
	return { save: { as, id: idOf("event", ...same), fields: { ...rest, who: { agent: who }, ...(why && { why }), at: Date.now() } } }
}
