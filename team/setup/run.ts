// The window starts this beside itself while its page "Set up" is open, and talks with it over its input and output, one line
// of JSON each way (../../format/README.md, "Setting up"). It listens nowhere, so no agent has a tool or an address for it.
// It ends when its input does.

import { closeSync, existsSync, mkdtempSync, openSync, readFileSync, readSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createInterface } from "node:readline"
import { HOME } from "../home.ts"
import { computer } from "../needs.ts"
import { carryOut, look, type At, type Do, type Shown } from "./rows.ts"

export type Ask = { ask: "check" } | ({ ask: "do" } & Do)
export type Tell =
	| { tell: "rows"; rows: Shown[] }
	/** Something that a step wrote. */
	| { tell: "wrote"; id: string; line: string }
	/** `problem`: why it didn't work. */
	| { tell: "ended"; id: string; problem?: string }

/** How much of a program's error output is kept. */
const ERRORS = 20_000

/** This computer. */
export const here: At = {
	home: HOME,
	computer,
	read: (path) => (existsSync(path) ? readFileSync(path, "utf8") : undefined),
	async run(command, say) {
		if (say) return installs(command, say)
		const child = Bun.spawn(command, { stdio: ["ignore", "pipe", "pipe"] })
		const read = async (stream: ReadableStream<Uint8Array>) => {
			const decoder = new TextDecoder()
			let all = ""
			for await (const part of stream) all = (all + decoder.decode(part, { stream: true })).slice(-ERRORS)
			return all
		}
		const [out, errors] = await Promise.all([read(child.stdout), read(child.stderr)])
		return { code: await child.exited, out, errors }
	},
}

/** What is typed in the page stands in such a line, so it is never repeated, also not when it can't be read. */
function read(line: string): Ask {
	try {
		return JSON.parse(line) as Ask
	} catch {
		throw new Error("The window sent a line that can't be read.")
	}
}

/** How often what a step writes is looked at. */
const LOOK_MS = 100

/** Runs a step that nothing may cut off, because it could leave the system half changed. It writes into a file, so it can go on
 * when all of the app is killed, and what a terminal ends with the app isn't this. */
async function installs(command: string[], say: (line: string) => void) {
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-step-"))
	const file = openSync(join(folder, "wrote"), "ax+", 0o600)
	// Whoever has it open keeps it, and nothing is left behind.
	rmSync(folder, { recursive: true })
	try {
		const child = Bun.spawn(command, { stdio: ["ignore", file, file], detached: true })
		const [decoder, part] = [new TextDecoder(), Buffer.alloc(65_536)]
		let [all, line, at] = ["", "", 0]
		const read = () => {
			for (let length; (length = readSync(file, part, 0, part.length, at)) > 0; at += length) {
				const text = decoder.decode(part.subarray(0, length), { stream: true })
				all = (all + text).slice(-ERRORS)
				const lines = (line + text).split(/\r?\n|\r/)
				line = lines.pop()!
				for (const each of lines) say(Bun.stripANSI(each))
			}
		}
		while (child.exitCode === null && child.signalCode === null) {
			await Promise.race([child.exited, Bun.sleep(LOOK_MS)])
			read()
		}
		read()
		if (line) say(Bun.stripANSI(line))
		// Both come in one file, in the order in which they were written.
		return { code: await child.exited, out: all, errors: all }
	} finally {
		closeSync(file)
	}
}

async function answer(ask: Ask, tell: (tell: Tell) => void) {
	if (ask.ask === "do") {
		const { id } = ask
		const problem = await carryOut(here, ask, (line) => tell({ tell: "wrote", id, line }))
		// First what is there now, so that nobody sees a step that is done beside a row that isn't.
		tell({ tell: "rows", rows: await look(here) })
		return tell({ tell: "ended", id, problem })
	}
	tell({ tell: "rows", rows: await look(here) })
}

if (import.meta.main) {
	// Once the window is closed nobody reads this any more, and a step still goes on to its end: an installation that is cut
	// off could leave the system half changed.
	process.stdout.on("error", () => {})
	const tell = (tell: Tell) => void process.stdout.write(`${JSON.stringify(tell)}\n`)
	// One after the other: two steps at once would both ask for the password.
	for await (const line of createInterface({ input: process.stdin })) await answer(read(line), tell)
}
