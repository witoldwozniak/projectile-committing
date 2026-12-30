// Whether the app can write where it keeps its data. Without that OpenCode's server doesn't get ready, and says so only in its
// log, a minute later.

import { randomBytes } from "node:crypto"
import { mkdirSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { Problem } from "./problem.ts"

/** The app starts with no less than this. Its databases grow by a few megabytes while they open. */
const NEEDS = 16e6
/** While it starts, it only matters whether anything can be written at all. */
export const SOME = 1e6

/** Fails in words when `folder` can't take that much. It is written, because the system doesn't count what a quota leaves. */
export function room(folder: string, bytes = NEEDS) {
	const probe = join(folder, ".room")
	try {
		mkdirSync(folder, { recursive: true, mode: 0o700 })
		// A disk that packs what it writes would find room for zeros.
		writeFileSync(probe, randomBytes(bytes))
	} catch (problem) {
		const { code, path } = problem as NodeJS.ErrnoException
		const refused = code === "EACCES" || code === "EPERM"
		const words = refused ? `You aren't allowed to write to ${path ?? folder}, so the app can't start. The folder may belong to another user. In a terminal, \`ls -ld ${folder}\` shows whose it is.` : inWords(problem, folder)
		throw words === undefined ? problem : new Problem(words)
	} finally {
		// What couldn't be written whole takes the last room.
		try {
			rmSync(probe, { force: true })
		} catch {
			// The reason is on its way, and it is the same.
		}
	}
}

/** What to say about an error of the system when a disk is the reason. */
export function inWords(problem: unknown, folder: string) {
	const { code, path } = problem as NodeJS.ErrnoException
	if (code === "ENOSPC" || code === "EDQUOT") return `The disk is full, so the app can't start or go on. Make room on the disk that has ${folder}, then try again.`
	if (code === "EROFS") return `Nothing can be written to ${path ?? folder}, so the app can't start. The system has made that disk read-only, which it does when the disk has errors. Starting the computer again may help.`
}
