// The window starts this beside itself while its page "Set up" is open, and talks with it over its input and output, one line
// of JSON each way (../../format/README.md, "Setting up"). It listens nowhere, so no agent has a tool or an address for it.
// It ends when its input does.

import { existsSync, readFileSync } from "node:fs"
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
		const child = Bun.spawn(command, { stdio: ["ignore", "pipe", "pipe"] })
		const read = async (stream: ReadableStream<Uint8Array>) => {
			const decoder = new TextDecoder()
			let [all, line] = ["", ""]
			for await (const part of stream) {
				const text = decoder.decode(part, { stream: true })
				all = (all + text).slice(-ERRORS)
				const lines = (line + text).split(/\r?\n|\r/)
				line = lines.pop()!
				for (const each of lines) say?.(Bun.stripANSI(each))
			}
			if (line) say?.(Bun.stripANSI(line))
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
