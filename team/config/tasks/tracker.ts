// The tracker as this plugin uses it (format/README.md, "The tracker"): through the tools of agents, so it can do no more
// than they can, and each change is in the name of the agent that it is about.

import { createHash, randomBytes } from "node:crypto"
import { existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { type Access, call } from "../setups/line.ts"
import { dataFolder } from "../setups/setup.ts"
import type { Mode } from "./modes.ts"

export type Author = "user" | { agent: string } | { program: string }

export interface Kept<Fields = any> {
	id: string
	kind: string
	revision: number
	/** The revision that the last change was made from. A tracker from before doesn't say it. */
	changed_from?: number
	made: { by: Author; at: number }
	changed: { by: Author; at: number }
	fields: Fields
	/** The tracker's row of changes that `revision` counts in, of a record out of a list. After a backup it is another one. */
	history?: string
}

export type State = "next" | "working" | "needs_user" | "done" | "failed"
export type Place = { folder: string } | { new_worktree: { of: string; branch?: string } }

export interface Task {
	project: string
	issue?: string
	goal: string
	agent?: string
	model?: { provider: string; id: string; effort?: string }
	permissions?: Mode
	place: Place
	check: string
	state: State
	session?: string
	commits?: string[]
	pull_requests?: string[]
	position: number
}

export interface Project {
	name: string
	directory: string
	state: "active" | "paused" | "finished"
}

/** Nobody answered, or not clearly. The change may be saved, and sending it again is safe. */
export class Unreachable extends Error {
	readonly unreachable = true
}
/** The same in the middle of something that is written down: the rest is done later by itself. */
export class Later extends Unreachable {
	readonly later = true
}
/** OpenCode loads this file once for each plugin that uses it, so `instanceof` can't tell what the shared manager threw. */
export const isUnreachable = (problem: unknown) => (problem as Unreachable | undefined)?.unreachable === true
export const isLater = (problem: unknown) => (problem as Later | undefined)?.later === true
/** The record has changed since. `now` is how it is, or nothing when it is gone. */
export class Conflict extends Error {
	constructor(
		message: string,
		readonly now?: Kept,
	) {
		super(message)
	}
}
/** It can't be done, and couldn't the next time. `message` is for an agent, and `user` says the same to the user. */
export class Refused extends Error {
	constructor(
		message: string,
		readonly user = message,
	) {
		super(message)
	}
}

const MOST = 100
/** At least so many events that are known already are read again with the new ones, */
const OVERLAP = 20
/** and all that say they happened after this long before the last look. Whoever writes an event chooses its time, and a new one
 * comes before all that name a later time. */
const LATE_MS = 60_000
/** How often a long list is read again that changed meanwhile. */
const TRIES = 5

export const newId = (kind: string) => `${kind}_${randomBytes(16).toString("hex")}`
/** The same words give the same id, so that something done again after a kill is done once. */
export const idOf = (kind: string, ...words: (string | number)[]) => `${kind}_${createHash("sha256").update(JSON.stringify(words)).digest("hex").slice(0, 32)}`

export const isUser = (author: Author) => author === "user"

export class Tracker {
	/** The lists of the last look, by their kind, with the change that they are from. */
	readonly #lists = new Map<string, { at: string; records: Kept[]; read: number }>()

	/** Hears of each task as it arrives, before anybody works with it. */
	saw: (task: Kept<Task>) => void = () => {}

	constructor(readonly path = join(dataFolder(), "tracker.json")) {}

	/** The tracker's name for the row of changes that its revisions count, as of the last look. After a backup is put back, it is
	 * another one, and the same numbers are used again. */
	history = ""

	get runs() {
		return existsSync(this.path)
	}

	/** The number of the last change. */
	async at(): Promise<string> {
		const { history, revision } = await this.#call<{ history: string; revision: number }>("tasks", "list", { kind: "project", limit: 1 })
		this.history = history
		return `${history} ${revision}`
	}

	async all<Fields>(kind: string): Promise<Kept<Fields>[]> {
		for (let tries = 1; ; tries++) {
			const at = await this.at()
			const known = this.#lists.get(kind)
			if (known?.at === at) return known.records
			const read = Date.now()
			// Events only ever get more, and there are many: every change would have all of them read again.
			const records = (kind === "event" && known?.at.split(" ")[0] === this.history && (await this.#readOn(kind, known.records, known.read))) || (await this.#read(kind))
			if (kind === "task") for (const record of records) this.saw(record as unknown as Kept<Task>)
			// Something changed while the parts came. Then one may be missing.
			const whole = records.length <= MOST || (await this.at()) === at
			if (!whole && tries < TRIES) continue
			if (whole) this.#lists.set(kind, { at, records, read })
			return records
		}
	}

	/** What is known with what came after it, by the times that the events name. `read` is when that was read. Nothing when the
	 * known end isn't where it was, because one was removed, or put in before it. What is new has to come into that end, or one
	 * that is removed before it could hide it. Only a change in an older one stays unseen, and nobody but its maker can make that. */
	async #readOn(kind: string, known: Kept[], read: number): Promise<Kept[] | undefined> {
		// The clock was set back, so what is new can be anywhere.
		if (Date.now() < read) return undefined
		const late = known.findIndex(({ fields }) => fields.at > read - LATE_MS)
		// From the last one before those: what is put in right behind it has to move something that is known.
		const from = Math.max(0, Math.min((late < 0 ? known.length : late) - 1, known.length - OVERLAP))
		const end = await this.#read(kind, from)
		const same = known.slice(from).every(({ id, revision }, at) => end[at]?.id === id && end[at].revision === revision)
		return same ? [...known.slice(0, from), ...end] : undefined
	}

	async #read(kind: string, from = 0): Promise<Kept[]> {
		const all: Kept[] = []
		for (let skip = from; ; ) {
			const { records, next, history } = await this.#call<{ history: string; records: Kept[]; next?: { skip: number } }>("tasks", "list", { kind, skip })
			all.push(...records.map((record) => ({ ...record, history })))
			if (!next) return all
			if (!(next.skip > skip)) throw new Unreachable("The tracker sends the same part of a list again.")
			skip = next.skip
		}
	}

	tasks() {
		return this.all<Task>("task")
	}

	async task(id: string) {
		return (await this.tasks()).find((task) => task.id === id)
	}

	/** The project in the folder `home`. */
	async project(home: string): Promise<Kept<Project>> {
		const found = (await this.all<Project>("project")).find(({ fields }) => fields.directory === home)
		if (!found) throw new Refused(`The tracker doesn't know the project in ${home}, and only the user can add it. Tell the user.`)
		return found
	}

	/** Makes or changes a record in the name of the agent of `session`. The same call twice changes it once. */
	async save<Fields>(session: string, id: string, revision: number, fields: Fields): Promise<Kept<Fields>> {
		const [kind] = id.split("_")
		// The number of the change says nothing without the row that it belongs to.
		if (this.history === "") await this.at()
		const saved = await this.#call<Kept<Fields>>(session, "save", { kind, id, revision, fields })
		if (kind === "task") this.saw(saved as unknown as Kept<Task>)
		return saved
	}

	async #call<Answer>(session: string, name: string, words: object): Promise<Answer> {
		let answer: { result?: { content: { text?: string }[]; isError?: boolean }; error?: { message: string } }
		try {
			// It proves first that it is the tracker, and gets the token only then.
			const { status, text } = await call(JSON.parse(readFileSync(this.path, "utf8")) as Access, JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: words, _meta: { "ai.opencode/sessionID": session } } }))
			if (status !== 200) throw new Error(`it answered ${status}`)
			answer = JSON.parse(text) as typeof answer
		} catch (problem) {
			const why = !this.runs ? "it isn't running" : problem instanceof Error ? problem.message : problem
			throw new Unreachable(`The tracker can't be reached: ${why}.`)
		}
		const text = answer.result?.content[0]?.text
		if (!answer.result || text === undefined) throw new Refused(`The tracker doesn't understand this: ${answer.error?.message ?? "it sent no answer"}`)
		if (!answer.result.isError) return JSON.parse(text) as Answer
		// A conflict ends with the record as it is now, if there is one (`call_tool` in tracker/src/tools.blood).
		const conflict = /^([\s\S]*?) ?Nothing was changed\.(?: This is how it is now: (\{[\s\S]*\}))?$/.exec(text)
		if (conflict) throw new Conflict(text, conflict[2] === undefined ? undefined : (JSON.parse(conflict[2]) as Kept))
		// What the disk says (`cause` and `broke` in tracker/src/sqlite.blood) can be otherwise in a moment.
		if (/It isn't known whether|The disk may be full or broken|Another program is using/.test(text)) throw new Unreachable(text)
		throw new Refused(text)
	}
}
