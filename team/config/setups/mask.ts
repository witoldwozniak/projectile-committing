// Stands in for the shell of an agent's command. It runs the real shell with the same words and passes on what it writes,
// with every secret hidden, and with the sign-ins of the server hidden too. So a secret that a command prints reaches no message, no log and no file of
// OpenCode's. OpenCode starts it through the
// script of shells.ts. It asks the plugin for the real shell, the secrets and what to hide, and gets them into a pipe of its
// own once the plugin has looked at who it is. So none of it is in the variables that OpenCode hands over.
//
// What hides them is a second process of this file. It lives as long as anything writes to it, so a server that a command
// leaves in the background goes on, and the command itself ends when its shell does.

import { closeSync, constants, createReadStream, mkdtempSync, openSync, readFileSync, rmSync, writeSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { PLAIN } from "./ours.ts"
import { HIDDEN, shapes } from "./run.ts"
import { BUNS, FOLDER, type Handed, KEPT, PIPE } from "./shells.ts"

const FILTER = "--filter"

const { PROJECTILE_COMMITTING_SOCKET: socket, PROJECTILE_COMMITTING_END: end, [FOLDER]: folder } = process.env
/** What the command gets: nothing of ours, and Bun's own variables under their names again. */
const env: Record<string, string | undefined> = Object.fromEntries([
	...Object.entries(process.env).filter(([name]) => !["BUN_BE_BUN", "PROJECTILE_COMMITTING_SOCKET", "PROJECTILE_COMMITTING_END", "PROJECTILE_COMMITTING_CALLED", FOLDER, ...BUNS.map((name) => KEPT + name)].includes(name)),
	...BUNS.map((name) => [name, process.env[KEPT + name]] as const).filter(([, value]) => value),
])
const instead = Buffer.from(HIDDEN)

if (process.argv[2] === FILTER && end) await filter(Buffer.from(end), (await Bun.stdin.json()) as string[])
else await main()

async function fetched(): Promise<Handed> {
	if (!socket) throw new Error("mask: this is started by the plugin only")
	const line = pipe()
	const response = await fetch(`http://localhost/?pid=${process.pid}&pipe=${line.write}`, { unix: socket })
	if (!response.ok) throw new Error("mask: only OpenCode can start this shell, once for each command")
	closeSync(line.write)
	return JSON.parse(readFileSync(line.read, "utf8")) as Handed
}

async function main() {
	if (!folder) throw new Error("mask: the folder of the command isn't known")
	// Not before everything is loaded (`shells.ts`). The plugin gives the secrets only to a process in the command's folder.
	process.chdir(folder)
	const { shell, secrets, hide } = await fetched()
	const [out, errors] = [pipe(), pipe()]
	const quiet = Promise.withResolvers<void>()
	/** Written behind the last word of the shell, so that the filter knows that all before it was passed on. */
	const end = `projectile-committing-end-${crypto.randomUUID()}`
	const filter = Bun.spawn([process.execPath, ...PLAIN, import.meta.path, FILTER], {
		cwd: "/",
		env: { ...process.env, PROJECTILE_COMMITTING_END: end },
		stdio: [Buffer.from(JSON.stringify([...Object.values(secrets), ...hide])), "inherit", "inherit", out.read, errors.read],
		ipc: () => quiet.resolve(),
	})
	const child = Bun.spawn([shell, ...process.argv.slice(2)], { env: { ...env, ...secrets }, stdio: ["inherit", out.write, errors.write] })
	for (const read of [out.read, errors.read]) closeSync(read)
	for (const signal of ["SIGINT", "SIGTERM", "SIGHUP", "SIGQUIT"] as const) process.on(signal, () => child.kill(signal))
	await child.exited
	for (const { write: to } of [out, errors]) {
		write(to, Buffer.from(end))
		closeSync(to)
	}
	await Promise.race([filter.exited, quiet.promise])
	if (child.signalCode) {
		process.removeAllListeners(child.signalCode)
		process.kill(process.pid, child.signalCode)
		await Bun.sleep(1000)
	}
	process.exit(child.exitCode ?? 1)
}

/** Both ends of a pipe that other processes can be given. */
function pipe() {
	const folder = mkdtempSync(join(tmpdir(), PIPE))
	try {
		const path = join(folder, "pipe")
		if (Bun.spawnSync(["mkfifo", "-m", "600", path]).exitCode !== 0) throw new Error("mask: no pipe can be made for the output")
		// Opened for both first, because one end alone waits for the other.
		const both = openSync(path, "r+")
		const ends = { read: openSync(path, constants.O_RDONLY), write: openSync(path, constants.O_WRONLY) }
		closeSync(both)
		return ends
	} finally {
		rmSync(folder, { recursive: true, force: true })
	}
}

async function filter(end: Buffer, hide: string[]) {
	const secrets = hide.flatMap(shapes).map((shape) => Buffer.from(shape))
	// The shell gets the signals. This ends when nobody writes any more.
	for (const signal of ["SIGINT", "SIGTERM", "SIGHUP", "SIGQUIT"] as const) process.on(signal, () => {})
	let writing = 2
	const pass = async (from: number, to: number) => {
		let held: Buffer = Buffer.alloc(0)
		const each = [...secrets.map((bytes) => ({ bytes, instead })), { bytes: end, instead: Buffer.alloc(0) }].sort((a, b) => b.bytes.length - a.bytes.length)
		for await (const piece of createReadStream("", { fd: from }) as AsyncIterable<Buffer>) {
			const { ready, left, ended } = replaced(Buffer.concat([held, piece]), each, end)
			held = left
			write(to, ready)
			if (ended && --writing === 0) {
				process.send?.("ended")
				process.disconnect?.()
			}
		}
		write(to, held)
	}
	await Promise.all([pass(3, 1), pass(4, 2)])
	process.exit(0)
}

function write(to: number, bytes: Buffer) {
	for (let at = 0; at < bytes.length; ) {
		try {
			at += writeSync(to, bytes, at)
		} catch (problem) {
			const { code } = problem as NodeJS.ErrnoException
			// Nobody reads any more, so what comes goes nowhere, and what writes it goes on.
			if (code === "EPIPE") return
			if (code !== "EAGAIN") throw problem
			Bun.sleepSync(5)
		}
	}
}

interface Replaced {
	bytes: Buffer
	instead: Buffer
}

/** Hides the secrets in `bytes`, and keeps back an end that could be the beginning of one. `each` has the longest first. */
function replaced(bytes: Buffer, each: Replaced[], end: Buffer): { ready: Buffer; left: Buffer; ended: boolean } {
	const pieces: Buffer[] = []
	let ended = false
	/** Where each stands next, so that none is looked for again before that. */
	const places = each.map(({ bytes: one }) => bytes.indexOf(one))
	// A longer secret that begins earlier, or at the same place, may still be coming.
	for (let from = 0; ; ) {
		let first = -1
		for (const [index, { bytes: one }] of each.entries()) {
			if (places[index]! >= 0 && places[index]! < from) places[index] = bytes.indexOf(one, from)
			if (places[index]! >= 0 && (first < 0 || places[index]! < places[first]!)) first = index
		}
		const start = beginning(bytes, from, each)
		if (first < 0 || start < places[first]!) {
			pieces.push(bytes.subarray(from, start))
			return { ready: Buffer.concat(pieces), left: Buffer.from(bytes.subarray(start)), ended }
		}
		pieces.push(bytes.subarray(from, places[first]), each[first]!.instead)
		ended ||= each[first]!.bytes === end
		from = places[first]! + each[first]!.bytes.length
	}
}

/** Where the end of `bytes` begins that is the beginning of a secret, or the end itself. */
function beginning(bytes: Buffer, from: number, each: Replaced[]) {
	const longest = each[0]?.bytes.length ?? 0
	for (let at = Math.max(from, bytes.length - longest + 1); at < bytes.length; at++) {
		const end = bytes.subarray(at)
		if (each.some(({ bytes: one }) => one.length > end.length && one[0] === end[0] && one.subarray(0, end.length).equals(end))) return at
	}
	return bytes.length
}
