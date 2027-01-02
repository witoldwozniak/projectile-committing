// The window starts this beside itself while its page "Set up" is open, and talks with it over its input and output, one line
// of JSON each way (../../format/README.md, "Setting up"). It listens nowhere, so no agent has a tool or an address for it.
// It ends when its input does.

import { closeSync, existsSync, mkdtempSync, openSync, readFileSync, readSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createInterface } from "node:readline"
import { SetupFile } from "../config/setups/setup.ts"
import { send } from "../control.ts"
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
	real: (path) => realpathSync(path),
	write: (path, text) => writeFileSync(path, text, { mode: 0o600 }),
	setups: () => new SetupFile().setups(),
	fetch: (address, init) => fetch(address, init),
	// Without a team there is nobody to tell, and it asks when it starts.
	signedIn: async () => void (await send(join(HOME, "control.sock"), { kind: "tokens" })),
	async run(command, say, { input, limit, env, whole } = {}) {
		if (whole) {
			if (input !== undefined || limit !== undefined) throw new Error("What nothing may cut off has no limit, and what it reads would be lost.")
			return installs(command, say ?? (() => {}))
		}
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
