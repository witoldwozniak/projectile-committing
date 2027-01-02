// What Workers have running in the background when they end their turn, such as a command of the shell tool, which tells them to
// do so: its result wakes them. OpenCode lists it for a plugin only at that moment, and says afterwards what of it has ended.

import { existsSync } from "node:fs"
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
	time?: { completed?: number }
}

const keyOf = ({ shellID, childSessionID, path, jobID, id }: Work) => shellID ?? childSessionID ?? path ?? jobID ?? id ?? ""

interface Behind {
	/** What still runs, by its key, in words. */
	running: Map<string, string>
	/** When the last of its work ended. The result comes a moment later. */
	ended: number
}

/** How long a Worker has rested in all while something of it ran in the background, in milliseconds, since it last got on, was
 * asked about it or was told to go on. One short command after another counts together, and the work in between doesn't. */
export interface Waited {
	sum: number
	/** Up to when it is counted. Nothing from before counts once more. */
	until: number
	/** When it was last told to go on, and how many commits it had made when this began. */
	sent: number
	commits: number
}

/** Only in memory: when the server ends, so do the commands. OpenCode's own list still calls them running then. */
export class Background {
	readonly #all = new Map<string, Behind>()
	/** What was heard to run in the background, by its key. OpenCode says of every command that it has ended, also of one that the
	 * agent waited for within its turn, which leaves no result to wait for. */
	readonly #heard = new Set<string>()
	/** What of that has ended. A list from just before may still name it. */
	readonly #over = new Set<string>()

	of(session: string): Behind {
		return this.#all.get(session) ?? { running: new Map(), ended: 0 }
	}

	/** A session has ended its turn, and this still runs. */
	idle(session: string, work: readonly Work[]) {
		this.#all.set(session, { ...this.of(session), running: new Map(work.filter((one) => !this.#over.has(keyOf(one))).map((one) => [keyOf(one), one.command ?? one.description ?? one.path ?? one.kind])) })
	}

	/** OpenCode says how something of a session stands: it runs in the background, or has ended in whatever way. */
	hears(session: string, work: Work, runs: boolean) {
		const key = keyOf(work)
		if (runs) {
			this.#heard.add(key)
			// A subagent can begin once more.
			this.#over.delete(key)
			return
		}
		// When it ended, and not when that was heard: its result may have woken the Worker by then.
		const now = work.time?.completed ?? Date.now()
		// A subagent's counts for the Worker too, which has it in its list.
		for (const behind of this.#all.values()) if (behind.running.delete(key)) behind.ended = now
		if (!this.#heard.delete(key)) return
		this.#over.add(key)
		this.#all.set(session, { ...this.of(session), ended: now })
	}
}

/** How many commits were made in a worktree. Its own log tells, so switching to other commits doesn't count, and neither do
 * those that others made. None in a folder that is gone, because somebody took the worktree away. */
export async function commitsIn(folder: string): Promise<number> {
	if (!existsSync(folder)) return 0
	const { ok, out } = await git(folder, "log", "--walk-reflogs", "--format=%gs", "HEAD")
	return ok ? out.split("\n").filter((line) => /^commit\b/.test(line)).length : 0
}
