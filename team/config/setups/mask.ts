// Stands in for the shell of a command that gets secrets. It runs the real shell with the same words and passes on what
// it writes, with every secret hidden. So a secret that a command prints reaches no message, no log and no file of
// OpenCode's. OpenCode starts it through the scripts that shims.ts writes, with these variables:
//
//   PROJECTILE_COMMITTING_SHELL    the real shell
//   PROJECTILE_COMMITTING_HIDDEN   the names of the variables with secrets, with commas between them

import { HIDDEN, shapes } from "./run.ts"

const { PROJECTILE_COMMITTING_SHELL: shell, PROJECTILE_COMMITTING_HIDDEN: names, ...rest } = process.env
if (!shell || !names) throw new Error("mask: this is started by the plugin only")
const env: Record<string, string | undefined> = rest
delete env.BUN_BE_BUN
const secrets = names.split(",").flatMap((name) => shapes(env[name] ?? "")).map((shape) => Buffer.from(shape)).sort((a, b) => b.length - a.length)
const instead = Buffer.from(HIDDEN)

const child = Bun.spawn([shell, ...process.argv.slice(2)], { env, stdin: "inherit", stdout: "pipe", stderr: "pipe" })
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP", "SIGQUIT"] as const) process.on(signal, () => child.kill(signal))
await Promise.all([pass(child.stdout, 1), pass(child.stderr, 2)])
await child.exited
if (child.signalCode) {
	process.removeAllListeners(child.signalCode)
	process.kill(process.pid, child.signalCode)
	await Bun.sleep(1000)
}
process.exit(child.exitCode ?? 1)

async function pass(stream: ReadableStream<Uint8Array>, to: 1 | 2) {
	const out = to === 1 ? process.stdout : process.stderr
	const write = (bytes: Uint8Array) => new Promise<void>((done) => (bytes.length > 0 ? out.write(bytes, () => done()) : done()))
	let held: Buffer = Buffer.alloc(0)
	for await (const piece of stream) {
		const { ready, left } = hide(Buffer.concat([held, piece]))
		held = left
		await write(ready)
	}
	await write(held)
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
