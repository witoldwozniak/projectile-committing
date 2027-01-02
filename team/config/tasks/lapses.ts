// Requests for permission that the user doesn't answer. After a while this program denies them, so that the agent goes on with
// what doesn't need them. The user can still allow each one later: then the agent does it again, and the yes counts once, for
// exactly the same step. It only answers a question: what is forbidden stays forbidden, because every rule looks at the step anew.
//
// Agents have no way in here. What they asked is kept in memory, and only the words for the user are stored: after a restart a yes
// has the agent ask once more.

import { createHash } from "node:crypto"
import { readFile, stat } from "node:fs/promises"
import { resolve } from "node:path"

/** A request as OpenCode tells it (`permission.asked`). */
export interface Asked {
	id: string
	sessionID: string
	action: string
	resources: readonly string[]
	message?: string
	source?: { messageID: string; id: string }
}

/** One that was denied because nobody answered, in the words for the user. */
export interface Lapsed {
	id: string
	/** The conversation that asked, and the one above it that started it. Both are the same when it is no subagent. */
	session: string
	root: string
	action: string
	/** All of what it is about. */
	about: string
	/** Why it was asked for, when somebody said it. */
	why: string
	at: number
	/** Whether a yes can count for it as it stands there. Otherwise the agent asks once more. */
	same: boolean
}

/** What the window is told (format/tasks/requests.json). */
export interface Told {
	/** When each request that waits is denied. */
	waits: { id: string; until: number }[]
	denied: Lapsed[]
}

interface Call {
	tool: string
	input: unknown
}

interface Waiting {
	asked: Asked
	root: string
	/** For how long it could be seen, in milliseconds. */
	waited: number
}

/** A step that a yes counts for: what it is, and how the files were that it names. */
interface Step {
	key: string
	files: string
	/** When it was denied, by the clock that only goes forward. */
	at: number
}

interface Around {
	/** How long a request waits, in milliseconds. */
	limit(): number
	/** A clock that only goes forward, and the one of the day. */
	running(): number
	now(): number
	/** The conversation above `session` that nobody started, and the folder that `session` works in. */
	root(session: string): Promise<string>
	folder(session: string): Promise<string>
	/** Denies a request, with these words for the agent. `false`: it was answered already. */
	deny(session: string, request: string, words: string): Promise<boolean>
	/** Has the agent of `root` hear what the user decided. Throws when it can't go on. */
	decided(root: string, one: Lapsed, allowed: boolean, same: boolean): Promise<void>
	/** Whether the conversation `root` is still there to be answered. */
	isThere(root: string): Promise<boolean>
	keep(id: string, one: Lapsed | undefined): Promise<void>
	kept(): Promise<Lapsed[]>
	/** The window has to be told. */
	changed(told: Told): void
	words(denied: readonly Lapsed[]): string
	problem(problem: unknown): void
}

/** How often the time is looked at, and the most that one look adds: a computer that slept, or a clock that jumped, adds no more. */
export const TICK_MS = 1000
const MOST_MS = 5 * TICK_MS
/** A window says every ten seconds that it is there. */
export const SEEN_MS = 30_000
/** The window is told anew when the time at which a request is denied moved by this much. */
const MOVED_MS = 20_000
/** The most of a request that is shown. What is longer is asked for again. */
const LONGEST = 4000
/** Files that are longer are compared by their size and time. */
const LARGE = 4 * 1024 * 1024
/** As many words of a command are looked at as names of files. */
const WORDS = 400
/** In so many of the folders that it names. */
const FOLDERS = 5

/** What decides nothing about a step: an agent writes it a little differently each time. */
const ASIDE = new Set(["description", "timeout"])

export class Refusal extends Error {}

export class Lapses {
	readonly #waits = new Map<string, Waiting>()
	readonly #denied = new Map<string, Lapsed>()
	/** The steps of those that were denied here, by the ids of their requests. */
	readonly #steps = new Map<string, Step>()
	/** What the user allowed afterwards and nobody did yet, with the call that does it now. */
	readonly #allowed = new Map<string, { files: string; at: number; call?: string }>()
	readonly #calls = new Map<string, Call>()
	readonly #roots = new Map<string, string>()
	/** Those that are being denied, or answered by the user, right now. */
	readonly #busy = new Set<string>()
	/** What the window was told last: when each is denied. */
	#told = new Map<string, number>()
	#loaded: Promise<void> | undefined
	#last: number | undefined
	#seen: number | undefined
	/** When the user last did something, by the same clock. */
	#back = Number.NEGATIVE_INFINITY

	constructor(readonly around: Around) {}

	// What happens

	/** A window is open, so what waits can be seen. */
	async seen(): Promise<Told> {
		this.#seen = this.around.running()
		await this.#load()
		return this.told()
	}

	/** The user wrote or answered something, so they are back. */
	back() {
		this.#back = this.around.running()
	}

	async asked(asked: Asked) {
		const root = await this.#root(asked.sessionID)
		this.#waits.set(asked.id, { asked, root, waited: 0 })
		// The same again stands there as a request now.
		await this.#load()
		const { about } = this.#about(asked)
		for (const one of [...this.#denied.values()]) if (one.root === root && one.action === asked.action && one.about === about) await this.#forget(one.id)
		this.#tell()
	}

	/** A request is over. `allowed`: with a yes of the user. */
	async answered(id: string, allowed: boolean) {
		const waited = this.#waits.delete(id)
		if (waited && !this.#busy.has(id)) this.back()
		// Denied here at the same moment, and the user was faster.
		if (allowed && this.#denied.has(id)) await this.#forget(id)
		if (waited) this.#tell()
	}

	/** The run of a conversation is over, and its requests with it. OpenCode doesn't say that of each. */
	ended(session: string) {
		const gone = [...this.#waits].filter(([id, { asked }]) => asked.sessionID === session && !this.#busy.has(id))
		for (const [id] of gone) this.#waits.delete(id)
		if (gone.length > 0) this.#tell()
	}

	/** A tool is about to run. */
	begins({ sessionID, messageID, id }: { sessionID: string; messageID: string; id: string }, tool: string, input: unknown) {
		this.#calls.set(callOf(sessionID, messageID, id), { tool, input })
	}

	/** It ran, or didn't. A yes that it used is used up. */
	ends({ sessionID, messageID, id }: { sessionID: string; messageID: string; id: string }) {
		const call = callOf(sessionID, messageID, id)
		this.#calls.delete(call)
		for (const [key, allowed] of this.#allowed) if (allowed.call === call) this.#allowed.delete(key)
	}

	// What is decided about a step

	/** What a step gets that the user would be asked about: a yes that they gave afterwards, or words that it still waits for them.
	 * Nothing: they are asked. */
	async judge(asked: Omit<Asked, "id">): Promise<"allow" | { deny: string } | undefined> {
		if (!asked.source || (this.#allowed.size === 0 && this.#steps.size === 0)) return undefined
		const step = this.#key(asked, await this.#root(asked.sessionID))
		if (!step) return undefined
		const call = callOf(asked.sessionID, asked.source.messageID, asked.source.id)
		const allowed = this.#allowed.get(step)
		// Nobody did it for so long that the user may not think of it any more.
		if (allowed && allowed.call === undefined && this.around.running() - allowed.at > this.around.limit()) this.#allowed.delete(step)
		else if (allowed) {
			if (allowed.call === undefined) {
				// Before anything is waited for, so that no other call takes it too.
				allowed.call = call
				if ((await this.#files(asked)) !== allowed.files) {
					this.#allowed.delete(step)
					return undefined
				}
			}
			return allowed.call === call ? "allow" : undefined
		}
		for (const [id, { key, at }] of this.#steps) {
			const one = this.#denied.get(id)
			if (key === step && one && at > this.#back) return { deny: this.around.words([one]) }
		}
		return undefined
	}

	// The time

	/** Adds the time since the last look to all that wait, and denies what waited long enough. */
	async tick() {
		const now = this.around.running()
		const passed = Math.min(Math.max(now - (this.#last ?? now), 0), MOST_MS)
		this.#last = now
		if (this.#seen === undefined || now - this.#seen > SEEN_MS) return
		for (const waiting of this.#waits.values()) waiting.waited += passed
		const limit = this.around.limit()
		const late = [...this.#groups().values()].filter((group) => group.every(({ asked, waited }) => waited >= limit && !this.#busy.has(asked.id)))
		await Promise.all(late.map((group) => this.#lapse(group).catch(this.around.problem)))
		const told = this.#until()
		if ([...told].some(([id, until]) => Math.abs(until - (this.#told.get(id) ?? 0)) > MOVED_MS)) this.#tell()
	}

	/** OpenCode denies all requests of one message together. So they wait for the youngest of them. */
	#groups(): Map<string, Waiting[]> {
		return Map.groupBy(this.#waits.values(), ({ asked }) => `${asked.sessionID} ${asked.source?.messageID ?? asked.id}`)
	}

	async #lapse(group: Waiting[]) {
		const ids = group.map(({ asked }) => asked.id)
		for (const id of ids) this.#busy.add(id)
		try {
			const made: Lapsed[] = []
			for (const { asked, root } of group) {
				const { about, whole } = this.#about(asked)
				const key = this.#key(asked, root)
				if (key) this.#steps.set(asked.id, { key, files: await this.#files(asked), at: this.around.running() })
				made.push({ id: asked.id, session: asked.sessionID, root, action: asked.action, about, why: asked.message ?? "", at: this.around.now(), same: whole && key !== undefined })
			}
			// Written down first. Otherwise it would be denied without a word, when the server ends just then.
			for (const one of made.filter(({ id }) => this.#waits.has(id))) {
				this.#denied.set(one.id, one)
				await this.around.keep(one.id, one)
			}
			// Somebody answered one of them meanwhile, and the others still wait.
			const first = group.find(({ asked }) => this.#waits.has(asked.id))
			const done = first !== undefined && (await this.around.deny(first.asked.sessionID, first.asked.id, this.around.words(made)))
			if (!done) {
				for (const id of ids) await this.#forget(id)
				if (first) this.#waits.delete(first.asked.id)
			} else for (const id of ids) this.#waits.delete(id)
		} catch (problem) {
			// It still waits, and the next look tries again.
			for (const id of ids) await this.#forget(id)
			throw problem
		} finally {
			for (const id of ids) this.#busy.delete(id)
			this.#tell()
		}
	}

	// What the user does afterwards

	/** What was denied in the conversation `root` and its subagents, and waits for the user. */
	async open(root: string): Promise<Lapsed[]> {
		await this.#load()
		return [...this.#denied.values()].filter((one) => one.root === root)
	}

	/** The user says yes or no to one that was denied. */
	async answer(id: string, allow: boolean): Promise<Told> {
		await this.#load()
		this.back()
		const one = this.#denied.get(id)
		if (!one || this.#busy.has(id)) throw new Refusal("This was answered already.")
		this.#busy.add(id)
		const step = this.#steps.get(id)
		try {
			const same = allow && one.same && step !== undefined && (await this.#isSame(step, one))
			if (same) this.#allowed.set(step!.key, { files: step!.files, at: this.around.running() })
			try {
				// Before the agent hears it, so that it isn't taken for one that waits.
				await this.#forget(id)
				await this.around.decided(one.root, one, allow, same)
			} catch (problem) {
				if (same) this.#allowed.delete(step!.key)
				this.#denied.set(id, one)
				if (step) this.#steps.set(id, step)
				await this.around.keep(id, one)
				throw problem
			}
		} finally {
			this.#busy.delete(id)
			this.#tell()
		}
		return this.told()
	}

	/** Takes away what nobody can answer any more. */
	async look() {
		await this.#load()
		let gone = false
		for (const root of new Set([...this.#denied.values()].map((one) => one.root))) {
			if (await this.around.isThere(root)) continue
			for (const one of await this.open(root)) if (!this.#busy.has(one.id)) await this.#forget(one.id)
			gone = true
		}
		if (gone) this.#tell()
	}

	told(): Told {
		const until = this.#until()
		// One that is being denied right now isn't yet.
		const denied = [...this.#denied.values()].filter(({ id }) => !this.#busy.has(id))
		return { waits: [...until].map(([id, until]) => ({ id, until })), denied: denied.sort((a, b) => a.at - b.at) }
	}

	#until(): Map<string, number> {
		const [now, limit] = [this.around.now(), this.around.limit()]
		const all = new Map<string, number>()
		for (const group of this.#groups().values()) {
			const until = now + Math.max(0, ...group.map(({ waited }) => limit - waited))
			for (const { asked } of group) all.set(asked.id, Math.round(until))
		}
		return all
	}

	#tell() {
		this.#told = this.#until()
		this.around.changed(this.told())
	}

	/** What was denied before a restart. */
	#load(): Promise<void> {
		this.#loaded ??= (async () => {
			for (const one of await this.around.kept()) this.#denied.set(one.id, { ...one, same: false })
		})().catch((problem) => {
			this.#loaded = undefined
			throw problem
		})
		return this.#loaded
	}

	async #forget(id: string) {
		this.#steps.delete(id)
		if (this.#denied.delete(id)) await this.around.keep(id, undefined)
	}

	async #root(session: string): Promise<string> {
		const known = this.#roots.get(session)
		if (known) return known
		const root = await this.around.root(session)
		this.#roots.set(session, root)
		return root
	}

	// What a step is

	#callOf({ sessionID, source }: Omit<Asked, "id">): Call | undefined {
		return source && this.#calls.get(callOf(sessionID, source.messageID, source.id))
	}

	/** All of what a request is about, and whether that is the whole step. Somebody decides by it. */
	#about(asked: Omit<Asked, "id">): { about: string; whole: boolean } {
		const { action, resources, message } = asked
		const call = this.#callOf(asked)
		const named = resources.filter((resource) => resource !== "*").join("\n")
		const input = isRecord(call?.input) ? call.input : undefined
		const command = call?.tool === "shell" && typeof input?.command === "string" ? input.command : undefined
		const aside = new Set([...ASIDE, ...(command === undefined ? [] : ["command"])])
		const rest = input && Object.entries(input).filter(([name, value]) => !aside.has(name) && value !== undefined && !resources.includes(String(value)))
		const more = rest && rest.length > 0 ? JSON.stringify(Object.fromEntries(rest)) : ""
		const parts = action === "shell" && command !== undefined ? [command, more] : [named, command ?? "", more]
		const about = [...parts.filter(Boolean).join("\n")]
		// A change of a file isn't shown here. A script runs what it likes around the step, and something that runs by itself goes on.
		const known = call !== undefined && input !== undefined && action !== "edit" && call.tool !== "execute" && (call.tool === action || action === "external_directory" || action === "message_send")
		return { about: about.length > LONGEST ? `${about.slice(0, LONGEST).join("")}…` : about.join("") || message || action, whole: known && about.length <= LONGEST }
	}

	#key(asked: Omit<Asked, "id">, root: string): string | undefined {
		const call = this.#callOf(asked)
		if (!call || !isRecord(call.input)) return undefined
		const input = Object.entries(call.input).filter(([name, value]) => !ASIDE.has(name) && value !== undefined)
		return hash(JSON.stringify([root, call.tool, sorted(Object.fromEntries(input)), asked.action, asked.resources]))
	}

	async #isSame({ files }: Step, one: Lapsed) {
		return (await this.#filesIn(one.about, one.session)) === files
	}

	async #files(asked: Omit<Asked, "id">) {
		return this.#filesIn(this.#about(asked).about, asked.sessionID)
	}

	/** How the files are that `text` names, such as a script that a command runs. */
	async #filesIn(text: string, session: string): Promise<string> {
		const folder = await this.around.folder(session)
		const names = [...new Set(text.split(/[\s"'`=;|&()<>{},:]+/).filter(Boolean))].slice(0, WORDS)
		// A command can go to another folder first.
		const isFolder = async (name: string) => (await stat(resolve(folder, name)).catch(() => undefined))?.isDirectory() === true
		const folders = (await Promise.all(names.map(async (name) => ((await isFolder(name)) ? [resolve(folder, name)] : [])))).flat().slice(0, FOLDERS)
		const paths = [...new Set([folder, ...folders].flatMap((from) => names.map((name) => resolve(from, name))))]
		const each = paths.map(async (path) => {
			try {
				const info = await stat(path)
				if (!info.isFile()) return "no file"
				return info.size > LARGE ? `${info.size} ${info.mtimeMs}` : hash(await readFile(path))
			} catch {
				// Nothing is there, or nobody may read it. When that changes, it isn't the same any more.
				return "none"
			}
		})
		return hash(JSON.stringify(await Promise.all(each)))
	}
}

/** Some models count their calls from the start in each conversation, so the message belongs to it. */
const callOf = (session: string, message: string, id: string) => `${session} ${message} ${id}`

const hash = (what: string | Uint8Array) => createHash("sha256").update(what).digest("hex")

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value)

/** The same whatever order the names stand in. */
const sorted = (value: unknown): unknown => (Array.isArray(value) ? value.map(sorted) : isRecord(value) ? Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1)).map(([name, of]) => [name, sorted(of)]) : value)
