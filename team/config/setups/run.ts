// Runs programs for the plugin: with a time limit, without input, and with no secret in what comes back.

export type Env = Record<string, string | undefined>

export interface Ran {
	/** `undefined`: it didn't end by itself. */
	exit?: number
	out: string
	errors: string
	/** It took too long. */
	late: boolean
}

/** How much of a program's output is kept. */
const KEPT = 256 * 1024

export async function run(command: string[], options: { cwd: string; env: Env; limit?: number; signal?: AbortSignal; hide?: string[] }): Promise<Ran> {
	options.signal?.throwIfAborted()
	const child = Bun.spawn(command, { cwd: options.cwd, env: options.env, stdin: "ignore", stdout: "pipe", stderr: "pipe", detached: true })
	let late = false
	// Its whole group, because a shell's children would go on without it.
	const end = () => {
		try {
			process.kill(-child.pid, "SIGKILL")
		} catch {
			// It ended in the same moment.
		}
	}
	const timer = options.limit === undefined ? undefined : setTimeout(() => ((late = true), end()), options.limit)
	options.signal?.addEventListener("abort", end, { once: true })
	try {
		const [out, errors] = await Promise.all([text(child.stdout), text(child.stderr)])
		await child.exited
		const hide = options.hide ?? []
		return { ...(child.exitCode !== null && !late && { exit: child.exitCode }), out: hidden(out, hide), errors: hidden(errors, hide), late }
	} finally {
		clearTimeout(timer)
		options.signal?.removeEventListener("abort", end)
	}
}

async function text(stream: ReadableStream<Uint8Array>) {
	const decoder = new TextDecoder()
	let kept = ""
	for await (const piece of stream) kept = (kept + decoder.decode(piece, { stream: true })).slice(-KEPT)
	return kept
}

/** What stands where a secret was. */
export const HIDDEN = "[hidden]"

/** What has to be hidden for a secret: itself, and each line of one with several. */
export function shapes(secret: string): string[] {
	const lines = secret.split(/\r?\n/).filter((line) => line.trim().length >= 6)
	const all = [secret, secret.trim(), ...(secret.trim().includes("\n") ? lines : [])]
	return [...new Set(all)].filter((shape) => shape.length > 0).sort((a, b) => b.length - a.length)
}

export function hidden(text: string, secrets: string[]) {
	return secrets.flatMap(shapes).sort((a, b) => b.length - a.length).reduce((left, shape) => left.replaceAll(shape, HIDDEN), text)
}
