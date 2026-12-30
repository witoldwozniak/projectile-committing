// The setup that counts. It is in the memory of the server and in OpenCode's storage, and only a call of the window changes it,
// which needs the server's password. `setups.json` shows it to the user and to other programs of the app. When something else changes that
// file, nothing is taken over: it is written back, and what stood there is kept beside it until the user says what to do with it.
//
// - `setups.json`: what counts.
// - `setups.last.json`: what the user set last. It is another one only while a change from before the start waits for an answer.
// - `setups.outside.json`: what something else wrote. Only while it waits for an answer.
//
// The storage is put back too while the server runs. A program that runs as the user can still change both once the server is off,
// and then nobody notices. Only a sandbox would prevent that.

import { createHash } from "node:crypto"
import { closeSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, statSync, writeSync } from "node:fs"
import { dirname, join } from "node:path"
import { isDeepStrictEqual } from "node:util"
import { KNOWN, reaches, type Reach } from "./judge.ts"
import { shared } from "./ours.ts"
import { configFolder, empty, holds, parse, Problem, type Setup, type Setups, understood } from "./setup.ts"

/** Where OpenCode keeps something for a plugin. */
export interface Storage {
	get(key: string): Promise<unknown>
	set(key: string, value: any): Promise<unknown>
}

const KEY = "setup"

/** As it is stored. */
interface State {
	/** What the user set last. */
	mine: Setups
	/** What counts, when that is stricter until the user answers. */
	counts?: Setups
	/** What something else wrote. */
	outside?: string
	/** Each `.envrc` that the user allowed in the window, with the mark of its content. */
	envrcs: Record<string, string>
}

/** From the strictest on. */
const STRICT: Reach[] = ["never", "always_ask", "look_only", "freely"]
/** When something writes the file again and again, such as another server with this plugin, it isn't put back more often than this. */
const [OFTEN, WHILE] = [5, 60_000]
/** The storage is looked at so often. */
const OFTEN_STORED = 900

export const markOf = (content: string | Buffer) => createHash("sha256").update(content).digest("hex")

export class Kept {
	/** Grows with each change of what counts. */
	version = 0
	#state: State | undefined
	/** Why there is none: the file has a mistake in it, and nobody knows what stood there before. */
	#broken: Problem | undefined
	/** The files as they were written last. */
	#stamps: string | undefined
	#put: number[] = []
	/** When the storage was looked at last. */
	#stored = 0
	/** One change after the other. */
	#turn: Promise<unknown> = Promise.resolve()

	constructor(readonly path = join(configFolder(), "setups.json")) {}

	get #last() {
		return this.path.replace(/\.json$/, ".last.json")
	}
	get #outside() {
		return this.path.replace(/\.json$/, ".outside.json")
	}

	/** Reads it at the start of the server. Before that nothing counts, and whoever asks gets an error. */
	begin(storage: Storage) {
		return this.#next(async () => {
			if (this.#state) return
			const stored = (await storage.get(KEY)) as State | undefined | null
			const [now, last] = [read(this.path), read(this.#last)]
			const mine = stored?.mine ?? last?.setups ?? (now ? now.setups : empties())
			if (!mine) {
				this.#broken = now!.problem
				return
			}
			const state: State = { ...stored, mine: clean(mine), envrcs: stored?.envrcs ?? {} }
			if (now && !(now.setups && isDeepStrictEqual(clean(now.setups), clean(state.counts ?? state.mine)))) {
				state.outside = now.text
				// Until the user answers, nobody gets more than before, and nobody what isn't there any more.
				if (now.setups) state.counts = clean(stricter(state.counts ?? state.mine, now.setups))
			}
			await this.#set(storage, state)
		})
	}

	setups(): Setups {
		if (this.#broken) throw this.#broken
		if (!this.#state) throw new Problem("What agents have to work with wasn't read yet.")
		return this.#state.counts ?? this.#state.mine
	}

	/** What holds in the project in the folder `home`, and what is its own. */
	of(home: string) {
		return holds(this.setups(), home)
	}

	/** Looks whether something else changed the files or the storage, and puts them back. */
	look(storage: Storage) {
		return this.#next(async () => {
			// Each project asks. Once in a while is enough, and at the end.
			if (this.#state && Date.now() - this.#stored >= OFTEN_STORED) {
				this.#stored = Date.now()
				const wanted = json(this.#state)
				if (!isDeepStrictEqual(await storage.get(KEY), wanted)) await storage.set(KEY, wanted)
			}
			if (this.#broken) {
				const now = read(this.path)
				if (now && !now.setups) return
				this.#broken = undefined
				return this.#set(storage, { mine: now ? clean(now.setups!) : empties(), envrcs: {} })
			}
			if (!this.#state || this.#stamps === this.#stamp()) return
			const now = Date.now()
			this.#put = this.#put.filter((at) => now - at < WHILE)
			if (this.#put.length >= OFTEN) return
			this.#put.push(now)
			const found = read(this.path)
			const changed = found && !(found.setups && isDeepStrictEqual(clean(found.setups), clean(this.setups())))
			if (changed) await this.#set(storage, { ...this.#state, outside: found.text })
			else this.#write()
		})
	}

	/** Takes what the user set. `before` is what they saw when they did, so that no change of another window is lost. */
	take(storage: Storage, before: unknown, setups: unknown) {
		return this.#next(async () => {
			const [saw, wanted] = [before, setups].map((one) => clean(understood(one, "What the window sent")))
			if (!isDeepStrictEqual(saw, clean(this.setups()))) throw new Problem("What agents have to work with was changed elsewhere in the meantime. It shows here now, and your last change wasn't made.")
			await this.#set(storage, { mine: wanted!, envrcs: this.#state!.envrcs })
		})
	}

	/** Leaves it as the user set it, whatever something else wrote. */
	leave(storage: Storage) {
		return this.#next(async () => {
			this.#broken = undefined
			await this.#set(storage, { mine: this.#state?.mine ?? empties(), envrcs: this.#state?.envrcs ?? {} })
		})
	}

	/** Whether the user allowed this `.envrc` in the window, with just this content. */
	allows(file: string, content: Buffer) {
		return this.#state !== undefined && Object.hasOwn(this.#state.envrcs, file) && this.#state.envrcs[file] === markOf(content)
	}

	allow(storage: Storage, file: string, mark: string) {
		return this.#next(async () => {
			this.setups()
			await this.#set(storage, { ...this.#state!, envrcs: { ...this.#state!.envrcs, [file]: mark } })
		})
	}

	#next<T>(what: () => Promise<T>): Promise<T> {
		const done = this.#turn.then(what)
		this.#turn = done.catch(() => {})
		return done
	}

	/** Into the storage first: when the server ends in between, the user is asked, and nothing is lost. */
	async #set(storage: Storage, state: State) {
		await storage.set(KEY, json(state))
		this.#state = state
		this.version++
		this.#write()
	}

	#write() {
		const { mine, counts, outside } = this.#state!
		const files: [string, string | undefined][] = [
			[this.#outside, outside],
			[this.#last, text(mine)],
			[this.path, text(counts ?? mine)],
		]
		for (const [path, wanted] of files) {
			if (contentOf(path) === wanted) continue
			if (wanted === undefined) rmSync(path, { force: true })
			else write(path, wanted)
		}
		this.#stamps = this.#stamp()
	}

	#stamp() {
		return [this.path, this.#last, this.#outside]
			.map((path) => {
				const stat = statSync(path, { throwIfNoEntry: false })
				return stat ? `${stat.ino} ${stat.mtimeMs} ${stat.ctimeMs} ${stat.size}` : ""
			})
			.join("|")
	}
}

/** One for the whole server. */
export const kept = () => shared("kept", () => new Kept())

const json = (state: State): unknown => JSON.parse(JSON.stringify(state))
const empties = (): Setups => clean(understood({}, ""))
const text = (setups: Setups) => `${JSON.stringify(setups, null, 2)}\n`

function contentOf(path: string) {
	try {
		return readFileSync(path, "utf8")
	} catch (problem) {
		if ((problem as NodeJS.ErrnoException).code === "ENOENT") return undefined
		throw problem
	}
}

function read(path: string): { text: string; setups?: Setups; problem?: Problem } | undefined {
	const text = contentOf(path)
	if (text === undefined) return undefined
	try {
		return { text, setups: parse(text, path) }
	} catch (problem) {
		if (!(problem instanceof Problem)) throw problem
		return { text, problem }
	}
}

/** Beside the old one first, so that a crash leaves either the old one or the new one. Only the user can read it. */
function write(path: string, text: string) {
	mkdirSync(dirname(path), { recursive: true })
	const beside = `${path}.${process.pid}.new`
	rmSync(beside, { force: true })
	const to = openSync(beside, "wx", 0o600)
	try {
		writeSync(to, text)
		fsyncSync(to)
	} finally {
		closeSync(to)
	}
	renameSync(beside, path)
}

/** Without empty parts and in one order, so that two that say the same are the same. */
function clean(setups: Setups): Setups {
	const part = (setup: Setup): Setup => ({
		...empty(),
		...Object.fromEntries(
			Object.entries(setup)
				.filter(([, lines]) => lines !== undefined)
				.map(([name, lines]) => [name, name.startsWith("without_") ? [...(lines as string[])].sort() : lines])
				.filter(([name, lines]) => !(String(name).startsWith("without_") && (lines as string[]).length === 0)),
		),
	})
	const projects = Object.entries(setups.projects).map(([home, own]) => [home, part(own)] as const)
	const none = part(empty())
	return JSON.parse(JSON.stringify({ agents_token: setups.agents_token, general: part(setups.general), projects: Object.fromEntries(projects.filter(([, own]) => !isDeepStrictEqual(own, none))) }))
}

/** For each line the stricter of both: how far agents may go with a tool, which secrets they get, and which servers and skills are
 * on. All else stays as it is in `mine`. */
export function stricter(mine: Setups, now: Setups): Setups {
	const homes = [...new Set([...Object.keys(mine.projects), ...Object.keys(now.projects)])]
	const own = (setups: Setups, home: string) => (Object.hasOwn(setups.projects, home) ? setups.projects[home]! : empty())
	const less = (one: Reach, other: Reach) => STRICT[Math.min(STRICT.indexOf(one), STRICT.indexOf(other))]!
	/** A tool that nobody set and that isn't known has no limit of ours. */
	const far = (tools: Record<string, Reach>, name: string): Reach => reaches(tools).get(name) ?? "freely"
	const names = (...all: Record<string, unknown>[]) => [...new Set(all.flatMap((one) => Object.keys(one)))]
	const both = <T>(one: Record<string, T>, other: Record<string, T>, fits: (line: T, there: T | undefined) => boolean) => Object.fromEntries(Object.entries(one).filter(([name, line]) => fits(line, Object.hasOwn(other, name) ? other[name] : undefined)))
	const switches = (one: Record<string, boolean>, other: Record<string, boolean>) => Object.fromEntries(names(one, other).flatMap((name) => (one[name] === false || other[name] === false ? [[name, false]] : one[name] && other[name] ? [[name, true]] : [])))

	const general: Setup = {
		...mine.general,
		tools: Object.fromEntries(names(mine.general.tools, now.general.tools).map((name) => [name, less(far(mine.general.tools, name), far(now.general.tools, name))])),
		secrets: both(mine.general.secrets, now.general.secrets, (line, there) => line === there),
		servers: switches(mine.general.servers, now.general.servers),
		skills: switches(mine.general.skills, now.general.skills),
	}
	const projects = homes.map((home) => {
		const [here, there] = [own(mine, home), own(now, home)]
		const [before, after] = [holds(mine, home).all, holds(now, home).all]
		const secrets = both(here.secrets, after.secrets, (line, other) => line === other)
		// What a project does without stays away, also when its own line for it is gone.
		const without = names(before.secrets, general.secrets).filter((name) => before.secrets[name] === undefined || before.secrets[name] !== after.secrets[name])
		const setup: Setup = {
			...here,
			tools: Object.fromEntries(names(here.tools, there.tools).map((name) => [name, less(far(before.tools, name), far(after.tools, name))])),
			secrets,
			without_variables: [...new Set([...(here.without_variables ?? []), ...without.filter((name) => Object.hasOwn(general.secrets, name))])],
			servers: switches(before.servers, after.servers),
			skills: switches(before.skills, after.skills),
		}
		return [home, setup] as const
	})
	return { agents_token: mine.agents_token, general, projects: Object.fromEntries(projects) }
}
