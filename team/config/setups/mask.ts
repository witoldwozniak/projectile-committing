// Stands in for the shell of a command that gets secrets. It runs the real shell with the same words and passes on what
// it writes, with every secret hidden. So a secret that a command prints reaches no message, no log and no file of
// OpenCode's. OpenCode starts it through the scripts that shims.ts writes, with these variables:
//
//   PROJECTILE_COMMITTING_SHELL    the real shell
//   PROJECTILE_COMMITTING_HIDDEN   the names of the variables with secrets, with commas between them
//
// What hides them is a second process of this file. It lives as long as anything writes to it, so a server that a command
// leaves in the background goes on, and the command itself ends when its shell does.

import { closeSync, constants, createReadStream, mkdtempSync, openSync, rmSync, writeSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { HIDDEN, shapes } from "./run.ts"

const FILTER = "--filter"
/** Nothing more is coming from a shell that ended when nothing came for this long. */
const QUIET_MS = 60

const { PROJECTILE_COMMITTING_SHELL: shell, PROJECTILE_COMMITTING_HIDDEN: names, ...rest } = process.env
if (!shell || !names) throw new Error("mask: this is started by the plugin only")
const env: Record<string, string | undefined> = rest
delete env.BUN_BE_BUN
const secrets = names.split(",").flatMap((name) => shapes(env[name] ?? "")).map((shape) => Buffer.from(shape)).sort((a, b) => b.length - a.length)
const instead = Buffer.from(HIDDEN)

if (process.argv[2] === FILTER) await filter()
else await main(shell)

async function main(shell: string) {
	const [out, errors] = [pipe(), pipe()]
	const quiet = Promise.withResolvers<void>()
	const filter = Bun.spawn([process.execPath, import.meta.path, FILTER], {
		env: process.env,
		stdio: ["ignore", "inherit", "inherit", out.read, errors.read],
		ipc: () => quiet.resolve(),
	})
	const child = Bun.spawn([shell, ...process.argv.slice(2)], { env, stdio: ["inherit", out.write, errors.write] })
	for (const end of [out.read, out.write, errors.read, errors.write]) closeSync(end)
	for (const signal of ["SIGINT", "SIGTERM", "SIGHUP", "SIGQUIT"] as const) process.on(signal, () => child.kill(signal))
	await child.exited
	if (filter.exitCode === null) filter.send("ended")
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
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-pipe-"))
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

async function filter() {
	let last = Date.now()
	process.on("message", async () => {
		while (Date.now() - last < QUIET_MS) await Bun.sleep(QUIET_MS / 3)
		process.send?.("quiet")
		process.disconnect?.()
	})
	// The shell gets the signals. This ends when nobody writes any more.
	for (const signal of ["SIGINT", "SIGTERM", "SIGHUP", "SIGQUIT"] as const) process.on(signal, () => {})
	const pass = async (from: number, to: number) => {
		let held: Buffer = Buffer.alloc(0)
		for await (const piece of createReadStream("", { fd: from }) as AsyncIterable<Buffer>) {
			const { ready, left } = hide(Buffer.concat([held, piece]))
			held = left
			write(to, ready)
			last = Date.now()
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

/** Hides the secrets in `bytes`, and keeps back an end that could be the beginning of one. */
function hide(bytes: Buffer): { ready: Buffer; left: Buffer } {
	const pieces: Buffer[] = []
	let from = 0
	for (;;) {
		let found: { at: number; length: number } | undefined
		for (const secret of secrets) {
			const at = bytes.indexOf(secret, from)
			if (at >= 0 && (!found || at < found.at)) found = { at, length: secret.length }
		}
		// A longer secret that begins earlier, or at the same place, may still be coming.
		const start = beginning(bytes, from)
		if (!found || start < found.at) {
			pieces.push(bytes.subarray(from, start))
			return { ready: Buffer.concat(pieces), left: Buffer.from(bytes.subarray(start)) }
		}
		pieces.push(bytes.subarray(from, found.at), instead)
		from = found.at + found.length
	}
}

/** Where the end of `bytes` begins that is the beginning of a secret, or the end itself. */
function beginning(bytes: Buffer, from: number) {
	const longest = secrets[0]?.length ?? 0
	for (let at = Math.max(from, bytes.length - longest + 1); at < bytes.length; at++) {
		const end = bytes.subarray(at)
		if (secrets.some((secret) => secret.length > end.length && secret.subarray(0, end.length).equals(end))) return at
	}
	return bytes.length
}
