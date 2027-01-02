// The limits and the ready-made tasks, which stand in the options of this plugin in ../opencode.json.

import { MODES, type Mode } from "./modes.ts"

/** What a task of a role starts with, unless it says otherwise. */
export interface Ready {
	/** A worktree of its own, or the project's folder. */
	where: "worktree" | "folder"
	/** The check, when none is named. */
	check: string
	permissions?: Mode
	model?: { provider: string; id: string; effort?: string }
}

export interface Policy {
	/** By the name of the role, which is an agent in ../agents. */
	ready: Record<string, Ready>
	/** How often a Worker that stops without ending its task is asked about it, before the task counts as failed. */
	nudges: number
	/** How long a Worker may wait for the answer of another agent before it is told that none came. */
	answer_minutes: number
	/** How long a request for permission waits for the user before it is denied, so that the agent goes on without it. */
	request_minutes: number
	/** How long a Worker may wait for what it has running in the background before it is asked whether that ever ends. The longest
	 * tests of a project have to fit in. */
	command_minutes: number
	/** How often within a day a Worker goes on by itself after OpenCode ended in the middle of its work. */
	restarts_a_day: number
	/** How long the run of a Worker may go on after it has ended its task. */
	last_words_seconds: number
	/** A provider that can't be reached is tried again after so many seconds, the last number again and again. */
	knock_after_seconds: number[]
	/** How many tasks one Coordinator may start within an hour. */
	starts_an_hour: number
	/** A report is asked for so long after the last work, */
	report_after_idle_minutes: number
	/** and so long after the last report while work goes on. */
	report_every_minutes: number
	/** How often the tracker is looked at for what the user did there, */
	look_every_seconds: number
	/** and everything else that may have been missed: sessions, merges and reports. */
	check_every_seconds: number
	/** The branch that work goes into, when the repository doesn't say which one it is. */
	base: string
	/** A duel is between so many models at most, and the worktrees of those that didn't win are kept so many days. An attempt from
	 * which nothing came for so many minutes is ended, so that the user can choose without it. A command may take 10 of them. */
	duel: { most: number; keep_days: number; quiet_minutes: number }
}

export function policy(options: { readonly [name: string]: unknown }): Policy {
	const wrong = (what: string) => new Error(`tasks: ${what} (team/config/opencode.json)`)
	const { ready, base, duel, ...rest } = options
	for (const name of ["nudges", "answer_minutes", "command_minutes", "restarts_a_day", "last_words_seconds", "starts_an_hour", "report_after_idle_minutes", "report_every_minutes", "look_every_seconds", "check_every_seconds"])
		if (typeof rest[name] !== "number" || !(rest[name] >= 0)) throw wrong(`the option "${name}" has to be a number`)
	if (typeof rest.request_minutes !== "number" || !(rest.request_minutes > 0)) throw wrong('the option "request_minutes" has to be a number above 0')
	if (!Array.isArray(rest.knock_after_seconds) || rest.knock_after_seconds.length === 0 || !rest.knock_after_seconds.every((pause) => typeof pause === "number" && pause > 0)) throw wrong('the option "knock_after_seconds" has to be a list of numbers')
	if (typeof base !== "string") throw wrong('the option "base" has to be the name of a branch')
	if (typeof ready !== "object" || ready === null) throw wrong('the option "ready" has to hold the ready-made tasks')
	for (const [role, { where, check, permissions }] of Object.entries(ready as Record<string, Ready>)) {
		if (!["worktree", "folder"].includes(where)) throw wrong(`"where" of "${role}" is "worktree" or "folder"`)
		if (typeof check !== "string") throw wrong(`"${role}" needs a "check"`)
		if (permissions !== undefined && !MODES.includes(permissions)) throw wrong(`"permissions" of "${role}" is one of ${MODES.join(", ")}`)
	}
	const { most, keep_days, quiet_minutes } = (duel ?? {}) as Partial<Policy["duel"]>
	if (typeof most !== "number" || most < 2 || most > 26 || typeof keep_days !== "number" || keep_days < 0 || typeof quiet_minutes !== "number" || quiet_minutes <= 0) throw wrong('the option "duel" needs "most", from 2 to 26, "keep_days" and "quiet_minutes"')
	return options as unknown as Policy
}
