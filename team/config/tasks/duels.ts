// Duels: one task goes to several models at once, and the user picks what is best without knowing whose it is (docs/plan.md,
// "Duel"). The window writes the duel and a task for each attempt, all of them the user's own records, and the plugin starts
// only those. How each attempt goes is followed like any other task (manager.ts). Here is what is different until the choice:
// nobody hears whose an attempt is or how long it took, and the attempts don't find each other.

import { existsSync, readFileSync, realpathSync } from "node:fs"
import { dirname, join, resolve } from "node:path"
import { PLENTY } from "../setups/run.ts"
import { alone, patient } from "../setups/turns.ts"
import { ALONE, refusesCommand } from "./alone.ts"
import type { Choice, Harness, Session } from "./harness.ts"
import { hide } from "./names.ts"
import type { Policy } from "./policy.ts"
import { Conflict, idOf, isUser, type Kept, Refused, type Task, type Tracker, Unreachable } from "./tracker.ts"
import { FROM, line, quoted } from "./words.ts"

/** The session of an attempt begins like this, so that the window hides whose it is before it has heard of anything else
 * (crates/types/src/blind.rs). */
export const SESSION = "ses_duel"
const LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
const DAY = 86_400_000
/** Who made what this program says itself. No conversation has this id. */
const PROGRAM = "tasks"
const QUIET = "It stopped answering."
/** How the manager says that a limit is used up. */
export const LIMIT = "waits, because a limit is used up"
/** So much of what an attempt says comes into the timeline. */
const MOST = 6000
const GIT_MS = 60_000
/** For one that waits until the worktrees of others are made or gone. */
const TURN_MS = 15 * 60_000
/** So much time counts between two looks at most. The rest is a computer that slept, and nothing could come from an attempt. */
const LOOK_MS = 60_000
/** The longest time that OpenCode lets a command run (`CODEMODE_MAX_TIMEOUT_MS` in its tool/plugin/shell.ts). */
const COMMAND_MS = 2 * 60 * 60_000
/** So long an attempt that was chosen may go on with what it was doing. */
const TALKS_MS = 60_000
/** So long the window may take to write all of a duel down. */
const WRITTEN_MS = 60_000

export interface Duel {
	project: string
	task: string
	/** In the order of their letters. */
	attempts: string[]
	kind_of_work: string
	choice?: "tie" | "none" | { winner: string }
}

/** What this plugin keeps of a duel. The tracker says nothing about the models until the choice, because every agent can read
 * it there. */
export interface Known {
	id: string
	task: string
	attempts: string[]
	models: Record<string, Choice>
	/** Every name of theirs, to hide it. */
	names: string[]
	/** The commit that all begin with. */
	base?: string
	/** `runs`, then `waits` for the user, and `over` once everything after the choice is done. */
	stage: "runs" | "waits" | "chosen" | "over"
	/** What the user was told last about attempts that need them. */
	asked?: string
	winner?: string
	/** The user took it back before a choice. */
	back?: true
}

/** What an attempt said last, until all are through. */
interface Said {
	what: string
	text: string
	why?: string
}

/** The worktree of an attempt that didn't win. */
interface Loser {
	task: string
	duel: string
	at: number
	/** When it is looked at. */
	due: number
	/** Why it is still there, as the user was told. */
	kept?: string
}

interface Storage {
	get(key: string): Promise<unknown>
	set(key: string, value: any): Promise<unknown>
	remove(key: string): Promise<unknown>
}

/** What a duel needs of the manager. */
export interface Around {
	readonly tracker: Tracker
	readonly harness: Harness
	readonly policy: Policy
	readonly storage: Storage
	/** The tasks, each with the Worker that was made for it. */
	tasks(): Promise<Kept<Task>[]>
	task(id: string): Promise<Kept<Task> | undefined>
	stored<T>(prefix: string): Promise<T[]>
	/** Nobody else changes the task meanwhile. */
	one<T>(task: string, work: () => Promise<T>): Promise<T>
	/** Writes the steps down, then does them. */
	do(about: string, steps: any[]): Promise<boolean>
	/** What a Worker began with (`begun:` in the storage), as if its task had named `model`. */
	withModel(begun: string, model: Choice): string
	/** Whether the user ended the task or put it back, whatever an agent wrote into it since. */
	endedByUser(task: Kept<Task>): Promise<boolean>
	works(session: Session): boolean
	/** Whether something that the session started still runs in the background. */
	runsBehind(session: string): boolean
	message(at: number, ...words: (string | number)[]): string
	home(project: string): Promise<string | undefined>
}

/** The branch that an attempt has for itself, from before it begins. Otherwise two would make one with the same name, and the
 * second would take the first one's commits away. It says nothing about the model or the letter. */
export const branchOf = (session: string) => `duel-${session.replace(SESSION, "").slice(0, 12)}`

export const isAttempt = (session: string) => session.startsWith(SESSION)

export class Duels {
	#known: Map<string, Known> | undefined
	/** What went wrong with a duel the last time, so that it is said once. */
	readonly #troubles = new Map<string, string>()
	/** How long nothing came from an attempt that works, by its session. */
	readonly #quiet = new Map<string, { last: string; looked: number; quiet: number }>()
	/** The attempts at a limit that the user was told of, each with the revision of its task. */
	readonly #limits = new Set<string>()
	/** The tools that attempts and their subagents run right now, by the attempt's session. */
	readonly #running = new Map<string, Set<string>>()

	constructor(readonly around: Around) {}

	async #all(): Promise<Map<string, Known>> {
		return (this.#known ??= new Map((await this.around.stored<Known>("duel:")).map((one) => [one.id, one])))
	}

	async #keep(known: Known) {
		await this.around.storage.set(`duel:${known.id}`, known)
		;(await this.#all()).set(known.id, known)
	}

	/** The duel that the task is an attempt in, once it began. */
	async of(task: string): Promise<{ duel: Known; letter: string } | undefined> {
		for (const duel of (await this.#all()).values()) {
			const at = duel.attempts.indexOf(task)
			if (at >= 0) return { duel, letter: LETTERS[at]! }
		}
		return undefined
	}

	/** The same, as long as the user hasn't chosen. After that the winner is a task like any other. */
	async open(task: string) {
		const found = await this.of(task)
		return found && !isChosen(found.duel) ? found : undefined
	}

	/** The task that the conversation of an attempt was made for, also when another Worker has it since. */
	async #taskOf(attempt: string): Promise<Kept<Task> | undefined> {
		const now = (await this.around.tasks()).findLast(({ fields }) => fields.session === attempt)
		if (now) return now
		const made = (await this.around.storage.get(`worker:${attempt}`)) as { task: string } | undefined
		return made && this.around.task(made.task)
	}

	/** Whether the task is an attempt that nobody may know more of, or one that didn't win. */
	async isSilent(task: string): Promise<boolean> {
		const found = await this.of(task)
		return found !== undefined && (!isChosen(found.duel) || found.duel.winner !== task)
	}

	/** The duels that really have the task. Every agent can write a duel that names somebody else's task, and that must change
	 * nothing about it: only the user's own duel counts, and in a suggestion only what its maker wrote for it. The window has the
	 * same rule (`is_part` in crates/types/src/blind.rs). */
	async #with(task: Kept<Task> | undefined): Promise<Kept<Duel>[]> {
		if (!task) return []
		const same = ({ made }: Kept<Duel>) => (isUser(made.by) ? isUser(task.made.by) : JSON.stringify(made.by) === JSON.stringify(task.made.by) && task.fields.state === "next")
		return (await this.around.tracker.all<Duel>("duel")).filter((duel) => (duel.fields.task === task.id || duel.fields.attempts.includes(task.id)) && same(duel))
	}

	/** Whether the task belongs to a duel in any way that isn't over, also one that only is suggested. */
	async holds(task: string): Promise<boolean> {
		if (await this.isSilent(task)) return true
		const known = await this.#all()
		return (await this.#with(await this.around.task(task))).some(({ id }) => known.get(id)?.stage !== "over")
	}

	/** The tasks of duels that `task_list` doesn't show: the attempts, until the choice. */
	async hidden(tasks: Kept<Task>[]): Promise<Set<string>> {
		const known = await this.#all()
		const open = await Promise.all(tasks.map(async (task) => (await this.#with(task)).some(({ id, fields }) => fields.attempts.includes(task.id) && !(known.has(id) && isChosen(known.get(id)!)))))
		return new Set(tasks.filter((_, at) => open[at]).map(({ id }) => id))
	}

	/** An event about an attempt. It would say when which one was through, so it is kept back, and all are told together. */
	async takes(id: string, fields: { task?: string; what?: string; text?: string; why?: string }): Promise<boolean> {
		if (!id.startsWith("event_") || !fields.task || !(await this.isSilent(fields.task))) return false
		if (["finished", "failed", "asked"].includes(fields.what!)) await this.around.storage.set(`said:${fields.task}`, { what: fields.what, text: fields.text, ...(fields.why && { why: fields.why }) })
		return true
	}

	// What the user did

	/** Whether the task is left alone by the manager: it was given to several, or its duel hasn't begun. */
	async waits(task: string): Promise<boolean> {
		const found = await this.of(task)
		// The winner of a decided one is a task like any other.
		if (found) return found.duel.stage !== "runs" && !(found.duel.stage === "over" && found.duel.winner === task)
		// Also when the record of the duel was removed since.
		if ([...(await this.#all()).values()].some((known) => known.task === task)) return true
		return (await this.#with(await this.around.task(task))).length > 0
	}

	async look() {
		for (const known of (await this.#all()).values()) {
			if (!(await this.#isTakenBack(known))) continue
			await this.#safely(known.id, async () => {
				const project = (await this.around.task(known.attempts[0]!))?.fields.project
				const as = project ? await this.#as(project) : PROGRAM
				for (const task of known.attempts) await this.#endLoser(known, task, as, Date.now())
				await this.#keep({ ...known, stage: "over", back: true })
			})
		}
		for (const record of await this.around.tracker.all<Duel>("duel")) {
			const before = (await this.#all()).get(record.id)
			// The record was taken back and made anew, with other attempts: that is another duel.
			const known = before && JSON.stringify(before.attempts) === JSON.stringify(record.fields.attempts) ? before : undefined
			// What an agent wrote is a suggestion. It starts when the user says so in the window, which makes one of their own.
			if (!isUser(record.made.by) || known?.stage === "over") continue
			await this.#safely(record.id, async () => {
				if (!known) return this.#begin(record)
				if (record.fields.choice) return this.#choose(record, known)
				return this.#follow(record, known)
			})
		}
	}

	/** Trouble with one duel holds up neither the others nor the tasks. It is tried again with the next look. */
	async #safely(id: string, work: () => Promise<void>) {
		try {
			await this.around.one(`duel:${id}`, work)
			this.#troubles.delete(id)
		} catch (problem) {
			// Then nothing else is reached either.
			if (problem instanceof Unreachable) throw problem
			const words = problem instanceof Error ? problem.message : String(problem)
			if (this.#troubles.get(id) !== words) console.error(`tasks: the duel ${id}:`, problem)
			this.#troubles.set(id, words)
		}
	}

	async #begin({ id, fields, made }: Kept<Duel>) {
		const { tracker, harness, storage } = this.around
		const [given, ...attempts] = await Promise.all([fields.task, ...fields.attempts].map((task) => this.around.task(task)))
		// The window saves them one after the other, and may have ended in between.
		const partly = !given || attempts.some((task) => !task)
		if (!fields.choice && partly && Date.now() - made.at < WRITTEN_MS) return
		const known: Known = { id, task: fields.task, attempts: fields.attempts, models: {}, names: [], stage: "runs" }
		if (fields.choice) return this.#keep({ ...known, stage: "chosen" })
		const home = await this.around.home(fields.project)
		if (!home) return
		const all = attempts.filter((task) => task !== undefined)
		for (const { id, fields } of all) if (fields.model) known.models[id] = fields.model
		// Without any model nothing can begin, and the other tasks don't wait for that.
		const none = (problem: unknown) => {
			if (problem instanceof Refused) return problem.message
			throw problem
		}
		const loaded = await harness.models(home).catch(none)
		const models = typeof loaded === "string" ? [] : loaded
		const providers = await harness.providers(home)
		known.names = [...new Set(Object.values(known.models).flatMap(({ provider, id }) => [provider, id, ...models.filter((one) => one.providerID === provider && one.id === id).map(({ name }) => name ?? id), ...providers.filter((one) => one.id === provider).map(({ name }) => name)]))]
		const place = given?.fields.place
		if (place && "new_worktree" in place) {
			const found = await git(place.new_worktree.of, "rev-parse", "--verify", `${place.new_worktree.branch ?? "HEAD"}^{commit}`)
			if (found.ok) known.base = found.out
		}
		const why = partly ? "Not all of it was written down, so it doesn't begin. Start another duel." : typeof loaded === "string" ? loaded : wrong(given, all, this.around.policy)
		await this.#keep(given ? known : { ...known, stage: "over" })
		if (!why) return
		for (const { id } of all) {
			await storage.set(`said:${id}`, { what: "failed", text: "", why })
			await this.around.one(`task:${id}`, async () => {
				await storage.set(`stop:${id}`, "")
				await this.around.do(id, [{ change: { as: await this.#as(fields.project), task: id, set: { state: "failed" } } }])
			})
		}
	}

	/** In whose name something is written down that the program does. */
	async #as(project: string): Promise<string> {
		const home = await this.around.home(project)
		return (home && (await this.around.harness.coordinator(home))?.id) || PROGRAM
	}

	async #follow({ fields }: Kept<Duel>, known: Known) {
		const { tracker, storage } = this.around
		const given = await this.around.task(known.task)
		if (!given) return
		const tasks = await Promise.all(known.attempts.map((task) => this.around.task(task)))
		const as = await this.#as(fields.project)
		const goal = line(given.fields.goal)
		const starting = await Promise.all(known.attempts.map((task) => storage.get(`start:${task}`)))
		// A new worktree has a limit of its own.
		for (const [nth, task] of tasks.entries()) if (task && !starting[nth]) await this.#endWhenQuiet(task)
		const isOver = (at: number) => !starting[at] && (!tasks[at] || ["done", "failed", "next"].includes(tasks[at]!.fields.state))
		if (known.stage === "waits") {
			if (given.fields.state !== "needs_user" && !isUser(given.changed.by)) await this.#shows(known.task, as, "needs_user")
			return
		}
		if (known.attempts.every((_, at) => isOver(at))) {
			// All at once and at the same time, so that nobody sees which one was the fastest.
			const at = Date.now()
			for (const [nth, task] of known.attempts.entries()) {
				if (!tasks[nth]) continue
				const said = (await storage.get(`said:${task}`)) as Said | undefined
				const words = ((await storage.get(`words:${task}`)) || undefined) as { summary: string; check?: string } | undefined
				const done = tasks[nth]?.fields.state === "done"
				const session = tasks[nth]?.fields.session
				const [text, why] = done || (said ? said.what !== "asked" : !session) ? ended(said, words, known.names) : ["It was stopped.", ""]
				await this.#tell(idOf("event", known.id, nth, "result"), { project: fields.project, task, who: { agent: session ?? as }, what: done ? "finished" : "failed", text: cut(text), ...(why && { why: cut(why) }), ...(session && { leads_to: { session } }), at })
			}
			const done = tasks.filter((task) => task?.fields.state === "done").length
			const text = `${done === 0 ? "No attempt has a result" : `${done} of ${known.attempts.length} attempts have a result`}, and you choose: ${goal}`
			await this.around.one(`task:${known.task}`, () =>
				this.around.do(known.task, [
					{ change: { as, task: known.task, yields: true, set: { state: "needs_user" } } },
					{ save: { as, id: idOf("event", known.id, "waits"), fields: { project: fields.project, task: known.task, who: { agent: as }, what: "asked", text, at } } },
				]),
			)
			return this.#keep({ ...known, stage: "waits" })
		}
		const needs: string[] = []
		for (const [nth, task] of tasks.entries()) {
			if (task?.fields.state !== "needs_user") continue
			const open = (await storage.get(`question:${task.id}`)) === "open"
			const words = open && ((await storage.get(`words:${task.id}`)) as { summary: string; at: number } | undefined)
			needs.push(`${task.id} ${words ? words.at : ""}`)
			// Otherwise nobody tells a user who isn't looking. Which limit it is would tell the model.
			const limit = `${task.id} ${task.revision}`
			if (!this.#limits.has(limit) && ((await storage.get(`said:${task.id}`)) as Said | undefined)?.text.endsWith(LIMIT)) {
				await this.#tell(idOf("event", known.id, nth, "limit", task.revision), { project: fields.project, task: task.id, who: { agent: task.fields.session ?? as }, what: "asked", text: "A limit is used up, so it can't go on now. Try again later, or stop it and compare the others.", leads_to: { session: task.fields.session }, at: Date.now() })
				this.#limits.add(limit)
			}
			// A question has to be read before the others are through. The task says already that it needs the user: Delivery takes a
			// note back for an attempt that doesn't (`still_waits` in crates/delivery/src/service.rs).
			if (words) await this.#tell(idOf("event", known.id, nth, "question", words.at), { project: fields.project, task: task.id, who: { agent: task.fields.session ?? as }, what: "asked", text: cut(hide(words.summary, known.names)), leads_to: { session: task.fields.session }, at: words.at })
		}
		const asked = needs.join(", ")
		const state = needs.length > 0 ? "needs_user" : "working"
		if (given.fields.state !== state) await this.#shows(known.task, as, state)
		if ((known.asked ?? "") !== asked) await this.#keep({ ...known, asked })
	}

	/** A tool begins or ends in a session. */
	async runs(session: string, call: string, now: boolean) {
		const attempt = await this.attemptOf(session)
		if (!attempt) return
		const running = this.#running.get(attempt) ?? new Set()
		if (now) running.add(call)
		else running.delete(call)
		// What it took isn't counted.
		this.#quiet.delete(attempt)
		if (running.size > 0) this.#running.set(attempt, running)
		else this.#running.delete(attempt)
	}

	/** Ends an attempt from which nothing comes any more. Otherwise it would hold up the choice for ever. The next look sees that
	 * it is over. */
	async #endWhenQuiet(task: Kept<Task>) {
		const { harness, policy, storage } = this.around
		const { session, state } = task.fields
		// One that waits for the user, also because of a limit, is shown to them.
		if (state !== "working" || !session) return void (session && this.#quiet.delete(session))
		const worker = await harness.session(session)
		if (!worker) return
		// It has ended its turn and waits for the result of a command. The manager asks it when that never comes.
		if (!this.around.works(worker) && this.around.runsBehind(session)) return void this.#quiet.delete(session)
		const helpers = await harness.sessionsIn(worker.location.directory)
		const last = JSON.stringify([worker, ...helpers].map(({ id, time }) => [id, time.updated, time.busy, time.idle]))
		const now = Date.now()
		const before = this.#quiet.get(session)
		const quiet = before?.last === last ? before.quiet + Math.min(now - before.looked, LOOK_MS) : 0
		this.#quiet.set(session, { last, looked: now, quiet })
		const { quiet_minutes } = policy.duel
		// A command may be silent for as long as it runs. One that never comes back ends too.
		if (quiet < quiet_minutes * 60_000 + (this.#running.get(session)?.size ? COMMAND_MS : 0)) return
		await this.around.one(`task:${task.id}`, async () => {
			if ((await this.around.task(task.id))?.fields.state !== "working") return
			await storage.set(`said:${task.id}`, { what: "failed", text: QUIET, why: `Nothing came from it for ${quiet_minutes} minutes, so it was ended.` } satisfies Said)
			// First, because whoever is stopped while the task still works counts as stopped by the user.
			await this.around.do(task.id, [{ change: { as: session, task: task.id, session, set: { state: "failed" } } }])
			this.#quiet.delete(session)
			await harness.stop(session)
		})
	}

	/** Says something about an attempt, in the name of this program. Every agent can write an event about any task, and the window
	 * believes only these (crates/duel/src/lib.rs). */
	async #tell(id: string, fields: object) {
		for (let nth = 1; ; nth++)
			try {
				return void (await this.around.tracker.save(PROGRAM, nth === 1 ? id : idOf("event", id, nth), 0, fields))
			} catch (problem) {
				if (problem instanceof Conflict) {
					const by = (problem.now as Kept<unknown> | undefined)?.made.by
					if (!by || (!isUser(by) && "agent" in by && by.agent === PROGRAM)) return
				} else if (!(problem instanceof Refused)) throw problem
				// Somebody else took its place, which must not hold up the duel.
				if (nth === 5) throw problem
			}
	}

	/** Gives what was given to several the state of its duel, unless the user ended it. */
	async #shows(task: string, as: string, state: "working" | "needs_user") {
		await this.around.one(`task:${task}`, () => this.around.do(task, [{ change: { as, task, yields: true, set: { state } } }]))
	}

	/** Ends an attempt that nobody goes on with. Its worktree stays for some time. */
	async #endLoser({ id }: Known, task: string, as: string, at: number) {
		const { harness, storage } = this.around
		await this.around.one(`task:${task}`, async () => {
			// One on its way to its first message doesn't begin any more.
			await storage.remove(`start:${task}`)
			const now = await this.around.task(task)
			if (!now) return
			const session = now.fields.session && (await harness.session(now.fields.session))
			if (["working", "needs_user", "next"].includes(now.fields.state)) await this.around.do(task, [{ change: { as, task, set: { state: "failed" } } }])
			if (session && this.around.works(session)) await harness.stop(session.id)
			if (!(await storage.get(`loser:${task}`))) await storage.set(`loser:${task}`, { task, duel: id, at, due: at + this.around.policy.duel.keep_days * DAY } satisfies Loser)
		})
	}

	/** Whether the user took a duel back that isn't decided: they removed its record or what was given, or ended or put back that.
	 * An agent can't remove the user's records, and what it writes into the given task is put right. */
	async #isTakenBack(known: Known): Promise<boolean> {
		if (known.stage !== "runs" && known.stage !== "waits") return false
		if (!(await this.around.tracker.all<Duel>("duel")).some(({ id }) => id === known.id)) return true
		const given = await this.around.task(known.task)
		return !given || (await this.around.endedByUser(given))
	}

	/** Why the attempt that a session belongs to does nothing more by itself: what the user started is over. */
	async isOver(session: string): Promise<string | undefined> {
		const caller = await this.attemptOf(session)
		// The conversation that a winner had first isn't found this way, and there is nothing to say about it: it won.
		const task = caller && (await this.around.tasks()).findLast(({ fields }) => fields.session === caller)
		const found = task && (await this.of(task.id))
		if (!found || found.duel.winner === task.id) return undefined
		if (isChosen(found.duel) && !found.duel.back) return "The user has decided the duel, and didn't choose this attempt."
		return found.duel.back || (await this.#isTakenBack(found.duel)) ? "The user took back the duel that this attempt belongs to." : undefined
	}

	/** The user has chosen: everybody may know whose the attempts are, the winner's work goes on, and the rest ends. */
	async #choose({ id, fields, changed }: Kept<Duel>, before: Known) {
		const { tracker, harness, storage } = this.around
		const { choice } = fields
		const winner = typeof choice === "object" && before.attempts.includes(choice.winner) ? choice.winner : undefined
		const known: Known = { ...before, stage: "chosen", ...(winner && { winner }) }
		await this.#keep(known)
		const as = await this.#as(fields.project)
		const parent = as === PROGRAM ? undefined : as
		// Before anybody goes on, because the winner's time and cost grow from then on.
		for (const [nth, task] of known.attempts.entries()) {
			const model = known.models[task]
			const session = (await this.around.task(task))?.fields.session
			const { cost, time } = (session && (await harness.session(session))) || {}
			if (!model || !time) continue
			const why = `It took ${length((time.idle ?? changed.at) - time.created)}${cost ? ` and cost $${cost.toFixed(2)}` : ""}.`
			await this.#tell(idOf("event", id, nth, "whose"), { project: fields.project, task, who: { agent: as }, what: "decided", text: `Attempt ${LETTERS[nth]} was ${[model.provider, model.id, model.effort].filter(Boolean).join("/")}`, why, at: changed.at })
		}
		for (const task of known.attempts) {
			await this.around.one(`task:${task}`, async () => {
				const model = known.models[task]
				if (!model || !(await this.around.task(task))) return
				const begun = await storage.get(`begun:${task}`)
				// Its record named no model until now. With another one than at the beginning, another Worker would have to go on with it.
				const same = typeof begun === "string" ? [{ keep: { key: `begun:${task}`, value: this.around.withModel(begun, model) } }] : []
				await this.around.do(task, [...same, { change: { as, task, set: { model } } }])
			})
			if (task !== winner) await this.#endLoser(known, task, as, changed.at)
		}
		const given = await this.around.task(known.task)
		const goal = line(given?.fields.goal ?? "")
		const letter = winner && LETTERS[known.attempts.indexOf(winner)]
		const said = winner ? `Attempt ${letter} won the duel, and its work goes on to review` : choice === "tie" ? "The duel ended in a tie, so nobody's work goes on" : "No attempt was good enough, so nobody's work goes on"
		if (given)
			await this.around.one(`task:${known.task}`, () =>
				this.around.do(known.task, [
					{ change: { as, task: known.task, yields: true, set: { state: choice === "none" ? "failed" : "done" } } },
					{ save: { as, id: idOf("event", id, "chosen"), fields: { project: fields.project, task: known.task, who: { agent: as }, what: "decided", text: `${said}: ${goal}`, why: "The user chose", at: changed.at } } },
				]),
			)
		let busy = false
		if (winner)
			await this.around.one(`task:${winner}`, async () => {
				const now = await this.around.task(winner)
				const session = now?.fields.session
				if (!now || !session || now.fields.state !== "done" || (await storage.get(`won:${winner}`))) return
				const worker = await harness.session(session)
				if (worker && this.around.works(worker)) {
					// It still says something about its attempt. If its task worked again now, that could end it before it has read
					// that it was chosen. The next look goes on from here, and nobody waits for it for ever.
					if (Date.now() - changed.at > TALKS_MS) await harness.stop(session)
					return (busy = true)
				}
				await this.around.do(winner, [
					{ keep: { key: `question:${winner}`, value: "" } },
					{ keep: { key: `over:${winner}`, value: "" } },
					{ keep: { key: `nudged:${winner}`, value: "0" } },
					// The message is on its way from here on (`settle`).
					{ keep: { key: `sent:${winner}`, value: String(Date.now()) } },
					{ change: { as, task: winner, session, set: { state: "working" } } },
					{ tell: { session, id: this.around.message(changed.at, id, "won"), text: won(now, parent !== undefined), label: "Your attempt was chosen", wake: true } },
					{ keep: { key: `won:${winner}`, value: "yes" } },
				])
			})
		if (busy) return
		if (parent) await harness.tell(parent, this.around.message(changed.at, id, "chosen"), chosen(goal, said, winner), "The user chose in a duel")
		await this.#keep({ ...known, stage: "over" })
	}

	// Worktrees of those that didn't win

	/** Takes away the worktrees whose week is over, when nothing would be lost. */
	async clear(now = Date.now()) {
		for (const loser of await this.around.stored<Loser>("loser:")) {
			if (loser.due > now) continue
			const known = (await this.#all()).get(loser.duel)
			const task = await this.around.task(loser.task)
			const session = task?.fields.session
			const worker = session && ((await this.around.storage.get(`worker:${session}`)) as { directory: string } | undefined)
			const forget = () => this.around.storage.remove(`loser:${loser.task}`)
			if (!known || !task || !worker || !existsSync(worker.directory)) {
				await forget()
				continue
			}
			const as = await this.#as(task.fields.project)
			const letter = LETTERS[known.attempts.indexOf(loser.task)]!
			const say = (text: string, why: string, ...same: string[]) => this.#tell(idOf("event", loser.duel, loser.task, ...same), { project: task.fields.project, task: loser.task, who: { agent: as }, what: "decided", text, why, at: Date.now() })
			const why = await this.#refers(worker.directory, session!)
			const branch = `duel/${loser.duel.replace(/^duel_/, "").slice(0, 12)}-${letter.toLowerCase()}`
			const project = await this.around.harness.project(worker.directory)
			let stays = why ?? (await keepCommits(worker.directory, branch, known.base))
			if (typeof stays !== "string")
				try {
					await this.around.harness.dropTree(project, worker.directory)
				} catch (problem) {
					if (problem instanceof Unreachable) throw problem
					// Such as a command of the project that has to run first, and fails.
					stays = `It couldn't be removed: ${line(problem instanceof Error ? problem.message : String(problem), 500)}`
				}
			// Its commits are on the other branch, on the server, or it has none.
			const of = "new_worktree" in task.fields.place ? task.fields.place.new_worktree.of : undefined
			if (typeof stays !== "string" && of) await git(of, "branch", "-D", branchOf(session!))
			if (typeof stays === "string") {
				if (loser.kept !== stays) await say(`The separate copy of attempt ${letter} stays for now`, stays, "stays", stays)
				await this.around.storage.set(`loser:${loser.task}`, { ...loser, kept: stays, due: now + DAY } satisfies Loser)
				continue
			}
			if (stays.branch) await say(`The separate copy of attempt ${letter} is gone, and its commits are on the branch ${stays.branch}`, `Its duel was decided more than ${this.around.policy.duel.keep_days} days ago. The branch is only on this computer, and \`git branch -D ${stays.branch}\` removes it.`, "gone")
			await forget()
		}
	}

	/** Who still needs the folder, or `undefined`. */
	async #refers(directory: string, session: string): Promise<string | undefined> {
		const inside = (path: string) => path === directory || path.startsWith(`${directory}/`)
		const there = await this.around.harness.sessionsIn(directory)
		const at = there.find((one) => this.around.works(one))
		if (at) return `Somebody works in it: ${at.title || at.id}.`
		const other = there.find((one) => one.id !== session && one.parentID !== session)
		if (other) return `Another conversation is in it: ${other.title || other.id}.`
		const task = (await this.around.tasks()).find(({ fields }) => !["done", "failed"].includes(fields.state) && ("folder" in fields.place ? inside(fields.place.folder) : inside(fields.place.new_worktree.of)))
		return task && `A task that isn't over names it: ${line(task.fields.goal)}`
	}

	// What an attempt may not reach

	/** The attempt that a session belongs to, also as a subagent of one. */
	async attemptOf(session: string): Promise<string | undefined> {
		for (let [id, up]: [string | undefined, number] = [session, 0]; id && up < 10; up++) {
			if (isAttempt(id)) return id
			id = (await this.around.harness.session(id))?.parentID
		}
		return undefined
	}

	/** Why a tool may not do this, or `undefined`. It is a help against mistakes and curiosity and no wall, as what
	 * ../setups looks at. */
	async refuses(tool: string, input: unknown, session: string): Promise<string | undefined> {
		const given = (input ?? {}) as Record<string, unknown>
		const caller = await this.attemptOf(session)
		const target = typeof given.sessionID === "string" ? given.sessionID : undefined
		if (/^opencode_session_/.test(tool) && target && target !== session) {
			const other = await this.attemptOf(target)
			const task = other && (await this.#taskOf(other))
			if (other && other !== caller && (!task || (await this.isSilent(task.id)))) return "This conversation is an attempt in a duel, and nobody reads or changes it until the user has chosen."
		}
		if (!caller) return undefined
		const task = await this.#taskOf(caller)
		const found = task && (await this.of(task.id))
		if (task && found && !(await this.isSilent(task.id))) return undefined
		if (/^(tracker_|opencode_session_|opencode_worktree_|automation_)/.test(tool)) return ALONE
		const own = task && ((await this.around.storage.get(`worker:${caller}`)) as { directory: string } | undefined)?.directory
		const worktrees = own ? dirname(own) : undefined
		const shared = own && sharedGit(own)
		/** Whether the path is outside its own folder and leads to the others. */
		const leads = (path: string) => {
			if (!own || !worktrees) return false
			const full = resolve(own, path.replace(/^local:/, ""))
			const real = existsSync(full) ? realpathSync(full) : full
			return [full, real].some((one) => {
				const mine = one === own || one.startsWith(`${own}/`)
				// The branches and the worktrees of all stand in there.
				if (shared && (one === shared || one.startsWith(`${shared}/`))) return true
				return !mine && (one === worktrees || one.startsWith(`${worktrees}/`) || worktrees.startsWith(`${one}/`))
			})
		}
		if (tool === "shell") {
			const at = own && typeof given.workdir === "string" ? resolve(own, given.workdir) : own
			if (at && leads(at)) return ALONE
			return refusesCommand(String(given.command ?? ""), at ?? "/", branchOf(caller), leads)
		}
		// What `grep` looks for is text.
		const paths = ["path", "filePath", "file", "directory", "folder", ...(tool === "grep" ? [] : ["pattern"])].map((name) => given[name]).filter((one): one is string => typeof one === "string")
		return paths.some(leads) ? ALONE : undefined
	}
}

/** What the user reads of an attempt that is through, and the reason or the check. */
function ended(said: Said | undefined, words: { summary: string; check?: string } | undefined, names: string[]): [string, string] {
	if (words) return [hide(words.summary, names), hide(words.check ?? "", names)]
	const why = said?.why ?? ""
	// The reason may name all the others, and then the one that is missing is known.
	if (!said || said.text === "" || said.text.startsWith("Couldn't start")) return ["It couldn't be started.", hide(why, names) === why ? why : "The reason could tell which model it was to be."]
	if (said.text === QUIET) return [said.text, why]
	// The words of a provider tell which one it is.
	if (said.text.endsWith("stopped with an error")) return ["It stopped with an error.", "What the error says could tell which model it was. It stands in its conversation once you have chosen."]
	return [hide(`It ${said.text.split(": ").at(-1)}.`, names), hide(why, names)]
}

const isChosen = ({ stage }: Known) => stage === "chosen" || stage === "over"

function length(ms: number): string {
	const minutes = Math.floor(Math.max(0, ms) / 60_000)
	if (minutes === 0) return "less than a minute"
	return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}

const cut = (text: string) => (text.length > MOST ? `${text.slice(0, MOST)}…` : text)

/** Why a duel can't begin as it was written down. An agent may have changed it in between. */
function wrong(given: Kept<Task>, attempts: Kept<Task>[], { duel }: Policy): string | undefined {
	const same = ({ goal, agent, permissions, place, check, issue }: Task) => JSON.stringify([goal, agent, permissions, "folder" in place ? place.folder : [place.new_worktree.of, place.new_worktree.branch], check, issue])
	const all = [given, ...attempts]
	if (all.some(({ made, changed }) => !isUser(made.by) || !isUser(changed.by) || made.at !== changed.at)) return "Somebody else changed it before it began, so it doesn't begin. Start another duel."
	if (attempts.length < 2 || attempts.length > duel.most) return `A duel is between 2 and ${duel.most} models.`
	if (attempts.some(({ fields }) => !fields.model)) return "An attempt names no model."
	if (attempts.some(({ fields }) => same(fields) !== same(given.fields))) return "The attempts aren't all given the same."
	if ("folder" in given.fields.place) return "Each attempt needs a worktree of its own, so the project has to be a Git repository with a commit."
	return undefined
}

async function git(cwd: string, ...words: string[]) {
	if (!existsSync(cwd)) return { ok: false, out: "", errors: `There is no folder ${cwd}.` }
	const options = { cwd, env: { ...process.env, GIT_TERMINAL_PROMPT: "0" }, limit: GIT_MS, most: PLENTY }
	// All attempts get their worktrees and branches at the same moment, and each of these reads what the others have half made. The
	// time they wait for each other counts too.
	const ran = await (words[0] === "switch" || words[0] === "branch" ? alone(words, { ...options, limit: TURN_MS }) : patient(["git", ...words], options))
	return { ok: ran.exit === 0 && !ran.cut, out: ran.out.trim(), errors: ran.errors.trim().slice(-500) }
}

/** The folder that Git keeps for all worktrees of a repository. A worktree's own `.git` is a file that leads into it. */
function sharedGit(worktree: string): string | undefined {
	try {
		const [, own] = /^gitdir: (.+)$/m.exec(readFileSync(join(worktree, ".git"), "utf8")) ?? []
		return own && dirname(dirname(resolve(worktree, own)))
	} catch {
		// It isn't there any more, or is no worktree, so it leads nowhere.
		return undefined
	}
}

/** Puts a new worktree of an attempt on its own branch. After a kill it may be there from the try before, in which nobody worked. */
export async function ownBranch(directory: string, branch: string) {
	const made = await git(directory, "switch", "--quiet", "-C", branch)
	if (!made.ok) throw new Error(`The branch ${branch} couldn't be made: ${made.errors}`)
}

/** Puts every commit that was made in the worktree and is nowhere else on a branch. Says why the worktree has to stay, or which
 * branch it is. */
async function keepCommits(directory: string, branch: string, base: string | undefined): Promise<string | { branch?: string }> {
	const status = await git(directory, "status", "--porcelain")
	if (!status.ok) return `Git doesn't say whether anything in ${directory} isn't committed: ${status.errors}`
	if (status.out !== "") return `Something in ${directory} isn't committed.`
	const made = await git(directory, "log", "--walk-reflogs", "--format=%H", "HEAD")
	if (!made.ok) return `Git doesn't say what was committed in ${directory}: ${made.errors}`
	const head = await git(directory, "rev-parse", "HEAD")
	const commits = [...new Set([head.out, ...made.out.split("\n")])].filter(Boolean)
	const elsewhere = ["--not", "--remotes", ...(base ? [base] : [])]
	const loose = await git(directory, "rev-list", ...commits, ...elsewhere)
	if (!loose.ok) return `Git doesn't say which commits of ${directory} are pushed: ${loose.errors}`
	if (loose.out === "") return {}
	// Those that no other one builds on. Mostly that is one, and an amended commit leaves another.
	const tips: string[] = []
	for (const commit of commits) {
		if (!loose.out.split("\n").includes(commit)) continue
		const covered = await Promise.all(tips.map(async (tip) => (await git(directory, "merge-base", "--is-ancestor", commit, tip)).ok))
		if (!covered.some(Boolean)) tips.push(commit)
	}
	for (const [nth, tip] of tips.entries()) {
		const name = nth === 0 ? branch : `${branch}-${nth + 1}`
		const there = await git(directory, "rev-parse", "--verify", "--quiet", `refs/heads/${name}`)
		if (there.out === tip) continue
		if (there.out !== "") return `The branch ${name} is there already with something else.`
		const put = await git(directory, "update-ref", `refs/heads/${name}`, tip, "0".repeat(tip.length))
		if (!put.ok) return `Its commits couldn't be put on the branch ${name}: ${put.errors}`
	}
	return { branch }
}

/** The first message to an attempt. */
export function brief(id: string, task: Task, branch: string): string {
	return [
		`${FROM}\nYou have a task, ${id}. The user started it. What to do:\n${quoted(task.goal)}`,
		`It is done when this holds:\n${quoted(task.check || "The goal is reached, and you have checked it yourself.")}`,
		...(task.issue ? [`It belongs to the issue ${task.issue} in the tracker.`] : []),
		"Others got the same task at the same time, and the user compares the results without knowing whose they are. So this is different from other tasks, whatever your role or the check says:",
		[
			`- You are on the branch ${branch}, which is made for you and is yours alone. The others begin with the same commit. Make no other branch, and don't use \`git stash\`: all share one repository.`,
			"- Commit your work with your own two lines, but don't push it and don't open a pull request. If your attempt is chosen, you are told to.",
			"- Do the rest of the check now. What only a pull request can show comes later.",
			"- Don't look for the others' work, and write to no other agent.",
			"- Say nowhere which model you are or who made you: not in the code, in a commit or in what you say.",
		].join("\n"),
		"When you are through, call `task_end` once, with `done` or `failed`, or with `needs_user` when only the user can answer something. The user reads what you say there beside what the others say: what you changed, what you left out, and how the check went. Never repeat a password, a key or another secret there, not even when the user gave it to you.",
	].join("\n\n")
}

/** What the winner hears. */
const won = ({ id, fields }: Kept<Task>, hasParent: boolean) =>
	`${FROM}\nThe user compared the attempts at your task ${id}, and chose yours. Now it goes on like any other task: push your branch and open the pull request, as your role says. You may give the branch a better name first (\`git branch -m\`). What you were told not to do for the comparison, such as writing to other agents, is over. The task was:\n${quoted(line(fields.goal, 300))}\nThen call \`task_end\` again, with the address of the pull request.${hasParent ? " What you say there goes to the Coordinator." : ""}`

const chosen = (goal: string, said: string, winner: string | undefined) =>
	`${FROM}\nThe user had several models do the same task, and has chosen now. ${said}. The task was:\n${quoted(goal)}\n${winner ? `The Worker of ${winner} opens the pull request now. Its result comes to you, and then it is reviewed and merged like any other.` : "If it is still needed, that is for the user to say."} Nothing of the other attempts may be merged. You don't have to do anything now.`
