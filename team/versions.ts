// The versions of the installed app: the one that is used, the one before it, and one that was built and waits. The waiting
// one takes its place only between two starts, so a team never reads the files of two versions. README.md, "A new version
// takes its place", says how.

import { dlopen, ptr } from "bun:ffi"
import { Database } from "bun:sqlite"
import { closeSync, constants, copyFileSync, cpSync, existsSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, statfsSync, statSync, utimesSync, writeSync } from "node:fs"
import { homedir } from "node:os"
import { dirname, isAbsolute, join } from "node:path"
import { hold, teamName } from "./control.ts"
import { HOME } from "./home.ts"

/** What the installer wrote down about a version (`install.ts`). */
export interface Built {
	/** Nothing when it wasn't built from a clone. */
	commit?: string
	/** The folder had changes that are in no commit. */
	changed: boolean
	/** The folder that it was built from. */
	from: string
}

/** Where everything about the versions is. */
export const places = (home = HOME) => ({
	app: join(home, "app"),
	/** Complete, and waits for the next start. */
	next: join(home, "app.next"),
	/** The one before. */
	old: join(home, "app.old"),
	/** Stands there from before the new version takes its place until that one has started. */
	first: join(home, "first-start.json"),
	/** What the new version writes in its first start. */
	log: join(home, "first-start.log"),
	/** The databases as the version before left them, until another version comes. */
	before: join(home, "before-first-start"),
	/** The databases that a version left which didn't start. */
	aside: join(home, "from-failed-start"),
	/** Why the version before is back. */
	returned: join(home, "returned.json"),
})

/** The version that didn't start, and why. */
export interface Returned {
	commit?: string
	why: string
	/** A database is as it was before that start. */
	restored: boolean
	/** The user was told. */
	said?: true
}

/** Tells the launcher that the process that put the new version in place watches this start. */
export const WATCHED = "PROJECTILE_COMMITTING_FIRST_START"
/** How long the new version may give no sign of life in its first start. The tests don't wait as long. */
const FIRST_MS = Number(process.env.PROJECTILE_COMMITTING_FIRST_MS ?? 60_000)
/** How often it gives one. */
const LIVES_MS = 1000
/** What stays free beside the copy of the databases. */
const ROOM = 500e6
/** How long a version that didn't start may take to end when it is asked to. */
const END_MS = 20_000
/** How much of what it wrote is told. */
const WORDS = 1500

/** Holds the databases, with the table that says how far their layout has come. */
const DATABASES = [
	{ file: "tracker.sqlite", layout: "SELECT version FROM schema_migrations ORDER BY version" },
	{ file: "data/opencode/opencode.db", layout: "SELECT id FROM migration ORDER BY id" },
]
/** SQLite's own files beside each. */
const BESIDE = ["", "-wal", "-shm"]

export const built = (folder: string) => readNote<Built>(join(folder, "built.json"))

/** Whether `team` is the folder of the installed app, and not of a clone. */
export const isInstalled = (team: string, home = HOME) => team === join(places(home).app, "team")

/** Where the desktop looks for the entries of the app menu. One that isn't a full path counts for nothing, as its rules say. */
export function menuFolder(set = process.env.XDG_DATA_HOME) {
	return set && isAbsolute(set) ? set : join(homedir(), ".local/share")
}

/** Puts the entry of `app` into the app menu. */
export function intoMenu(app: string, data = menuFolder()) {
	const from = join(app, "desktop")
	// A version from before this had none.
	if (existsSync(from)) cpSync(from, data, { recursive: true })
}

/** Two folders change places in one step, so there is an app at any moment, also when the computer goes off in the middle. A disk that
 * can't do that gets three renames instead. */
export function exchange(one: string, other: string) {
	// This is the C library of Fedora, Debian and their like. Bun for another one doesn't come this far.
	const { symbols, close } = dlopen("libc.so.6", { renameat2: { args: ["i32", "ptr", "i32", "ptr", "u32"], returns: "i32" } })
	const [HERE, EXCHANGE] = [-100, 2]
	const [first, second] = [Buffer.from(`${one}\0`), Buffer.from(`${other}\0`)]
	const done = symbols.renameat2(HERE, ptr(first), HERE, ptr(second), EXCHANGE) === 0
	close()
	if (done) return
	const between = `${one}.between`
	renameSync(one, between)
	renameSync(other, one)
	renameSync(between, other)
}

/** What the file about a first start says. */
interface First {
	commit?: string
	/** The number that the disk has for the folder of the new version, wherever that is by now. */
	folder: number
}
const readFirst = (first: string) => readNote<First>(first)

/** Writes a note that is there whole or not at all, also when the computer goes off right then. */
export function writeNote(path: string, what: object) {
	const partial = `${path}.new`
	const file = openSync(partial, "w", 0o600)
	try {
		writeSync(file, JSON.stringify(what))
		fsyncSync(file)
	} finally {
		closeSync(file)
	}
	renameSync(partial, path)
}

/** Nothing when it isn't there, or can't be read. No start may fail for a note: what it was about is found out again. */
export function readNote<T>(path: string): T | undefined {
	if (!existsSync(path)) return
	try {
		return JSON.parse(readFileSync(path, "utf8")) as T
	} catch (problem) {
		console.error(`${path} can't be read, so it counts as not there: ${(problem as Error).message}`)
	}
}

/** Goes on with a change of places that was cut off after its first step. Whether there was one: then the app has to start again,
 * and that first start is watched. */
export function finishChange(home = HOME): boolean {
	const { app, next, old, first } = places(home)
	if (!existsSync(first) || !existsSync(next) || existsSync(old) || statSync(app).ino !== readFirst(first)?.folder) return false
	renameSync(next, old)
	return true
}

const watching = (home: string) => `${teamName(join(home, "control.sock"))}-first-start`

/** Puts the version that waits in place of `app`, starts it with `args`, and watches it. When it doesn't start, the one before
 * comes back and is started. Nothing else of the app may run, and `release` lets the next team run.
 *
 * Returns why nothing was changed, or nothing once one of the two versions has started. */
export async function putInPlace(args: string[], release: () => void, home = HOME): Promise<string | undefined> {
	const { app, next, old, first, before, aside, returned } = places(home)
	const watch = await hold(watching(home))
	if (!watch) return "Another start is putting it in place."
	try {
		try {
			rmSync(before, { recursive: true, force: true })
			copyDatabases(home, before)
		} catch (problem) {
			rmSync(before, { recursive: true, force: true })
			return `The new version wasn't put in place, because what you have can't be copied first: ${(problem as Error).message}`
		}
		for (const path of [returned, aside]) rmSync(path, { recursive: true, force: true })
		rmSync(old, { recursive: true, force: true })
		writeNote(first, { commit: built(next)?.commit, folder: statSync(next).ino } satisfies First)
		exchange(app, next)
		renameSync(next, old)
		release()
		await startAndWatch(args, home)
	} finally {
		watch.close()
	}
}

/** Starts the new version. When it doesn't start, the one before comes back and is started. */
async function startAndWatch(args: string[], home: string) {
	const { app, first, log } = places(home)
	const why = await firstStart(app, args, first, log)
	if (why !== undefined) await goBack(why, home, args)
}

/** Starts the new version and returns why it didn't start, or nothing when it did. */
async function firstStart(app: string, args: string[], first: string, log: string): Promise<string | undefined> {
	const output = openSync(log, "w", 0o600)
	let child: Bun.Subprocess
	try {
		// It outlives this process, so it writes into a file.
		child = Bun.spawn([join(app, "projectile-committing"), ...args], { env: { ...process.env, [WATCHED]: "1" }, stdio: ["ignore", output, output], detached: true })
	} catch (problem) {
		return (problem as Error).message
	}
	const words = () => Bun.stripANSI(readFileSync(log, "utf8")).trim().slice(-WORDS)
	// The new version touches the file as long as it runs. How long bringing the data along may take, only that one knows.
	const livesUntil = () => (statSync(first, { throwIfNoEntry: false })?.mtimeMs ?? Infinity) + FIRST_MS
	utimesSync(first, new Date(), new Date())
	while (Date.now() < livesUntil()) {
		if (!existsSync(first)) {
			child.unref()
			return
		}
		if (child.exitCode !== null || child.signalCode !== null) {
			// The user closed it before its team ran, such as while something is still to be set up. The next start is the first one
			// then, and the launcher has it watched.
			if (child.exitCode === 0) return
			return words() || `It ended with ${child.exitCode ?? child.signalCode}.`
		}
		await Bun.sleep(50)
	}
	child.kill()
	const late = setTimeout(() => process.kill(-child.pid, "SIGKILL"), END_MS)
	await child.exited
	clearTimeout(late)
	return `It gave no sign of life for ${FIRST_MS / 1000} seconds. ${words()}`.trim()
}

/** Has the first start last as long as it needs, while this process works. Returns what ends that. */
export function lives(first = places().first) {
	const sign = setInterval(() => existsSync(first) && utimesSync(first, new Date(), new Date()), LIVES_MS)
	return () => clearInterval(sign)
}

/** The new version runs, so there is no going back any more. */
export function endFirstStart(first = places().first) {
	rmSync(first, { force: true })
}

/** Puts the version before in its place again, and starts it. */
async function goBack(why: string, home: string, args: string[]) {
	const { app, old, first, returned } = places(home)
	// What the new one started ends with it, and holds this until then.
	let held: Awaited<ReturnType<typeof hold>>
	for (const end = Date.now() + END_MS; !(held = await hold(teamName(join(home, "control.sock")))); await Bun.sleep(50))
		if (Date.now() > end) throw new Error("The new version of Projectile Committing didn't start, and doesn't end either.")
	try {
		const commit = readFirst(first)?.commit
		const restored = restoreDatabases(home)
		writeNote(returned, { commit, why, restored } satisfies Returned)
		exchange(old, app)
		endFirstStart(first)
		rmSync(old, { recursive: true, force: true })
	} finally {
		held.close()
	}
	startsAnew(args, home)
}

/** Starts the app, which outlives this process. */
export function startsAnew(args: string[] = [], home = HOME) {
	Bun.spawn([join(places(home).app, "projectile-committing"), ...args], { env: { ...process.env, [WATCHED]: undefined }, stdio: ["ignore", "ignore", "ignore"], detached: true }).unref()
}

function files(home: string) {
	return DATABASES.flatMap(({ file }) => BESIDE.map((end) => file + end)).filter((file) => existsSync(join(home, file)))
}

function copyDatabases(from: string, to: string) {
	const { bavail, bsize } = statfsSync(from)
	const needs = files(from).reduce((sum, file) => sum + statSync(join(from, file)).size, ROOM)
	if (bavail * bsize < needs) throw new Error(`that needs ${Math.ceil(needs / 1e6)} MB, and only ${Math.floor((bavail * bsize) / 1e6)} MB are free.`)
	mkdirSync(to, { recursive: true, mode: 0o700 })
	for (const file of files(from)) {
		mkdirSync(dirname(join(to, file)), { recursive: true, mode: 0o700 })
		// On most desktops of Fedora this takes no time and no space: the disk keeps both as one until one changes.
		copyFileSync(join(from, file), join(to, file), constants.COPYFILE_FICLONE)
	}
}

/** Gives back each database whose layout the new version changed: the version before may not know it. In the others, what
 * agents did in that start stays. Whether there was one. */
function restoreDatabases(home: string) {
	const { before, aside } = places(home)
	let any = false
	for (const { file, layout } of DATABASES) {
		const [now, then] = [join(home, file), join(before, file)]
		if (!existsSync(then) || layoutOf(now, layout) === layoutOf(then, layout)) continue
		any = true
		mkdirSync(dirname(join(aside, file)), { recursive: true, mode: 0o700 })
		for (const end of BESIDE) if (existsSync(now + end)) renameSync(now + end, join(aside, file) + end)
		// The database itself comes last: until then this starts again after a cut.
		for (const end of BESIDE.toReversed()) if (existsSync(then + end)) renameSync(then + end, now + end)
	}
	rmSync(before, { recursive: true, force: true })
	return any
}

/** Nothing when it can't be read. */
function layoutOf(file: string, layout: string) {
	if (!existsSync(file)) return
	try {
		const database = new Database(file)
		try {
			return JSON.stringify(database.query(layout).all())
		} finally {
			database.close()
		}
	} catch {
		return
	}
}

// The launcher of a new version starts this from the version before, when its first start was never finished and it isn't
// told that somebody watches: the computer went off in the middle, or the user clicked a second time.
if (import.meta.main) {
	const args = process.argv.slice(2)
	const watch = await hold(watching(HOME))
	if (watch) {
		const { app, old, first } = places()
		const note = readFirst(first)
		// Without a note that can be read, the one in its place is watched: it may be the new one.
		if (note === undefined || statSync(app).ino === note.folder) await startAndWatch(args, HOME)
		else {
			// The version before was back already, and only the end of that is missing.
			endFirstStart(first)
			rmSync(old, { recursive: true, force: true })
			startsAnew(args)
		}
		watch.close()
	} else await Bun.spawn([join(places().app, "projectile-committing"), ...args], { env: { ...process.env, [WATCHED]: "1" }, stdio: ["inherit", "inherit", "inherit"] }).exited
	process.exit(0)
}
