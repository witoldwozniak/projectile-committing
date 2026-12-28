// Runs programs for the plugin: with a time limit, without input, and with no secret in what comes back.

export type Env = Record<string, string | undefined>

export interface Ran {
	/** `undefined`: it didn't end by itself. */
	exit?: number
	out: string
	errors: string
	/** It took too long. */
	late: boolean
	/** It wrote more than is kept, so its beginning is missing. */
	cut: boolean
}

/** How much of a program's output is kept, when nobody says otherwise. */
const KEPT = 256 * 1024

export async function run(command: string[], options: { cwd: string; env: Env; limit?: number; signal?: AbortSignal; hide?: string[]; most?: number }): Promise<Ran> {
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
		const most = options.most ?? KEPT
		const [out, errors] = await Promise.all([text(child.stdout, most), text(child.stderr, most)])
		await child.exited
		const hide = options.hide ?? []
		return { ...(child.exitCode !== null && !late && { exit: child.exitCode }), out: hidden(out.kept, hide), errors: hidden(errors.kept, hide), late, cut: out.cut }
	} finally {
		clearTimeout(timer)
		options.signal?.removeEventListener("abort", end)
	}
}

/** What a program wrote as JSON, or `undefined` when it isn't all there. */
export function json<T>({ out, cut }: Ran): T | undefined {
	try {
		return cut ? undefined : (JSON.parse(out) as T)
	} catch {
		return undefined
	}
}

/** For what is read whole: nobody writes this much by hand. */
export const PLENTY = 32 * 1024 * 1024

async function text(stream: ReadableStream<Uint8Array>, most: number) {
	const decoder = new TextDecoder()
	let [kept, cut] = ["", false]
	for await (const piece of stream) {
		kept += decoder.decode(piece, { stream: true })
		cut ||= kept.length > most
		kept = kept.slice(-most)
	}
	return { kept, cut }
}

/** What stands where a secret was. */
export const HIDDEN = "[hidden]"

/** What has to be hidden for a secret: itself, each line of one with several, and all of these as Base64, which is how a
 * sign-in is sent. Every other changed form of it isn't seen. */
export function shapes(secret: string): string[] {
	const lines = secret.split(/\r?\n/).filter((line) => line.trim().length >= 6)
	const all = [secret, secret.trim(), ...(secret.trim().includes("\n") ? lines : [])]
	return [...new Set([...all, ...all.flatMap(encoded)])].filter((shape) => shape.length > 0).sort((a, b) => b.length - a.length)
}

/** Shorter pieces of Base64 could stand in any text. */
const SHORTEST = 8

/** What a text has in it as Base64, wherever it stands in what was encoded: three bytes become four characters, so there
 * are three ways. The characters at both ends are left out, because they also depend on what stands beside it. */
function encoded(text: string): string[] {
	const bytes = Buffer.from(text)
	const found = [0, 1, 2].map((before) =>
		Buffer.concat([Buffer.alloc(before), bytes])
			.toString("base64")
			.slice(Math.ceil((before * 8) / 6), Math.floor(((before + bytes.length) * 8) / 6)),
	)
	// The program `base64` begins a new line after 76 characters.
	const lines = found[0]!.length > 76 ? found[0]!.match(/.{1,76}/g)! : []
	return [...found, ...lines].filter((shape) => shape.length >= SHORTEST).flatMap((shape) => [shape, shape.replaceAll("+", "-").replaceAll("/", "_")])
}

export function hidden(text: string, secrets: string[]) {
	return secrets.flatMap(shapes).sort((a, b) => b.length - a.length).reduce((left, shape) => left.replaceAll(shape, HIDDEN), text)
}
