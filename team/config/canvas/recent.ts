// What "Recent" offers on the display: the files of the seven kinds that somebody made, the one that was changed last first.
//
// Three kinds of places are looked at:
// 1. `.projectile/new`, where everything new starts. All of it counts.
// 2. What an agent showed on a display, or what the user wrote in there. It counts wherever it is in the project.
// 3. The rest of the project. There only what has an ending of its own counts, such as a whiteboard, and not in folders for
//    tests. Documents and tables of data don't: a project is full of them, such as its README, and nobody made them to look at
//    here.
//
// Nobody waits for it: a search that takes longer goes on, and what is known until then is told.

import { constants } from "node:fs"
import { access, readdir, stat } from "node:fs/promises"
import { join } from "node:path"
import { FOLDER } from "../setups/made.ts"
import { inside } from "./files.ts"
import kinds from "./kinds.json"
import { Refusal } from "./layout.ts"
import { Repository } from "./repository.ts"
import type { Storage } from "./store.ts"

/** A file, for the window. */
export interface File {
	path: string
	/** Without its folder and its ending. */
	name: string
	/** One of kinds.json. */
	kind: string
	/** In milliseconds since 1970. */
	changed: number
}

export interface Listed {
	files: File[]
	/** The search goes on. */
	looking: boolean
	/** Not all of them are here. */
	more: boolean
}

/** Before the folder whose files were shown, in the storage. */
export const SHOWN = "shown:"
/** So many of them are remembered in each folder. */
const REMEMBERED = 200
/** The window gets at most so many files. */
const MOST = 500
/** And so many are looked at, which is far more than anybody makes. */
const CANDIDATES = 5000
/** How many at once. */
const AT_ONCE = 50
/** Without Git, so many entries of folders are looked at, those near the top first. */
const ENTRIES = 20_000
/** So long the window waits for the search. Its other questions wait behind this one. */
const WAITS_MS = 200
/** What was found longer ago is looked for again. */
const FRESH_MS = 5000

/** The kinds of which a project has many that nobody made on the display. */
const COMMON = ["document", "table of data"]
const TESTS = /(^|\/)(tests?|__tests__|testdata|fixtures)\//i

/** What kind of file `path` is, and its name without the ending. */
function known(path: string): { kind: string; name: string } | undefined {
	const last = path.slice(path.lastIndexOf("/") + 1)
	for (const { name: kind, endings } of kinds) {
		const ending = endings.find((ending) => last.toLowerCase().endsWith(ending))
		// A file with nothing but an ending is called by that.
		if (ending) return { kind, name: last.slice(0, -ending.length) || last }
	}
	return undefined
}

const isCommon = (path: string) => COMMON.includes(known(path)?.kind ?? "")
/** Whether a file somewhere in the project counts, whoever made it. */
const speaksForItself = (path: string) => known(path) !== undefined && !isCommon(path) && !TESTS.test(path)

const ENDINGS = kinds.filter(({ name }) => !COMMON.includes(name)).flatMap(({ endings }) => endings)

export class Recent {
	/** The search that runs or has ended, and when it did. */
	#search: { found: Promise<Listed>; ended?: number } | undefined
	/** What the last search found, whether somebody fetched it or not. */
	#last: Listed = { files: [], looking: false, more: false }
	/** The last change of what is remembered. The next one waits for it. */
	#turn: Promise<unknown> = Promise.resolve()

	constructor(
		readonly directory: string,
		private readonly storage: Storage,
		private readonly find: (directory: string) => Promise<Found> = search,
		private readonly waits = WAITS_MS,
		private readonly fresh = FRESH_MS,
	) {}

	async list(): Promise<Listed> {
		if (!this.#search || (this.#search.ended !== undefined && Date.now() - this.#search.ended > this.fresh)) {
			const search: { found: Promise<Listed>; ended?: number } = { found: this.#collect() }
			this.#search = search
			const ends = () => void (search.ended = Date.now())
			search.found.then((found) => {
				this.#last = found
				ends()
			}, ends)
		}
		const search = this.#search
		const found = await Promise.race([search.found, Bun.sleep(this.waits)]).catch((problem) => {
			this.#search = undefined
			throw problem
		})
		if (!found) return { ...this.#last, looking: true }
		// Told once. The next question looks again.
		if (this.#search === search) this.#search = undefined
		return found
	}

	/** An agent showed `path`, or the user wrote in it. */
	shown(path: string): Promise<void> {
		if (!known(path) || path.startsWith(`${FOLDER}/`)) return Promise.resolve()
		// To the front again, because the last ones are forgotten when there are too many.
		return this.#change((paths) => (paths[0] === path ? paths : [path, ...paths.filter((other) => other !== path)]))
	}

	/** The file or folder `from` is `to` now. */
	renamed(from: string, to: string): Promise<void> {
		return this.#change((paths) => {
			const moved = paths.map((path) => (path === from || path.startsWith(`${from}/`) ? to + path.slice(from.length) : path))
			return moved.some((path, at) => path !== paths[at]) ? [...new Set(moved)] : paths
		})
	}

	/** Forgets what was shown in folders that are gone, such as worktrees. */
	async forgetGone(): Promise<void> {
		let after: string | undefined
		do {
			const { entries, next } = await this.storage.scan({ prefix: SHOWN, ...(after !== undefined && { after }) })
			for (const { key } of entries) {
				const gone = await access(key.slice(SHOWN.length), constants.F_OK).then(
					() => false,
					(problem: NodeJS.ErrnoException) => problem.code === "ENOENT",
				)
				if (gone) await this.storage.remove(key)
			}
			after = next
		} while (after !== undefined)
	}

	async #shown(): Promise<string[]> {
		return ((await this.storage.get(SHOWN + this.directory)) as string[] | undefined) ?? []
	}

	#change(change: (paths: string[]) => string[]): Promise<void> {
		const turn = this.#turn.then(async () => {
			const before = await this.#shown()
			const after = change(before)
			if (after !== before) await this.storage.set(SHOWN + this.directory, after.slice(0, REMEMBERED))
		})
		this.#turn = turn.catch(() => {})
		return turn
	}

	async #collect(): Promise<Listed> {
		const [fresh, shown, project] = await Promise.all([walk(this.directory, FOLDER), this.#shown(), this.find(this.directory)])
		const made = fresh.paths.filter((path) => known(path) !== undefined)
		const all = [...new Set([...made, ...shown, ...project.paths.filter(speaksForItself)])]
		const files: File[] = []
		for (let at = 0; at < Math.min(all.length, CANDIDATES); at += AT_ONCE) {
			const some = await Promise.all(all.slice(at, Math.min(at + AT_ONCE, CANDIDATES)).map((path) => this.#file(path)))
			files.push(...some.filter((file) => file !== undefined))
		}
		files.sort((a, b) => b.changed - a.changed || (a.path < b.path ? -1 : 1))
		const more = !fresh.all || !project.all || all.length > CANDIDATES || files.length > MOST
		return { files: files.slice(0, MOST), looking: false, more }
	}

	/** The file, when the display can show it: what is gone isn't there, nor is what a link leads to outside of the project. */
	async #file(path: string): Promise<File | undefined> {
		try {
			const own = await inside(this.directory, path)
			const { mtimeMs } = await stat(join(this.directory, own))
			return { path: own, ...known(own)!, changed: Math.round(mtimeMs) }
		} catch (problem) {
			// What nobody may read can't be opened either.
			if (problem instanceof Refusal || ["ENOENT", "ENOTDIR", "EACCES", "ELOOP"].includes((problem as NodeJS.ErrnoException).code ?? "")) return undefined
			throw problem
		}
	}
}

interface Found {
	paths: string[]
	/** Whether everything was looked at. */
	all: boolean
}

/** The files of the project with an ending of their own: as Git knows them, or in the folders when there is no Git. */
async function search(directory: string): Promise<Found> {
	return (await new Repository(directory).ending(ENDINGS)) ?? (await walk(directory, ""))
}

/** Folders with what programs put there, which Git would leave out. */
const NOT_MADE = ["node_modules", "dist", "target"]

/** The files in the folder `from` and below it. No link is followed, and neither hidden folders nor those of programs are looked at. */
export async function walk(directory: string, from: string, most = ENTRIES): Promise<Found> {
	const paths: string[] = []
	let [folders, seen] = [[from], 0]
	while (folders.length > 0) {
		const below: string[] = []
		for (const folder of folders) {
			const entries = await readdir(join(directory, folder), { withFileTypes: true }).catch((problem: NodeJS.ErrnoException) => {
				if (["ENOENT", "ENOTDIR", "EACCES", "ELOOP"].includes(problem.code ?? "")) return []
				throw problem
			})
			for (const entry of entries) {
				if (++seen > most) return { paths, all: false }
				const path = folder === "" ? entry.name : `${folder}/${entry.name}`
				if (!entry.isDirectory()) paths.push(path)
				else if (!entry.name.startsWith(".") && !NOT_MADE.includes(entry.name)) below.push(path)
			}
		}
		folders = below
	}
	return { paths, all: true }
}
