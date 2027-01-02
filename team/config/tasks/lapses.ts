// Requests for permission that the user doesn't answer. After a while this program denies them, so that the agent goes on with
// what doesn't need them. The user can still allow each one later: then the agent does it again, and the yes counts once, for
// exactly the same step. It only answers a question: what is forbidden stays forbidden, because every rule looks at the step anew.
//
// Agents have no way in here. What they asked is kept in memory, and only the words for the user are stored: after a restart a yes
// has the agent ask once more.

import { createHash } from "node:crypto"
import { readFile, stat } from "node:fs/promises"
import { homedir } from "node:os"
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
	/** Where it would have run. */
	folder: string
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
	/** The one whose tools it uses. The conversation may be in another one by now. */
	folder: string
	/** A script makes it. Then no yes counts for it. */
	codemode: boolean
}

interface Waiting {
	asked: Asked
	root: string
	/** For how long it waits, in milliseconds. */
	waited: number
}

/** A step that a yes counts for: what it is, and how the files were that it names. */
interface Step {
	key: string
	files: Files
	/** Where it can name them. */
	texts: string[]
	folder: string
	/** When it was denied, by the clock that only goes forward. */
	at: number
}

/** How the files are that a step names, as one word for all. Without `sure` there may be more of them. */
interface Files {
	hash: string
	sure: boolean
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
/** The window is told anew when the time at which a request is denied moved by this much. */
const MOVED_MS = 20_000
/** The most of a request that is shown. What is longer is asked for again. */
const LONGEST = 4000
/** Files that are longer aren't compared. */
const LARGE = 4 * 1024 * 1024
/** As many words of a command are looked at as names of files. */
const WORDS = 400
/** In so many folders, its own among them. */
const FOLDERS = 6

/** What decides nothing about a command: an agent writes it a little differently each time. */
const ASIDE = new Set(["description", "timeout"])

export class Refusal extends Error {}

export class Lapses {
	readonly #waits = new Map<string, Waiting>()
	readonly #denied = new Map<string, Lapsed>()
	/** The steps of those that were denied here, by the ids of their requests. */
	readonly #steps = new Map<string, Step>()
	/** What the user allowed afterwards and nobody did yet, with the call that does it now. */
	readonly #allowed = new Map<string, { files: Files; at: number; call?: string }>()
	readonly #calls = new Map<string, Call>()
	readonly #roots = new Map<string, string>()
	/** Those that are being denied, or answered by the user, right now. */
	readonly #busy = new Set<string>()
	/** Those whose message was denied through them, until OpenCode says so, and the others that came to it meanwhile. */
	readonly #through = new Map<string, { message: string; session: string; along: string[] }>()
	/** What the window was told last: when each is denied. */
	#told = new Map<string, number>()
	#loaded: Promise<void> | undefined
	#last: number | undefined
	/** When the user last did something, by the same clock. */
	#back = Number.NEGATIVE_INFINITY

	constructor(readonly around: Around) {}

	// What happens

	/** What a window shows, also of what was denied before a restart. */
	async all(): Promise<Told> {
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
		const [{ about }, folder, key] = [this.#about(asked), await this.#folder(asked), this.#key(asked, root)]
		const isSame = (one: Lapsed) => {
			const step = this.#steps.get(one.id)
			if (step) return step.key === key
			return one.root === root && one.action === asked.action && one.folder === folder && one.about === about && about.length <= LONGEST
		}
		for (const one of [...this.#denied.values()]) if (isSame(one)) await this.#forget(one.id)
		this.#tell()
	}

	/** A request is over. `allowed`: with a yes of the user. */
	async answered(id: string, allowed: boolean) {
		const through = this.#through.get(id)
		this.#through.delete(id)
		// OpenCode denies all that wait in the message by now, also what came when this was already on its way.
		if (through && !allowed)
			for (const [other, waiting] of [...this.#waits])
				if (messageOf(waiting.asked) === through.message && !this.#busy.has(other)) {
					this.#waits.delete(other)
					through.along.push(other)
					await this.#note(waiting)
				}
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
		for (const [id, through] of this.#through) if (through.session === session && !this.#busy.has(id)) this.#through.delete(id)
		if (gone.length > 0) this.#tell()
	}

	/** A tool is about to run in `folder`. */
	begins({ sessionID, messageID, id }: { sessionID: string; messageID: string; id: string }, tool: string, input: unknown, folder: string, codemode: boolean) {
		this.#calls.set(callOf(sessionID, messageID, id), { tool, input, folder, codemode })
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
				if (!isEqual(await this.#files(asked), allowed.files)) {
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

	/** Adds the time since the last look to all that wait, and denies what waited long enough. Agents work without a window too, so
	 * the time counts whether or not one is open. */
	async tick() {
		const now = this.around.running()
		const passed = Math.min(Math.max(now - (this.#last ?? now), 0), MOST_MS)
		this.#last = now
		for (const waiting of this.#waits.values()) waiting.waited += passed
		const limit = this.around.limit()
		const late = [...this.#groups().values()].filter((group) => group.every(({ asked, waited }) => waited >= limit && !this.#busy.has(asked.id)))
		await Promise.all(late.map((group) => this.#lapse(group).catch(this.around.problem)))
		const told = this.#until()
		if ([...told].some(([id, until]) => Math.abs(until - (this.#told.get(id) ?? 0)) > MOVED_MS)) this.#tell()
	}

	/** OpenCode denies all requests of one message together. So they wait for the youngest of them. */
	#groups(): Map<string, Waiting[]> {
		return Map.groupBy(this.#waits.values(), ({ asked }) => messageOf(asked))
	}

	async #lapse(group: Waiting[]) {
		const ids = group.map(({ asked }) => asked.id)
		for (const id of ids) this.#busy.add(id)
		try {
			const made: Lapsed[] = []
			// Written down first. Otherwise it would be denied without a word, when the server ends just then.
			for (const waiting of group) if (this.#waits.has(waiting.asked.id)) made.push(await this.#note(waiting))
			// Somebody answered one of them meanwhile, and the others still wait.
			const first = group.find(({ asked }) => this.#waits.has(asked.id))?.asked
			const message = messageOf(group[0]!.asked)
			// Another one came to the message meanwhile, and would be denied with these. So they wait for it.
			if ([...this.#waits.values()].some(({ asked }) => messageOf(asked) === message && !ids.includes(asked.id))) return void (await this.#forgetAll(ids))
			const through = { message, session: group[0]!.asked.sessionID, along: [] as string[] }
			if (first) this.#through.set(first.id, through)
			const done = first !== undefined && (await this.around.deny(first.sessionID, first.id, this.around.words(made)))
			if (!done) {
				await this.#forgetAll([...ids, ...through.along])
				if (first) {
					this.#through.delete(first.id)
					this.#waits.delete(first.id)
				}
			} else for (const id of ids) this.#waits.delete(id)
		} catch (problem) {
			// It still waits, and the next look tries again.
			await this.#forgetAll(ids)
			throw problem
		} finally {
			for (const id of ids) this.#busy.delete(id)
			this.#tell()
		}
	}

	/** Writes down that one was denied. */
	async #note({ asked, root }: Waiting): Promise<Lapsed> {
		const { about, whole } = this.#about(asked)
		const [key, files, folder] = [this.#key(asked, root), await this.#files(asked), await this.#folder(asked)]
		if (key) this.#steps.set(asked.id, { key, files, texts: this.#texts(asked), folder: this.#callOf(asked)!.folder, at: this.around.running() })
		// The one above hears the yes, and does the step where it works itself.
		const isThere = (await this.around.folder(root)) === (this.#callOf(asked)?.folder ?? folder)
		const one = { id: asked.id, session: asked.sessionID, root, action: asked.action, folder, about, why: asked.message ?? "", at: this.around.now(), same: whole && key !== undefined && files.sure && isThere }
		this.#denied.set(one.id, one)
		await this.around.keep(one.id, one)
		return one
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

	async #forgetAll(ids: string[]) {
		for (const id of ids) await this.#forget(id)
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
		// Alone it says nothing that the input doesn't.
		const named = resources.length === 1 && resources[0] === "*" ? "" : resources.join("\n")
		const input = isRecord(call?.input) ? call.input : undefined
		const command = call?.tool === "shell" && typeof input?.command === "string" ? input.command : undefined
		const rest = input && Object.entries(input).filter(([name, value]) => !(command !== undefined && (name === "command" || ASIDE.has(name))) && value !== undefined)
		const more = rest && rest.length > 0 ? JSON.stringify(Object.fromEntries(rest)) : ""
		const parts = action === "shell" && command !== undefined ? [command, more] : [named, command ?? "", more]
		const about = [...parts.filter(Boolean).join("\n")]
		// A change of a file isn't shown here. A script runs what it likes around the step, and something that runs by itself goes on.
		const known = call !== undefined && input !== undefined && action !== "edit" && call.tool !== "execute" && !call.codemode && (call.tool === action || action === "external_directory" || action === "message_send")
		return { about: about.length > LONGEST ? `${about.slice(0, LONGEST).join("")}…` : about.join("") || message || action, whole: known && about.length <= LONGEST }
	}

	#key(asked: Omit<Asked, "id">, root: string): string | undefined {
		const call = this.#callOf(asked)
		if (!call || !isRecord(call.input)) return undefined
		const input = Object.entries(call.input).filter(([name, value]) => !(call.tool === "shell" && ASIDE.has(name)) && value !== undefined)
		return hash(JSON.stringify([root, call.folder, call.codemode, call.tool, sorted(Object.fromEntries(input)), asked.action, asked.resources]))
	}

	/** Whether all is still as it was when it was denied. */
	async #isSame({ files, folder, texts }: Step, { session }: Lapsed) {
		return (await this.around.folder(session)) === folder && isEqual(await this.#filesIn(texts, folder), files)
	}

	/** Where it runs. */
	async #folder(asked: Omit<Asked, "id">): Promise<string> {
		const call = this.#callOf(asked)
		if (!call) return this.around.folder(asked.sessionID)
		return call.tool === "shell" && isRecord(call.input) && typeof call.input.workdir === "string" ? resolve(call.folder, atHome(call.input.workdir)) : call.folder
	}

	#texts(asked: Omit<Asked, "id">): string[] {
		const call = this.#callOf(asked)
		// What is told to another agent runs nothing.
		if (asked.action === "message_send") return []
		const input = call && isRecord(call.input) ? Object.entries(call.input).filter(([name]) => !(call.tool === "shell" && ASIDE.has(name))).map(([, value]) => value) : []
		return stringsIn(input)
	}

	async #files(asked: Omit<Asked, "id">): Promise<Files> {
		const call = this.#callOf(asked)
		return call ? this.#filesIn(this.#texts(asked), call.folder) : { hash: "", sure: false }
	}

	/** How the files are that `texts` name, such as a script that a command runs. */
	async #filesIn(texts: readonly string[], folder: string): Promise<Files> {
		const each = texts.map(namesIn)
		const names = [...new Set(each.flatMap(({ names }) => names))]
		let sure = each.every(({ sure }) => sure) && names.length <= WORDS
		names.splice(WORDS)
		// A command can go to another folder first, and from there to the next.
		const folders = new Set([folder])
		for (const from of folders)
			for (const name of names) {
				const path = resolve(from, name)
				if (folders.has(path) || (await stat(path).catch(() => undefined))?.isDirectory() !== true) continue
				if (folders.size < FOLDERS) folders.add(path)
				else sure = false
			}
		const paths = [...new Set([...folders].flatMap((from) => names.map((name) => resolve(from, name))))]
		const files = paths.map(async (path) => {
			try {
				const info = await stat(path)
				if (!info.isFile()) return "no file"
				if (info.size <= LARGE) return hash(await readFile(path))
				sure = false
				return "large"
			} catch (problem) {
				// Nothing is there. When that changes, it isn't the same any more.
				if (!["ENOENT", "ENOTDIR", "ENAMETOOLONG"].includes((problem as NodeJS.ErrnoException).code ?? "")) sure = false
				return "none"
			}
		})
		return { hash: hash(JSON.stringify(await Promise.all(files))), sure }
	}
}

/** What in a text can name a file, and whether that is all: what a shell would still work out isn't known here. */
function namesIn(text: string): { names: string[]; sure: boolean } {
	const known = text.replace(/\$(?:HOME\b|\{HOME\})/g, () => homedir()).replace(/(?<=^|[\s"'=:])~(?=\/|[\s"']|$)/g, () => homedir())
	const quoted = [...known.matchAll(/"([^"]*)"|'([^']*)'/g)]
	const joined = quoted.some(({ index, 0: all }) => /[^\s=;|&()<>,:{}]/.test(known[index - 1] ?? " ") || /[^\s;|&()<>,:{}]/.test(known[index + all.length] ?? " "))
	const open = /["']/.test(known.replace(/"[^"]*"|'[^']*'/g, ""))
	// Without a folder, or with "-", it goes where nobody sees here.
	const goes = /(?:^|[\s;&|(])(?:popd|(?:cd|pushd)\s*(?:$|[\n;&|)]|-))/.test(known)
	const unknown = /[*?[\]\\$`]|\{[^{}]*(?:,|\.\.)[^{}]*\}|(?:^|[\s"'=:])~[^/\s]|\bHOME=/.test(known)
	const names = [known.trim(), ...quoted.map(([, double, single]) => double ?? single ?? ""), ...known.split(/[\s"'`=;|&()<>{},:]+/), ...known.split(/[\s"'`;|&()<>]+/)]
	return { names: names.filter((name) => name !== "" && !name.includes("\n") && !name.includes("\0")), sure: !joined && !open && !goes && !unknown }
}

const atHome = (path: string) => path.trim().replace(/^~(?=\/|$)/, () => homedir())

const stringsIn = (value: unknown): string[] => (typeof value === "string" ? [value] : typeof value === "object" && value !== null ? Object.values(value).flatMap(stringsIn) : [])

/** Two that aren't known for sure are never the same. */
const isEqual = (one: Files, other: Files) => one.sure && other.sure && one.hash === other.hash

/** OpenCode denies all that wait in the same message of an agent together. */
const messageOf = ({ sessionID, source, id }: Asked) => `${sessionID} ${source?.messageID ?? id}`

/** Some models count their calls from the start in each conversation, so the message belongs to it. */
const callOf = (session: string, message: string, id: string) => `${session} ${message} ${id}`

const hash = (what: string | Uint8Array) => createHash("sha256").update(what).digest("hex")

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value)

/** The same whatever order the names stand in. */
const sorted = (value: unknown): unknown => (Array.isArray(value) ? value.map(sorted) : isRecord(value) ? Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1)).map(([name, of]) => [name, sorted(of)]) : value)
