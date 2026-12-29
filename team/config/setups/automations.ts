// Automations that a Worker made, after its task ended or the user took rights away from it. OpenCode asks once, when an
// automation is made, and then runs it for ever. So here each run is asked about again, at the moment when it starts.
//
// A plugin can't pause an automation: OpenCode gives it no call for that. It holds it back instead. That is written down
// once, stays until the user lets it go on, and is looked up at every run, so it holds over a restart and for each server
// that uses the same data. OpenCode's own list doesn't know of it and calls these runs failed.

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
	/** The Worker that made it, or whose subagent or thread did. */
	session: string
	/** Runs up to this one were still allowed. */
	run: number
	/** How often the user had let it go on before. Two that hold it back at the same moment agree on this, and not on `at`. */
	time: number
	at: number
}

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

export class Automations {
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
		let standing = await this.#standing(automation.sessionID)
		if (standing?.now === "runs" && (await this.#isLess(automation.id))) standing = { ...standing, now: "less", why: "Something that it was allowed was taken away since it made this." }
		if (standing?.now === "unknown") return "unknown"
		if (!standing || standing.now === "runs") {
			// What the user let go on was about the last end of the task, and not about the next one.
			if (standing) await storage.remove(`${LET}${automation.id}`)
			return undefined
		}
		if ((await storage.get(`${LET}${automation.id}`)) === seen(automation)) return undefined
		const { task, goal, session, why } = standing
		const held: Held = { id: automation.id, name: automation.name, home: this.around.home, ...shown(automation), why, task, ...(goal !== undefined && { goal }), session, run: automation.runCount, time: await this.#times(automation.id), at: Date.now() }
		await storage.set(`${HELD}${automation.id}`, held)
		return held
	}

	/** Holds back what has to be, also when it isn't about to run, and tells the user of each once. */
	async look() {
		const all = await this.around.list()
		for (const automation of all) if (automation.status === "active") await this.#look(automation)
		const there = new Set(all.map(({ id }) => id))
		for (const held of await this.held(this.around.home)) {
			// The user, or OpenCode when a timer was over, took it away.
			if (!there.has(held.id)) await this.#forget(held.id)
			else if ((await this.around.storage.get(`${TOLD}${held.id}`)) !== held.time) {
				if (await this.around.tell(held)) await this.around.storage.set(`${TOLD}${held.id}`, held.time)
			}
		}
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

	/** The user lets one go on. It counts for what they saw: when that was changed since, it stays held back. */
	async letGo(id: string, saw: Pick<Held, "runs" | "when">): Promise<string | undefined> {
		const held = (await this.around.storage.get(`${HELD}${id}`)) as Held | undefined
		const now = (await this.around.list()).find((one) => one.id === id)
		if (!held || !now) return "This automation isn't there any more, or it goes on already."
		const is = shown(now)
		if (saw.runs !== is.runs || saw.when !== is.when || held.to !== is.to) {
			await this.around.storage.set(`${HELD}${id}`, { ...held, ...is })
			return "This automation was changed since it was shown. Look at what it runs now."
		}
		// First what lets it run, so that a crash in between leaves it held back.
		await this.around.storage.set(`${TIMES}${id}`, (await this.#times(id)) + 1)
		await this.around.storage.set(`${LET}${id}`, seen(now))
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

const seen = (automation: Automation) => JSON.stringify(shown(automation))

function whenRuns(trigger: Automation["trigger"]): string {
	const { type, at, every, cron, server, event } = trigger as Record<string, string>
	if (type === "every") return `every ${every}`
	if (type === "at") return `once, at ${at}`
	return type === "cron" ? `by the schedule ${cron}` : `when ${server} says ${event}`
}
