// Stands in for the shell of an agent's command. It runs the real shell with the same words and passes on what it writes,
// with every secret hidden, and with the sign-ins of the server hidden too: as they are, and in the forms that programs print
// by themselves (forms.ts). So a secret that is printed by accident doesn't get into a message, a log or a file of OpenCode's.
// This is no wall: an agent that wants to can print a secret changed in another way, and only a command without the secret, or
// a sandbox, prevents that.
//
// OpenCode starts it through the script of shells.ts. It asks the plugin for the real shell, the secrets and what to hide, and
// gets them into a pipe of its own once the plugin has looked at who it is. So none of it is in the variables that OpenCode
// hands over.
//
// What hides them is a second process of this file. It lives as long as anything writes to it, so a server that a command
// leaves in the background goes on, and the command itself ends when its shell does.

import { closeSync, constants, createReadStream, mkdtempSync, openSync, readFileSync, rmSync, writeSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { Forms } from "./forms.ts"
import { PLAIN } from "./ours.ts"
import { replaced } from "./run.ts"
import { FOLDER, given, type Handed, PIPE } from "./shells.ts"

const FILTER = "--filter"

const { PROJECTILE_COMMITTING_SOCKET: socket, PROJECTILE_COMMITTING_END: end, [FOLDER]: folder } = process.env
const OURS = ["BUN_BE_BUN", "PROJECTILE_COMMITTING_SOCKET", "PROJECTILE_COMMITTING_END", "PROJECTILE_COMMITTING_CALLED", FOLDER]
/** What the command gets: nothing of ours, and what is meant for it alone under its own name. */
const env = given(Object.fromEntries(Object.entries(process.env).filter(([name]) => !OURS.includes(name))))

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
		if (Bun.spawnSync(["/usr/bin/mkfifo", "-m", "600", path]).exitCode !== 0) throw new Error("mask: no pipe can be made for the output")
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
	const forms = new Forms(hide)
	// The shell gets the signals. This ends when nobody writes any more.
	for (const signal of ["SIGINT", "SIGTERM", "SIGHUP", "SIGQUIT"] as const) process.on(signal, () => {})
	let writing = 2
	const pass = async (from: number, to: number) => {
		/** What could still be the beginning of a secret, or of the end. */
		let held: Buffer = Buffer.alloc(0)
		/** `last`: what comes later has nothing to do with it. */
		const read = (bytes: Buffer, last: boolean) => {
			const { ranges, safe } = forms.find(bytes, last)
			write(to, replaced(bytes.subarray(0, safe), ranges))
			return Buffer.from(bytes.subarray(safe))
		}
		for await (const piece of createReadStream("", { fd: from }) as AsyncIterable<Buffer>) {
			let bytes = Buffer.concat([held, piece])
			const at = bytes.indexOf(end)
			if (at >= 0) {
				read(bytes.subarray(0, at), true)
				// What the command left in the background may have written behind it.
				bytes = bytes.subarray(at + end.length)
				if (--writing === 0) {
					process.send?.("ended")
					process.disconnect?.()
				}
			}
			const begins = beginning(bytes, end)
			held = Buffer.concat([read(bytes.subarray(0, begins), false), bytes.subarray(begins)])
		}
		read(held, true)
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

/** Where the end of `bytes` begins that is the beginning of `word`. */
function beginning(bytes: Buffer, word: Buffer) {
	for (let at = Math.max(0, bytes.length - word.length + 1); at < bytes.length; at++) if (bytes[at] === word[0] && word.compare(bytes, at, bytes.length, 0, bytes.length - at) === 0) return at
	return bytes.length
}
