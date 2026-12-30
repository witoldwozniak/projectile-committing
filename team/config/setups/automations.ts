// Automations that a Worker made, after its task ended or the user took rights away from it. OpenCode asks once, when an
// automation is made, and then runs it for ever. So here each run is asked about again, at the moment when it starts.
//
// A plugin can't pause an automation: OpenCode gives it no call for that. It holds it back instead. That is written down
// once, stays until the user lets it go on, and is looked up at every run, so it holds over a restart and for each server
// that uses the same data. OpenCode's own list doesn't know of it and calls these runs failed.

import { Pauses } from "./pauses.ts"
import type { Rule } from "./denied.ts"
import { wider } from "./threads.ts"

/** As OpenCode lists it. `sessionID` is the thread that made it. */
export interface Automation {
	id: string
	name: string
	projectID: string
	sessionID?: string
	directory: string
	trigger: Record<string, unknown> & { type: string }
	action: { type: "shell"; command: string } | { type: "code"; code: string } | { type: "prompt"; prompt: string; to?: { session?: string; subagent?: string } }
	status: string
	runCount: number
	running?: boolean
}

/** What a task says now to the Worker that has it. `less`: something was taken away. `unknown`: the tracker doesn't answer. */
export interface Standing {
	task: string
	/** The Worker's own, also for a subagent. */
	session: string
	/** Not there for a task that was removed. */
	goal?: string
	/** What the tracker calls it, such as "done". */
	state?: string
	now: "runs" | "ended" | "less" | "unknown"
	/** Another one each time the task goes on, ends or gives something else. Nothing when that isn't known. */
	mark?: string
	why: string
}

/** One that is held back. */
export interface Held {
	id: string
	name: string
	/** The project's main checkout. */
	home: string
	kind: Automation["action"]["type"]
	/** What it runs, whole. */
	runs: string
	/** The thread that a prompt goes to, when it isn't a new one each time. */
	to?: string
	when: string
	why: string
	task: string
	goal?: string
	/** For which end or limit of the task: `Standing.mark`. */
	mark?: string
	/** The Worker that made it, or whose subagent or thread did. */
	session: string
	/** Runs up to this one were still allowed. */
	run: number
	/** How often the user had let it go on before. Two that hold it back at the same moment agree on this, and not on `at`. */
	time: number
	at: number
}

/** What the page showed of one that is held back. */
export type Saw = Pick<Held, "runs" | "when" | "to" | "why" | "mark">

/** The rules of a thread's agent, and its own. */
export type Rights = [readonly Rule[], readonly Rule[]]

interface Storage {
	get(key: string): Promise<unknown>
	set(key: string, value: any): Promise<void>
	remove(key: string): Promise<void>
	scan(options: { prefix: string; after?: string }): Promise<{ entries: readonly { key: string; value: unknown }[]; next?: string }>
}

export interface Around {
	storage: Storage
	list(): Promise<Automation[]>
	/** Of the task of a thread, or of the task that a subagent works for. `undefined`: it does no task. */
	standing(session: string): Promise<Standing | undefined>
	/** `undefined`: the thread is gone. */
	rights(session: string): Promise<Rights | undefined>
	/** The project's main checkout. Only its automations are looked at. */
	home: string
	/** Says it to the user. The same one arrives once, however often it is said. `false`: there is no place for it yet. */
	tell(held: Held): Promise<boolean>
}

export const HELD = "held:"
/** The message of a run: which automation, and the number of the run. */
export const MESSAGE = /^msg_(aut_\w+?)_(\d+)(?:_send)?$/
const LET = "let:"
const STARTED = "started-by:"
const RIGHTS = "rights:"
const TOLD = "told:"
const TIMES = "times:"

export const NOT_NOW = "This automation didn't run, because it can't be told whether the task that it was made for still allows it. Its next run asks again."

/** A task that its own Worker ended still lets the Worker answer. What it made is a matter of the user from then on. */
export const forAutomations = (standing: Standing): Standing => (standing.now === "runs" && (standing.state === "done" || standing.state === "failed") ? { ...standing, now: "ended", why: "Its Worker ended the task." } : standing)

export class Automations {
	/** For what couldn't be told. */
	readonly #pauses = new Pauses()

	constructor(readonly around: Around) {}

	/** A thread started another one with OpenCode's own tool, which doesn't write down who it was. */
	async started(session: string, by: string) {
		await this.around.storage.set(`${STARTED}${session}`, by)
	}

	/** Notes what a thread and its Worker may do when they make an automation. */
	async made(id: string, session: string) {
		const worker = await this.#standing(session).catch(() => undefined)
		const rights: Record<string, Rights> = {}
		for (const one of new Set([session, worker?.session ?? session])) rights[one] = (await this.around.rights(one)) ?? [[], []]
		await this.around.storage.set(`${RIGHTS}${id}`, rights)
	}

	/** Whether somebody took rights away from them since, in their conversation or in the settings. */
	async #isLess(id: string) {
		const then = ((await this.around.storage.get(`${RIGHTS}${id}`)) ?? {}) as Record<string, Rights>
		for (const [session, had] of Object.entries(then)) {
			const now = await this.around.rights(session)
			if (now && wider(had, now)) return true
		}
		return false
	}

	/** What the task of whoever is behind a thread says. */
	async #standing(session: string): Promise<Standing | undefined> {
		const seen = new Set<string>()
		for (let at: string | undefined = session; at !== undefined && !seen.has(at); at = (await this.around.storage.get(`${STARTED}${at}`)) as string | undefined) {
			seen.add(at)
			const found = await this.around.standing(at)
			if (found) return found
		}
		return undefined
	}

	/** The same for an automation, with what was taken away since it was made. */
	async #now({ id, sessionID }: Automation): Promise<Standing | undefined> {
		const standing = sessionID === undefined ? undefined : await this.#standing(sessionID)
		return standing?.now === "runs" && (await this.#isLess(id)) ? { ...standing, now: "less", why: "Something that it was allowed was taken away since it made this." } : standing
	}

	/** Why an automation may not run now. Whatever goes wrong here is a no. `message`: the run whose message nobody has read. */
	async refused(automation: Automation, message?: number): Promise<string | undefined> {
		try {
			const held = await this.#look(automation)
			// It ran after the task ended, and before anybody looked.
			if (held && held !== "unknown" && message !== undefined && message <= held.run) await this.around.storage.set(`${HELD}${held.id}`, { ...held, run: message - 1 })
			return held === "unknown" ? NOT_NOW : held && `This automation is held back until you let it go on. ${held.why}`
		} catch (problem) {
			return `${NOT_NOW} ${problem instanceof Error ? problem.message : problem}`
		}
	}

	async #look(automation: Automation): Promise<Held | "unknown" | undefined> {
		const { storage } = this.around
		const kept = (await storage.get(`${HELD}${automation.id}`)) as Held | undefined
		if (kept) return kept
		// One that nobody's thread made is the user's.
		if (automation.sessionID === undefined) return undefined
		const standing = await this.#now(automation)
		if (standing?.now === "unknown") return "unknown"
		if (!standing || standing.now === "runs") {
			if (standing) await storage.remove(`${LET}${automation.id}`)
			return undefined
		}
		// What the user let go on was about that end of the task, and not about the next one.
		if (known(standing) && (await storage.get(`${LET}${automation.id}`)) === agreed(automation, standing) && !(await this.#isLess(automation.id))) return undefined
		const { task, goal, mark, session, why } = standing
		const held: Held = { id: automation.id, name: automation.name, home: this.around.home, ...shown(automation), why, task, ...(goal !== undefined && { goal }), ...(mark !== undefined && { mark }), session, run: automation.runCount, time: await this.#times(automation.id), at: Date.now() }
		await storage.set(`${HELD}${automation.id}`, held)
		return held
	}

	/** Holds back what has to be, also when it isn't about to run, and tells the user of each once. */
	async look() {
		const all = await this.around.list()
		for (const automation of all) if (automation.status === "active") await this.#look(automation)
		const there = new Set(all.map(({ id }) => id))
		for (let held of await this.held(this.around.home)) {
			// The user, or OpenCode when a timer was over, took it away.
			if (!there.has(held.id)) {
				await this.#forget(held.id)
				continue
			}
			const automation = all.find(({ id }) => id === held.id)!
			held = await this.#renew(automation, held, await this.#now(automation))
			const which = `${held.id} ${held.time}`
			if (this.#pauses.waits(which) || (await this.around.storage.get(`${TOLD}${held.id}`)) === held.time) continue
			try {
				if (await this.around.tell(held)) {
					await this.around.storage.set(`${TOLD}${held.id}`, held.time)
					this.#pauses.done(which)
				}
			} catch (problem) {
				// The others are told all the same.
				this.#pauses.tries(which)
				console.error(`setups: the user isn't told yet that the automation ${held.id} is held back:`, problem instanceof Error ? problem.message : problem)
			}
		}
	}

	/** What the page shows of one that is held back is what it runs now, and why it is held back now. */
	async #renew(automation: Automation, held: Held, standing: Standing | undefined): Promise<Held> {
		const about = standing && standing.now !== "runs" && standing.now !== "unknown" ? { why: standing.why, mark: standing.mark } : {}
		const is = { to: undefined, ...shown(automation), ...about }
		if (Object.entries(is).every(([name, value]) => held[name as keyof Held] === value)) return held
		const { storage } = this.around
		// The user may have let it go on meanwhile, or a run was noted.
		const kept = (await storage.get(`${HELD}${held.id}`)) as Held | undefined
		if (!kept) return held
		await storage.set(`${HELD}${held.id}`, { ...kept, ...is })
		return { ...kept, ...is }
	}

	async held(home?: string): Promise<Held[]> {
		const found: Held[] = []
		for (let after: string | undefined; ; ) {
			const { entries, next } = await this.around.storage.scan({ prefix: HELD, ...(after !== undefined && { after }) })
			found.push(...entries.map(({ value }) => value as Held))
			if (next === undefined) return found.filter((held) => home === undefined || held.home === home).sort((a, b) => a.at - b.at)
			after = next
		}
	}

	/** The user lets one go on. It counts for what the page showed them: when that is something else by now, it stays held back. */
	async letGo(id: string, saw: Saw): Promise<string | undefined> {
		const held = (await this.around.storage.get(`${HELD}${id}`)) as Held | undefined
		const now = (await this.around.list()).find((one) => one.id === id)
		if (!held || !now) return "This automation isn't there any more, or it goes on already."
		const standing = await this.#now(now)
		if (standing?.now === "unknown") return "It can't be told what its task says now, so it stays held back. Try again in a moment."
		if (standing && standing.now !== "runs" && !known(standing)) return "It isn't known when its task ended or was limited, so it stays held back. Delete it, or start the task again."
		const is = await this.#renew(now, held, standing)
		if (saw.runs !== is.runs || saw.when !== is.when || saw.to !== is.to) return "This automation was changed since it was shown. Look at what it runs now."
		if (saw.why !== is.why || saw.mark !== is.mark) return "Its task was changed since this was shown. Look at why it is held back now."
		// From here on it is measured by what its Worker may do now.
		if (now.sessionID !== undefined) await this.made(id, now.sessionID)
		// First what lets it run, so that a crash in between leaves it held back.
		await this.around.storage.set(`${TIMES}${id}`, (await this.#times(id)) + 1)
		if (standing) await this.around.storage.set(`${LET}${id}`, agreed(now, standing))
		await this.around.storage.remove(`${HELD}${id}`)
		await this.around.storage.remove(`${TOLD}${id}`)
		return undefined
	}

	/** Whether a message is of a run that came after an automation was held back. Its id says which one it is. */
	async isHeldMessage(id: string): Promise<boolean> {
		const [, automation, run] = MESSAGE.exec(id) ?? []
		const held = automation && ((await this.around.storage.get(`${HELD}${automation}`)) as Held | undefined)
		return held ? Number(run) > held.run : false
	}

	/** How often the user let one go on. */
	async #times(id: string) {
		return ((await this.around.storage.get(`${TIMES}${id}`)) ?? 0) as number
	}

	async #forget(id: string) {
		for (const prefix of [LET, TOLD, TIMES, RIGHTS, HELD]) await this.around.storage.remove(`${prefix}${id}`)
	}
}

/** What an automation does, whole: the user decides by it. */
function shown({ action, sessionID, trigger }: Automation): Pick<Held, "kind" | "runs" | "when" | "to"> {
	const about = { kind: action.type, when: whenRuns(trigger) }
	if (action.type === "prompt") return { ...about, runs: action.prompt, ...(action.to?.subagent === undefined && { to: action.to?.session ?? sessionID }) }
	return { ...about, runs: action.type === "shell" ? action.command : action.code }
}

/** What the user agrees to: what it runs, and for which end or limit of its task. */
const agreed = (automation: Automation, { now, why, mark }: Standing) => JSON.stringify([shown(automation), now, why, mark])
/** Whether the user can agree to one end of the task. It has only one when it was removed. */
const known = ({ goal, mark }: Standing) => goal === undefined || mark !== undefined

function whenRuns(trigger: Automation["trigger"]): string {
	const { type, at, every, cron, server, event } = trigger as Record<string, string>
	if (type === "every") return `every ${every}`
	if (type === "at") return `once, at ${at}`
	return type === "cron" ? `by the schedule ${cron}` : `when ${server} says ${event}`
}
