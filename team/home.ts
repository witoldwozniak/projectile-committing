// Where the team and the window keep everything, and the move from the folder that it had under the program's old name.

import { Database } from "bun:sqlite"
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs"
import { homedir, tmpdir } from "node:os"
import { basename, dirname, join, resolve } from "node:path"
import { hold } from "./control.ts"
import { Problem } from "./problem.ts"

/** The updater builds in a home of its own, and names the user's (`update/tools.ts`). */
const user = process.env.PROJECTILE_COMMITTING_USER_HOME || homedir()
export const HOME = join(user, ".local/share/projectile-committing")
export const OLD_HOME = join(user, ".local/share/command-center-team")

/** Lets nobody but the user into the folder, which one from an older version or a copy may do. What the user has to know about it. */
export function narrow(home = HOME): string | undefined {
	const isOpen = () => (statSync(home).mode & 0o077) !== 0
	if (!isOpen()) return
	try {
		chmodSync(home, 0o700)
		// Some disks take it and do nothing.
		if (isOpen()) throw new Error("its disk doesn't keep who may get in")
	} catch (error) {
		return `Other users of this computer can get into ${home}, which has your conversations, and that can't be changed: ${error instanceof Error ? error.message : error}`
	}
	return `Other users of this computer could get into ${home}, which has your conversations. Now only you can.`
}

/** A folder for agents' temporary files that nobody else can look into. It is where all of them are, so that the system clears it
 * away like the others and paths stay short. */
export function ownTemporary(where = tmpdir()): string {
	// The user's settings may name a folder that isn't there. OpenCode would make it, and other programs count on that.
	mkdirSync(where, { recursive: true })
	const own = join(where, `projectile-committing-${process.getuid!()}`)
	try {
		mkdirSync(own, { mode: 0o700 })
	} catch (error) {
		if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error
		const there = lstatSync(own)
		// Everybody can make a folder there, also one of this name.
		if (!there.isDirectory() || there.uid !== process.getuid!()) return mkdtempSync(join(where, "projectile-committing-"))
		chmodSync(own, 0o700)
	}
	return own
}

/** Stands in the folder from before it is moved until everything in it is right. A move that was cut off goes on. */
const MOVING = "moving"

/** Where OpenCode's database holds paths that it looks things up by. What was said in conversations stays as it was. */
const PATHS = [
	["project", "worktree"],
	["session_v2", "directory"],
	["worktree", "directory"],
] as const

/** Moves the data from the old folder, if there is one. A link stays behind, because paths of the old folder stand in
 * conversations and in Git's files. An old folder that is itself a link, such as to another disk, is moved as a link:
 * the data stays where it is. */
export async function moveOldHome(home = HOME, old = OLD_HOME) {
	const there = lstatSync(old, { throwIfNoEntry: false })
	const leads = there?.isSymbolicLink() ? resolve(dirname(old), readlinkSync(old)) : undefined
	if (leads !== undefined && leads !== resolve(home) && !existsSync(old))
		throw new Problem(`The data of this program is in ${leads}, where ${old} leads, and that isn't there. Connect its disk and start again, or remove ${old} to begin without the data.`)
	if (there?.isDirectory() || (leads !== undefined && leads !== resolve(home))) {
		if (existsSync(home))
			throw new Problem(
				`The data of this program is in two folders: ${old} from before it got its name, and ${home}. Look which one has your conversations, move the other one away, and start again.`,
			)
		// The name that a running team held, so none can start meanwhile.
		const held = await hold(`command-center-${Bun.hash(join(old, "control.sock")).toString(36)}`)
		if (!held) throw new Problem("The team still runs under the program's old name. Stop it with `bun start stop` in the `team` folder, then try again.")
		try {
			try {
				writeFileSync(join(old, MOVING), old)
			} catch (error) {
				rmSync(join(old, MOVING), { force: true })
				throw new Problem(`The data in ${old} can't be moved to its new name, and nothing was changed: ${error instanceof Error ? error.message : error}`)
			}
			renameSync(old, home)
			finish(home, old)
		} finally {
			held.close()
		}
	} else if (existsSync(join(home, MOVING))) finish(home, old)
}

/** Each step can be done again. */
function finish(home: string, old: string) {
	if (!lstatSync(old, { throwIfNoEntry: false })) symlinkSync(basename(home), old)
	moveWorktrees(home, old)
	const file = join(home, "data/opencode/opencode.db")
	if (existsSync(file)) {
		const database = new Database(file)
		try {
			database.transaction(() => {
				for (const [table, column] of PATHS)
					database.run(`UPDATE ${table} SET ${column} = ? || substr(${column}, ?) WHERE ${column} = ? OR substr(${column}, 1, ?) = ?`, [
						home,
						// SQLite counts characters from 1, and not JavaScript's UTF-16 units.
						[...old].length + 1,
						old,
						[...old].length + 1,
						`${old}/`,
					])
			})()
		} finally {
			database.close()
		}
	}
	rmSync(join(home, MOVING))
}

/** Git notes where a worktree is, and the worktree notes where its repository is. */
function moveWorktrees(home: string, old: string) {
	const known = join(home, "project/.git/worktrees")
	if (!existsSync(known)) return
	const move = (file: string) => {
		const words = readFileSync(file, "utf8")
		if (words.trim() === "")
			throw new Problem(`${file} is empty, so Git has lost a worktree. Run \`git worktree repair\` with the path of the worktree in ${join(home, "project")}, then start again.`)
		// Beside it first: cut off in the middle, either the old note is there or the new one.
		const next = `${file}.moving`
		writeFileSync(next, words.replace(`${old}/`, `${home}/`))
		renameSync(next, file)
	}
	for (const name of readdirSync(known)) {
		const note = join(known, name, "gitdir")
		if (!existsSync(note))
			throw new Problem(`${note} is missing, so Git has lost a worktree. In ${join(home, "project")}, run \`git worktree repair\` with the path of the worktree, then start again. Only when the worktree's folder is gone, run \`git worktree prune\` instead: it forgets the worktree and what was staged there.`)
		move(note)
		const back = readFileSync(note, "utf8").trim()
		// Its folder can be gone without Git knowing of it yet.
		if (existsSync(back)) move(back)
	}
}
