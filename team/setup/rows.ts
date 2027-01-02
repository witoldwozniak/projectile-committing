// What setting up needs, as data. The window draws a row for each and knows no command: it says which one to do.
// ../../format/README.md, "Setting up", has the lines between them.

import type { Computer } from "../needs.ts"
import { Problem } from "../problem.ts"
import { claude, closed, models, protonPass, token, tools } from "./accounts.ts"
import { agents } from "./agents.ts"
import { compilers } from "./builds.ts"
import { claudeUpdate } from "./claude.ts"
import { git } from "./git.ts"
import { passCli } from "./pass.ts"
import { sound, uses } from "./programs.ts"

/** What a row works on. The tests have one of their own. */
export interface At {
	/** The folder with the data of the app. */
	home: string
	computer: Computer
	/** Runs a command and hands on each line that it writes. Returns how it ended. */
	run(command: string[], say?: (line: string) => void, how?: How): Promise<{ code: number; out: string; errors: string }>
	/** A file of the system, or nothing when it isn't there. */
	read(path: string): string | undefined
	/** Where a path leads in the end. */
	real(path: string): string
	/** Writes a file of the app that only the user can read. */
	write(path: string, text: string): void
	/** The team's server, once there is one. */
	server?: Server
	fetch(address: string, init: RequestInit): Promise<Response>
	/** The user is signed in at Proton Pass: a team that runs asks there again for the tokens that it misses. */
	signedIn(): Promise<void>
}

export interface Server {
	url: string
	password: string
}

export interface How {
	/** What the command reads. Whatever is secret goes this way: everybody on the computer can see how a command is called. */
	input?: string
	/** After so many milliseconds it is ended. */
	limit?: number
	/** Variables for it alone, beside those that it has anyway. */
	env?: Record<string, string>
	/** Nothing may cut it off, not even the end of the app, because it could leave the system half changed. What it writes goes
	 * through a file for that, so it may never be something that signs somebody in. */
	whole?: true
}

export interface Field {
	id: string
	label: string
	/** What stands in it already. Never with `secret`. */
	value?: string
	/** It is drawn covered, and the window forgets it once it was sent. */
	secret?: boolean
}

/** A page of the web that the user opens with a button. */
export interface Link {
	label: string
	/** Only `https`: the window opens nothing else. */
	address: string
}

export interface State {
	/** `unknown`: it can't be checked now. That keeps nobody from starting. */
	state: "there" | "missing" | "unknown"
	/** What is there, what is missing, or why that isn't known. */
	says?: string
	/** The words of the button that does it. Without one, the person does it. */
	button?: string
	/** What the button will do, such as the command. It is seen before the click. */
	shows?: string
	/** A command that the person runs in a terminal, because no button can. */
	copy?: string
	fields?: Field[]
	/** What the person does first, one after the other. */
	steps?: string[]
	link?: Link
	/** The page of the window where the user does it. */
	goes?: { label: string; page: "accounts" | "tools" }
}

/** What a step says while it goes on. */
export interface Say {
	(line: string): void
	/** The page that the user has to go to for the step to go on. */
	link?(link: Link): void
}

export interface Row {
	id: string
	/** Only what is in `start` keeps the team from starting. Without what is `needed` it starts, and no agent answers. */
	group: "start" | "needed" | "extra"
	title: string
	/** Why it is needed, in one sentence. */
	why: string
	/** Changes nothing. `undefined`: there is nothing to say, and the row doesn't show. */
	check(at: At): Promise<State | undefined>
	/** Throws a {@link Problem} with what to say when it didn't work. No secret may go to `say`. `shown` is {@link State.shows}, as the
	 * user saw it: whoever asks again what to do compares it with that. */
	do?(at: At, given: Record<string, string>, say: Say, shown?: string): Promise<void>
}

/** In the order in which they stand in the window. */
export const ROWS: Row[] = [uses, git, models, passCli(), protonPass, token, agents, claude, claudeUpdate, tools, closed, sound, compilers]

/** The click on a button, with what was typed. */
export interface Do {
	id: string
	given: Record<string, string>
	/** {@link State.shows}, as the user saw it. */
	shown?: string
}

export type Shown = Pick<Row, "id" | "group" | "title" | "why"> & State

/** What each row is at now. One that can't be checked doesn't hide the others. */
export function look(at: At, rows = ROWS): Promise<Shown[]> {
	return Promise.all(
		rows.map(async (row) => {
			const { id, group, title, why } = row
			const state = await row.check(at).catch((problem: Error): State => ({ state: "unknown", says: problem.message }))
			return state && { id, group, title, why, ...state }
		}),
	).then((all) => all.filter((row) => row !== undefined))
}

/** Whether something is missing without which the team can't start. */
export async function lacks(at: At, rows = ROWS) {
	return (await look(at, rows.filter(({ group }) => group === "start"))).some(({ state }) => state === "missing")
}

export const CHANGED = "Something else is missing by now than what stood here. Look at it again, then click once more."

/** Does what the button of the row `id` says. `shown` is what stood beside it: nothing else is ever done than what was seen.
 * Returns why that didn't work. */
export async function carryOut(at: At, { id, given, shown }: Do, say: Say, rows = ROWS): Promise<string | undefined> {
	const row = rows.find((row) => row.id === id)
	if (!row?.do) return `Nothing is known about "${id}". Close the app and open it again.`
	try {
		const now = await row.check(at)
		// It came in another way, such as by a terminal.
		if (!now || (now.state === "there" && now.button === undefined)) return
		if (now.shows !== shown) return CHANGED
		await row.do(at, given, say, shown)
	} catch (problem) {
		return problem instanceof Problem ? problem.message : `Something went wrong that this app didn't expect: ${(problem as Error).message}`
	}
}
