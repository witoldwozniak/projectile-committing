// New files on the display are temporary (docs/plan.md, "Files made on the display"). They start in a folder that Git
// doesn't see, and go to the project's trash when the conversation they were made in has ended. The window tells the user, and
// some days after they said that they know, the files are deleted there. Until then the user can take one back, and at any time a file can be kept, which moves it into the project.

import { randomBytes } from "node:crypto"
import { constants, type Dirent } from "node:fs"
import { copyFile, cp, link, lstat, mkdir, readdir, readFile, realpath, rename, rm, rmdir, unlink, writeFile } from "node:fs/promises"
import { basename, dirname, extname, join, relative, resolve, sep } from "node:path"
import { FOLDER, made } from "../setups/made.ts"
import { inside, isIn } from "./files.ts"
import kinds from "./kinds.json"
import { Refusal } from "./layout.ts"
import { kindOf, print, Repository } from "./repository.ts"
import type { Storage } from "./store.ts"

const TRASH = ".projectile/trash"
/** Beside each file in the trash: where it came from. */
const ABOUT = "about.json"
const DAY = 24 * 60 * 60_000
/** Before the name of what is stored here. Canvases are stored by the id of their session, which never begins like this. */
export const MADE = "made:"

/** A new file, and the conversation that it belongs to. */
interface Made {
	/** The folder of the conversation, which may be a worktree. */
	directory: string
	/** The project's main folder. The trash is there, because a worktree is removed with all that is in it. */
	home: string
	path: string
	session: string
	/** Whether OpenCode has known the conversation. It begins with its first message, and has a display before that. */
	began: boolean
}

interface About extends Made {
	/** When it was put there, in milliseconds since 1970. */
	at: number
	/** When the user said that they know of it. Without that it is never deleted. */
	told?: number
	/** The user threw it away, so nothing but the user brings it back, and then to where it was. */
	thrown?: Thrown
}

/** What is needed to put back what the user threw away. */
export interface Thrown {
	/** What stands in its place since: the last committed version. Without it, there was nothing after that. */
	committed?: string
	/** What Git had noted for the next commit: the mode and the number of the content. `null`: nothing. */
	noted?: string | null
}

/** A file in the trash, for the window. */
export interface Trashed {
	id: string
	path: string
	/** When it is deleted. Not before the user knows of it. */
	until?: number
}

/** A new file, for the window. */
export interface New {
	path: string
	/** Which issue or report leads to it. It stays because of that. */
	linked?: string
}

/** What is asked of OpenCode and the tracker. */
export interface World {
	/** Whether the conversation goes on, or was put away, or the one that started it was. OpenCode knows neither one that was
	 * deleted nor one whose first message wasn't sent yet. */
	stands(session: string): Promise<"goes on" | "ended" | "unknown">
	/** Another conversation in `directory` that has `path` on its display and wasn't put away. */
	heir(directory: string, path: string): Promise<string | undefined>
	/** The issues and reports of the project in the folder `home`: what to call each, and what it says. It throws when the
	 * tracker can't be asked. */
	written(home: string): Promise<{ name: string; text: string }[]>
}

export const isNew = (path: string) => path.startsWith(`${FOLDER}/`)

export class Trash {
	/** The last thing that was done. The next waits for it: two at once could move the same file. */
	#last: Promise<unknown> = Promise.resolve()

	constructor(
		readonly directory: string,
		readonly home: string,
		readonly days: number,
		private readonly storage: Storage,
		private readonly world: World,
	) {}

	/** `session` shows `path`. The first one that shows a new file is the one that it was made in. */
	made(session: string, path: string): Promise<void> {
		return this.#inTurn(async () => {
			if (!isNew(path) || (await this.storage.get(this.#key(path)))) return
			await this.#belongs(session, path)
		})
	}

	/** `session` was deleted, so it had begun. */
	deleted(session: string): Promise<void> {
		return this.#inTurn(async () => {
			for (const [key, made] of await this.#all()) if (made.session === session) await this.storage.set(key, { ...made, began: true })
		})
	}

	/** Puts what was left behind into the trash, and deletes what has been there long enough. */
	sweep(now = Date.now()): Promise<void> {
		return this.#inTurn(async () => {
			for (const { id, about } of await this.#thrown())
				if (about.thrown) {
					if (about.at + this.days * DAY <= now) await rm(join(this.home, TRASH, id), { recursive: true, force: true })
				} else if ((await this.world.stands(about.session)) === "goes on") await this.#return(id, about, about.session, about.directory)
				else if (about.told !== undefined && about.told + this.days * DAY <= now) await this.#delete(id, about, now)
			for (const [key, made] of await this.#all()) {
				const file = join(made.directory, made.path)
				if (!(await isThere(file))) {
					await this.storage.remove(key)
					continue
				}
				const stands = await this.world.stands(made.session)
				if (stands === "goes on") {
					if (!made.began) await this.storage.set(key, { ...made, began: true })
					continue
				}
				// One that never began may be open in a window now. When nobody has touched the file for so long, it was given up.
				if (stands === "unknown" && !made.began && (await lstat(file)).mtimeMs + this.days * DAY > now) continue
				const heir = await this.world.heir(made.directory, made.path)
				if (heir) {
					await this.storage.set(key, { ...made, session: heir, began: false })
					continue
				}
				const link = leads(await this.world.written(made.home), made.path)
				if (link) {
					// The link leads there from the project's main folder too, and a worktree can go.
					if (!link.text.includes(file) && (await isInWorktree(made))) await this.#bringHome(key, made)
					continue
				}
				if ((await this.#throwAway(made, now)) !== undefined) await this.storage.remove(key)
			}
		})
	}

	/** The project's trash, the newest first, and the new files of this folder. */
	async list(): Promise<{ folder: string; days: number; files: Trashed[]; new: New[] }> {
		const all = (await this.#thrown()).toSorted((a, b) => b.about.at - a.about.at)
		const files = all.map(({ id, about: { path, told } }) => ({ id, path, ...(told !== undefined && { until: told + this.days * DAY }) }))
		return { folder: join(this.home, TRASH), days: this.days, files, new: await this.#new() }
	}

	async #new(): Promise<New[]> {
		const paths = made(this.directory)
		// Without the tracker nobody can say why one stays, and all of them do.
		const written = paths.length === 0 ? [] : await this.world.written(this.home).catch(() => [])
		return paths.map((path) => {
			const linked = leads(written, path)?.name
			return { path, ...(linked !== undefined && { linked }) }
		})
	}

	/** Moves a file out of its worktree to the same place in the project's main folder, unless there is one already. */
	async #bringHome(key: string, made: Made) {
		const folder = dirname(join(made.home, made.path))
		await mkdir(folder, { recursive: true })
		await hide(join(made.home, FOLDER))
		try {
			await place(join(made.directory, made.path), folder, basename(made.path), false)
		} catch (problem) {
			if (problem instanceof Refusal || (problem as NodeJS.ErrnoException).code === "ENOENT") return
			throw problem
		}
		await this.storage.set(this.#key(made.path, made.home), { ...made, directory: made.home })
		await this.storage.remove(key)
	}

	/** The user knows of these files, so their days begin. */
	told(ids: string[], now = Date.now()): Promise<void> {
		return this.#inTurn(async () => {
			for (const { id, about } of await this.#thrown()) if (ids.includes(id) && about.told === undefined) await this.#tell(id, about, now)
		})
	}

	/** Takes a file out of the trash. It belongs to `session` then. Returns its path. */
	back(session: string, id: string): Promise<string> {
		return this.#inTurn(async () => {
			const thrown = (await this.#thrown()).find((one) => one.id === id)
			if (!thrown) throw new Refusal("That file isn't in the trash any more.")
			if (thrown.about.thrown) return this.#putBack(id, thrown.about, thrown.about.thrown)
			const path = await this.#return(id, thrown.about, session, this.directory)
			if (path === undefined) throw new Refusal("That file isn't in the trash any more.")
			return path
		})
	}

	/** The user throws away `path`, a file or a folder of the project. Returns the name of it in the trash. */
	throwAway(path: string): Promise<string> {
		return this.#inTurn(async () => {
			const from = await this.#own(path)
			if (!(await isThere(join(this.directory, from)))) throw new Refusal(`There is no ${JSON.stringify(path)} any more.`)
			return this.#throw(this.directory, from, {})
		})
	}

	/** Gives the file or folder `path` another name, in the same folder. Returns its new path. */
	rename(path: string, name: string): Promise<string> {
		return this.#inTurn(async () => {
			const from = await this.#own(path)
			const to = await this.#free(join(dirname(from), named(name)), join(this.directory, from))
			try {
				await rename(join(this.directory, from), join(this.directory, to))
			} catch (problem) {
				if ((problem as NodeJS.ErrnoException).code === "ENOENT") throw new Refusal(`There is no ${JSON.stringify(path)} any more.`)
				throw problem
			}
			return to.split(sep).join("/")
		})
	}

	/** Makes the folder `name` in the folder `path`. Returns its path. */
	makeFolder(path: string, name: string): Promise<string> {
		return this.#inTurn(async () => {
			const above = path === "" ? "" : await this.#own(path)
			const to = await this.#free(join(above, named(name)))
			await mkdir(join(this.directory, to)).catch((problem: NodeJS.ErrnoException) => {
				if (problem.code === "ENOENT" || problem.code === "ENOTDIR") throw new Refusal(`There is no folder ${JSON.stringify(path)} any more.`)
				throw problem
			})
			return to.split(sep).join("/")
		})
	}

	/** `path`, when nothing has that name. Where capitals make no difference, `except` can get other ones. */
	async #free(path: string, except?: string): Promise<string> {
		const file = join(this.directory, await this.#own(path))
		const [there, old] = [await identity(file), except && (await identity(except))]
		if (there && there !== old) throw taken(basename(path))
		return path
	}

	/** The user takes back what changed in the file `path` since the last commit. What was there goes to the trash. Returns its name
	 * there, or nothing when the file was gone. The path begins in the repository, as Git tells it. */
	discard(path: string): Promise<string | undefined> {
		return this.#inTurn(async () => {
			const git = new Repository(this.directory)
			const root = await git.root()
			const file = join(root, path)
			if (path === "" || !isIn(root, file) || (await this.#isLinked(root, dirname(file)))) throw new Refusal(`${JSON.stringify(path)} is outside the project ${root}.`)
			// The Git of this folder knows nothing of a file in there, so it would go away as a new one.
			if (await isInAnother(root, file)) throw new Refusal(`${JSON.stringify(path)} is in a repository of its own. It can only be discarded there, such as with \`git restore\` in a terminal.`)
			const there = await kindOf(file)
			if (there === "folder") throw new Refusal(`${JSON.stringify(path)} is a folder. Only what changed in a file can be discarded.`)
			const committed = await git.committed(path)
			if (!there && !committed) throw new Refusal(`Nothing changed in ${JSON.stringify(path)} any more.`)
			if (committed) await git.checked(path)
			const noted = await git.noted(path)
			// Where Git puts another one in its place, it stays until then: whoever reads it meanwhile has to find one.
			const id = there && (await this.#throw(root, path, { noted }, committed ? copy : move))
			try {
				await git.restore(path, committed)
				if (id && committed) await this.#note(id, { noted, committed: await print(file) })
			} catch (problem) {
				// Rather as before than half of it.
				if (id) await this.#putBack(id, (await this.#thrown()).find((one) => one.id === id)!.about, { noted, ...((await isThere(file)) && { committed: await print(file) }) })
				throw problem
			}
			return id || undefined
		})
	}

	/** Puts something that the user threw away back to where it was. */
	async #putBack(id: string, about: About, { committed, noted }: Thrown): Promise<string> {
		const [from, to] = [join(this.home, TRASH, id), join(about.directory, about.path)]
		if (!(await isThere(about.directory))) throw new Refusal(`The folder ${about.directory} isn't there any more. The file is in ${from}.`)
		if (await isThere(to)) {
			// Whatever somebody wrote since would be lost.
			if (committed === undefined || (await print(to)) !== committed) throw new Refusal(`${JSON.stringify(about.path)} was changed since. What was there before is in ${from}.`)
			await unlink(to)
		}
		await mkdir(dirname(to), { recursive: true })
		await move(join(from, "file"), to)
		if (noted !== undefined) await new Repository(about.directory).note(about.path, noted)
		await rm(from, { recursive: true, force: true })
		return about.path
	}

	/** The path of something in the project that the user may throw away, whether a link or not. */
	async #own(path: string): Promise<string> {
		const file = resolve(this.directory, path)
		if (!isIn(this.directory, file) || (await this.#isLinked(this.directory, dirname(file)))) throw new Refusal(`${JSON.stringify(path)} is outside the project ${this.directory}.`)
		const own = relative(this.directory, file).split(sep).join("/")
		if ([".git", ".projectile"].includes(own.split("/")[0]!)) throw new Refusal(`${JSON.stringify(path)} belongs to ${own.startsWith(".git") ? "Git" : "this app"}, and the project needs it.`)
		return own
	}

	/** Whether a link on the way to `folder` leads out of `root`. */
	async #isLinked(root: string, folder: string): Promise<boolean> {
		let there = folder
		while (!(await isThere(there))) there = dirname(there)
		const [real, whole] = await Promise.all([realpath(there), realpath(root)])
		return real !== whole && !isIn(whole, real)
	}

	async #throw(directory: string, path: string, thrown: Thrown, how = move): Promise<string> {
		const now = Date.now()
		// It belongs to no conversation: the user threw it away, wherever they were.
		const id = await this.#throwAway({ directory, home: this.home, path, session: "", began: true }, now, thrown, how)
		if (!id) throw new Refusal(`There is no ${JSON.stringify(path)} any more.`)
		return id
	}

	async #note(id: string, thrown: Thrown) {
		const about = (await this.#thrown()).find((one) => one.id === id)!.about
		await this.#keepAbout(id, { ...about, thrown })
	}

	/** Moves a new file into the project, to `as` or under its own name into the project's folder. Returns where it is. */
	keep(path: string, as?: string): Promise<string> {
		return this.#inTurn(async () => {
			const from = await inside(this.directory, path)
			if (!isNew(from)) throw new Refusal(`${JSON.stringify(path)} is in the project already. Only what is in ${FOLDER} is temporary.`)
			const target = as === undefined ? basename(from) : relative(this.directory, resolve(this.directory, as))
			const parts = target.split(sep)
			if (/\p{Cc}/u.test(target)) throw new Refusal(`${JSON.stringify(as ?? path)} has a character in it that can't be read. Name another place.`)
			if (!isIn(this.directory, join(this.directory, target))) throw new Refusal(`${JSON.stringify(as)} is outside the project ${this.directory}.`)
			// Programs keep their own files there, and agents their instructions. An agent that may not write those can't this way.
			if (parts.some((part) => part.startsWith("."))) throw new Refusal(`Nothing is kept under a name that begins with a dot, as in ${JSON.stringify(target)}.`)
			const ending = kinds.flatMap(({ endings }) => endings).find((ending) => from.endsWith(ending)) ?? extname(from)
			if (!target.endsWith(ending)) throw new Refusal(`It has to stay a file with ${JSON.stringify(ending)} at its end, or it can't be opened as before.`)
			const folder = await this.#folder(dirname(join(this.directory, target)))
			// A name that somebody chose is taken as it is. Of its own names, the next free one.
			const [isFree, name] = [as === undefined, basename(target)]
			if (!isFree && (await isThere(join(folder, name)))) throw taken(name)
			const kept = await this.#claim(from, (file) => place(file, folder, name, isFree))
			await this.storage.remove(this.#key(from))
			return join(dirname(target), kept).split(sep).join("/")
		})
	}

	/** Takes a new file away for `work`, so that no other plugin moves it meanwhile. If it ends here, or `work` fails, it is still
	 * one of the new files. */
	async #claim<T>(path: string, work: (file: string) => Promise<T>): Promise<T> {
		const [from, folder] = [join(this.directory, path), join(this.directory, FOLDER, `keeping-${randomBytes(6).toString("hex")}`)]
		const file = join(folder, basename(path))
		await mkdir(folder)
		try {
			await rename(from, file)
			return await work(file).catch(async (problem) => {
				await place(file, dirname(from), basename(path), true)
				throw problem
			})
		} catch (problem) {
			if ((problem as NodeJS.ErrnoException).code === "ENOENT") throw new Refusal(`There is no file ${JSON.stringify(path)} any more. It may be in the trash.`)
			throw problem
		} finally {
			// Only an empty one: what couldn't go back stays there.
			await rmdir(folder)
		}
	}

	#key(path: string, directory = this.directory) {
		return `${MADE}${JSON.stringify([directory, path])}`
	}

	async #belongs(session: string, path: string, directory = this.directory) {
		const began = (await this.world.stands(session)) !== "unknown"
		await this.storage.set(this.#key(path, directory), { directory, home: this.home, path, session, began } satisfies Made)
	}

	async #all(): Promise<[string, Made][]> {
		const keys: string[] = []
		let after: string | undefined
		do {
			const { entries, next } = await this.storage.scan({ prefix: MADE, ...(after !== undefined && { after }) })
			keys.push(...entries.map(({ key }) => key))
			after = next
		} while (after !== undefined)
		const all = await Promise.all(keys.map(async (key) => [key, (await this.storage.get(key)) as Made | undefined] as const))
		return all.filter((one): one is [string, Made] => one[1] !== undefined)
	}

	/** `folder` in the project, made when it isn't there. No link may lead out of the project on the way. */
	async #folder(folder: string, directory = this.directory): Promise<string> {
		let there = folder
		while (!(await isThere(there))) there = dirname(there)
		const [root, real] = await Promise.all([realpath(directory), realpath(there)])
		if (real !== root && !isIn(root, real)) throw new Refusal(`${JSON.stringify(folder)} is outside the project ${directory}.`)
		await mkdir(folder, { recursive: true }).catch((problem: NodeJS.ErrnoException) => {
			if (problem.code === "EEXIST" || problem.code === "ENOTDIR") throw new Refusal(`${JSON.stringify(there)} is no folder.`)
			throw problem
		})
		return folder
	}

	/** Returns its name in the trash. `""`: another plugin was faster. `undefined`: it can't go there. */
	async #throwAway(made: Made, now: number, thrown?: Thrown, how = move): Promise<string | undefined> {
		// Without its project there is nowhere to put it, and nobody would look for it there.
		if (!(await isThere(made.home))) return undefined
		const id = `${new Date(now).toISOString().slice(0, 10)}-${randomBytes(6).toString("hex")}`
		const folder = join(made.home, TRASH, id)
		await mkdir(folder, { recursive: true })
		await hide(join(made.home, TRASH))
		// First where it came from: a file that nobody knows anything about would stay there for good.
		await writeFile(join(folder, ABOUT), JSON.stringify({ ...made, at: now, ...(thrown && { thrown, told: now }) } satisfies About))
		try {
			await how(join(made.directory, made.path), join(folder, "file"))
		} catch (problem) {
			await rm(folder, { recursive: true })
			// OpenCode has this plugin once for each folder, and another one was faster.
			if ((problem as NodeJS.ErrnoException).code === "ENOENT") return ""
			throw problem
		}
		return id
	}

	/** Deletes a file for good, unless something needs it now. When nobody can say, its days begin anew. */
	async #delete(id: string, about: About, now: number) {
		let needed: string | undefined
		try {
			needed = await this.world.heir(about.directory, about.path)
			if (!needed && leads(await this.world.written(about.home), about.path)) needed = about.session
		} catch (problem) {
			console.error(`canvas: ${about.path} stays in the trash for another ${this.days} days, because nobody can say whether it is still needed:`, problem)
			return this.#tell(id, about, now)
		}
		if (needed) await this.#return(id, about, needed, about.directory)
		else await rm(join(this.home, TRASH, id), { recursive: true, force: true })
	}

	#tell(id: string, about: About, now: number) {
		return this.#keepAbout(id, { ...about, told: now })
	}

	async #keepAbout(id: string, about: About) {
		const [file, next] = [join(this.home, TRASH, id, ABOUT), join(this.home, TRASH, id, `${ABOUT}.next`)]
		// Whole or not at all: without it, nobody would find the file again.
		await writeFile(next, JSON.stringify(about))
		await rename(next, file)
	}

	/** Back to the new files of `to`, or to those of the main folder when `to` is gone, such as a worktree. Returns its path
	 * there, or nothing when another plugin was faster. */
	async #return(id: string, about: About, session: string, to: string): Promise<string | undefined> {
		const directory = (await isThere(to)) ? to : this.home
		const folder = join(directory, FOLDER)
		await this.#folder(folder, directory)
		await hide(folder)
		// Only one can take it, under a name of its own. If it ends here, that one is in the trash like any other.
		const from = join(this.home, TRASH, `${id}-${randomBytes(3).toString("hex")}`)
		try {
			await rename(join(this.home, TRASH, id), from)
		} catch (problem) {
			if ((problem as NodeJS.ErrnoException).code === "ENOENT") return undefined
			throw problem
		}
		const name = await place(join(from, "file"), folder, basename(about.path), true)
		const path = `${FOLDER}/${name}`
		await this.#belongs(session, path, directory)
		await rm(from, { recursive: true, force: true })
		return path
	}

	async #thrown(): Promise<{ id: string; about: About }[]> {
		const folder = join(this.home, TRASH)
		const all = await readdir(folder, { withFileTypes: true }).catch((problem: NodeJS.ErrnoException): Dirent[] => {
			if (problem.code === "ENOENT") return []
			throw problem
		})
		const read = async ({ name: id }: Dirent) => {
			// Whatever else somebody put there isn't ours to show or to delete.
			const about = await readFile(join(folder, id, ABOUT), "utf8").then(JSON.parse, () => undefined).catch(() => undefined)
			return typeof about?.at === "number" && typeof about.path === "string" && (await isThere(join(folder, id, "file"))) ? [{ id, about: about as About }] : []
		}
		return (await Promise.all(all.filter((one) => one.isDirectory()).map(read))).flat()
	}

	#inTurn<T>(work: () => Promise<T>): Promise<T> {
		const turn = this.#last.then(work)
		this.#last = turn.catch(() => {})
		return turn
	}
}

/** The first of `written` that has the path of a new file in it, as it is or as a link has it. */
function leads(written: { name: string; text: string }[], path: string) {
	return written.find(({ text }) => [path, encodeURI(path)].some((one) => text.includes(one)))
}

/** The name of a file or folder as the user typed it. */
function named(name: string): string {
	const given = name.trim()
	if (given === "" || given === "." || given === "..") throw new Refusal("It needs a name.")
	if (/[/\\]|\p{Cc}/u.test(given)) throw new Refusal(`${JSON.stringify(given)} can't be a name: it has a slash or a character that can't be read.`)
	return given
}

/** Which file a path leads to, a link itself and not what is behind it. */
async function identity(path: string): Promise<string | undefined> {
	try {
		const { dev, ino } = await lstat(path, { bigint: true })
		return `${dev} ${ino}`
	} catch (problem) {
		if (["ENOENT", "ENOTDIR"].includes((problem as NodeJS.ErrnoException).code ?? "")) return undefined
		throw problem
	}
}

/** Whether a repository lies between `root` and `file`. */
async function isInAnother(root: string, file: string): Promise<boolean> {
	for (let folder = dirname(file); folder !== root; folder = dirname(folder)) if (await isThere(join(folder, ".git"))) return true
	return false
}

/** Whether the file is in a worktree, and not just in a folder of the project. */
async function isInWorktree({ directory, home }: Made): Promise<boolean> {
	let root = directory
	while (root !== home && !(await isThere(join(root, ".git")))) {
		if (dirname(root) === root) return false
		root = dirname(root)
	}
	return root !== home
}

/** Moves the new files of the worktree `directory` to those of the project's main folder `home`, before it is removed whatever
 * is in it. Each gets the next free name there. */
export async function rescue(directory: string, home: string) {
	const folder = join(home, FOLDER)
	for (const path of made(directory)) {
		await mkdir(folder, { recursive: true })
		await hide(folder)
		await place(join(directory, path), folder, basename(path), true)
	}
}

/** Keeps Git from seeing what is in `folder`, and this file too. */
async function hide(folder: string) {
	await writeFile(join(folder, ".gitignore"), "*\n", { flag: "wx" }).catch((problem: NodeJS.ErrnoException) => {
		if (problem.code !== "EEXIST") throw problem
	})
}

const isThere = (path: string) =>
	lstat(path).then(
		() => true,
		(problem: NodeJS.ErrnoException) => {
			if (problem.code === "ENOENT" || problem.code === "ENOTDIR") return false
			throw problem
		},
	)

/** A link stays one, wherever it leads. */
const copy = (from: string, to: string) => cp(from, to, { recursive: true, errorOnExist: true, force: false, verbatimSymlinks: true, preserveTimestamps: true })

/** Also to another disk. */
async function move(from: string, to: string) {
	await rename(from, to).catch(async (problem: NodeJS.ErrnoException) => {
		if (problem.code !== "EXDEV") throw problem
		await copy(from, to)
		await rm(from, { recursive: true })
	})
}

const taken = (name: string) => new Refusal(`There is a ${JSON.stringify(name)} already. Choose another name.`)

/** Moves a file into `folder` as `name`, and never over another one: with `next`, as "Document 2" or "Budget 2026 (2)" then. Returns its name there. */
async function place(from: string, folder: string, name: string, next: boolean): Promise<string> {
	// An ending can have two parts, such as `.sheet.json`.
	const [, stem, ending] = /^(.+?)(\.[^ ]*)?$/s.exec(name)!
	// The app counts its own names, such as "Document 2". A number in another one says something else, such as a year.
	const [, own, counted] = /^(.+) (\d+)$/s.exec(stem!) ?? []
	const isOwn = own !== undefined && kinds.some((kind) => kind.name.toLowerCase() === own.toLowerCase())
	const isPlain = kinds.some((kind) => kind.name.toLowerCase() === stem!.toLowerCase())
	const first = isOwn ? Number(counted) : 1
	const numbered = (number: number) => (isOwn ? `${own} ${number}` : isPlain ? `${stem} ${number}` : `${stem} (${number})`)
	for (let number = first; ; number++) {
		const free = next && number > first ? `${numbered(number)}${ending ?? ""}` : name
		try {
			// Unlike a rename, both refuse a name that is taken.
			await link(from, join(folder, free)).catch((problem: NodeJS.ErrnoException) => {
				if (!["EXDEV", "EPERM", "ENOTSUP", "EOPNOTSUPP"].includes(problem.code ?? "")) throw problem
				return copyFile(from, join(folder, free), constants.COPYFILE_EXCL)
			})
			// Gone already: the trash of another plugin took it at the same moment. It is here all the same.
			await unlink(from).catch((problem: NodeJS.ErrnoException) => {
				if (problem.code !== "ENOENT") throw problem
			})
			return free
		} catch (problem) {
			if ((problem as NodeJS.ErrnoException).code !== "EEXIST") throw problem
			if (!next) throw taken(name)
		}
	}
}
