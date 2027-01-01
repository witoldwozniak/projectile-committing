// What Workers have running in the background when they end their turn, such as a command of the shell tool, which tells them to
// do so: its result wakes them. OpenCode lists it for a plugin only at that moment, and says afterwards what of it has ended.

import { git } from "./undo.ts"

/** As OpenCode names it when a session goes idle (`SessionIdleBackground`), and in the event about its end (`Job.Info`). */
export interface Work {
	kind: string
	id?: string
	jobID?: string
	shellID?: string
	childSessionID?: string
	path?: string
	command?: string
	description?: string
}

const keyOf = ({ shellID, childSessionID, path, jobID, id }: Work) => shellID ?? childSessionID ?? path ?? jobID ?? id ?? ""

interface Behind {
	/** What still runs, by its key, in words. */
	running: Map<string, string>
	/** When the last of its work ended. The result comes a moment later. */
	ended: number
}

/** Only in memory: when the server ends, so do the commands. OpenCode's own list still calls them running then. */
export class Background {
	readonly #all = new Map<string, Behind>()

	of(session: string): Behind {
		return this.#all.get(session) ?? { running: new Map(), ended: 0 }
	}

	/** A session has ended its turn, and this still runs. */
	idle(session: string, work: readonly Work[]) {
		this.#all.set(session, { ...this.of(session), running: new Map(work.map((one) => [keyOf(one), one.command ?? one.description ?? one.path ?? one.kind])) })
	}

	/** Something has ended, in whatever way. */
	ended(session: string, work: Work) {
		const now = Date.now()
		// A subagent's counts for the Worker too, which has it in its list.
		for (const behind of this.#all.values()) if (behind.running.delete(keyOf(work))) behind.ended = now
		this.#all.set(session, { ...this.of(session), ended: now })
	}
}

/** How many commits were made in a worktree. Its own log tells, so switching to other commits doesn't count, and neither do
 * those that others made. */
export async function commitsIn(folder: string): Promise<number> {
	const { ok, out } = await git(folder, "log", "--walk-reflogs", "--format=%gs", "HEAD")
	return ok ? out.split("\n").filter((line) => /^commit\b/.test(line)).length : 0
}
