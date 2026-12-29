// The window starts this beside itself while its page "Set up" is open, and talks with it over its input and output, one line
// of JSON each way (../../format/README.md, "Setting up"). It listens nowhere, so no agent has a tool or an address for it.
// It ends when its input does.

import { existsSync, readFileSync, writeFileSync } from "node:fs"
import { createInterface } from "node:readline"
import { SetupFile } from "../config/setups/setup.ts"
import { HOME } from "../home.ts"
import { computer } from "../needs.ts"
import { carryOut, look, type At, type Do, type Link, type Shown, type Server } from "./rows.ts"

/** `server` comes first, from a window of a team that runs. Its password is in no variable and on no command line. */
export type Ask = { ask: "check" } | ({ ask: "do" } & Do) | ({ ask: "server" } & Server)
export type Tell =
	| { tell: "rows"; rows: Shown[] }
	/** Something that a step wrote. */
	| { tell: "wrote"; id: string; line: string }
	/** The user has to go to this page for the step to go on. */
	| { tell: "link"; id: string; link: Link }
	/** `problem`: why it didn't work. */
	| { tell: "ended"; id: string; problem?: string }

/** How much of a program's error output is kept. */
const ERRORS = 20_000

/** This computer. */
export const here: At = {
	home: HOME,
	computer,
	read: (path) => (existsSync(path) ? readFileSync(path, "utf8") : undefined),
	write: (path, text) => writeFileSync(path, text, { mode: 0o600 }),
	setups: () => new SetupFile().setups(),
	fetch: (address, init) => fetch(address, init),
	async run(command, say, { input, limit, env } = {}) {
		const child = Bun.spawn(command, { stdio: [input === undefined ? "ignore" : new Blob([input]), "pipe", "pipe"], timeout: limit, env: { ...process.env, ...env } })
		const read = async (stream: ReadableStream<Uint8Array>, most = Infinity) => {
			const decoder = new TextDecoder()
			let [all, line] = ["", ""]
			for await (const part of stream) {
				const text = decoder.decode(part, { stream: true })
				all = all + text
				if (all.length > most) all = all.slice(-most)
				const lines = (line + text).split(/\r?\n|\r/)
				line = lines.pop()!
				for (const each of lines) say?.(Bun.stripANSI(each))
			}
			if (line) say?.(Bun.stripANSI(line))
			return all
		}
		const [out, errors] = await Promise.all([read(child.stdout), read(child.stderr, ERRORS)])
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
	if (ask.ask === "server") {
		here.server = { url: ask.url, password: ask.password }
		return
	}
	if (ask.ask === "do") {
		const { id } = ask
		const say = Object.assign((line: string) => tell({ tell: "wrote", id, line }), { link: (link: Link) => tell({ tell: "link", id, link }) })
		const problem = await carryOut(here, ask, say)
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
