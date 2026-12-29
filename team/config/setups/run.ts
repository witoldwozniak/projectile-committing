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
		const outputs = [new Output(child.stdout, most), new Output(child.stderr, most)] as const
		await child.exited
		// What it left behind has no limit.
		clearTimeout(timer)
		await through(outputs)
		const [out, errors] = outputs
		const hide = options.hide ?? []
		// One that was ended may have been in the middle of a word.
		const whole = child.exitCode !== null && !late
		return { ...(whole && { exit: child.exitCode! }), out: out.without(hide, whole), errors: errors.without(hide, whole), late, cut: out.cut }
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

/** A shorter part of a secret says nothing, and could stand in any text. */
const TELLING = 4

/** What a program writes. It is read to its end, also when nobody looks at it any more: whoever writes where nobody reads is
 * ended by that. */
class Output {
	kept = ""
	cut = false
	closed = false
	readonly end: Promise<void>
	#full = false

	constructor(stream: ReadableStream<Uint8Array>, most: number) {
		this.end = this.#read(stream, most)
		// Whoever waits for it hears it. Later nobody does.
		this.end.catch(() => {})
	}

	async #read(stream: ReadableStream<Uint8Array>, most: number) {
		const decoder = new TextDecoder()
		for await (const piece of stream) {
			if (this.#full) continue
			this.kept += decoder.decode(piece, { stream: true })
			this.cut ||= this.kept.length > most
			this.kept = this.kept.slice(-most)
		}
		this.closed = true
	}

	/** What was kept, with the secrets hidden, also one of which only a part was kept. `whole`: the program ended by itself. */
	without(secrets: string[], whole: boolean) {
		const text = hidden(this.kept, secrets)
		const all = secrets.flatMap(shapes)
		const longest = (part: (shape: string, length: number) => boolean) => Math.max(0, ...all.map((shape) => Array.from({ length: shape.length }, (_, less) => shape.length - less).find((length) => length >= TELLING && part(shape, length)) ?? 0))
		const before = this.cut ? longest((shape, length) => text.startsWith(shape.slice(-length))) : 0
		const after = this.closed && whole ? 0 : longest((shape, length) => text.endsWith(shape.slice(0, length)))
		return (before ? HIDDEN : "") + text.slice(before, Math.max(before, text.length - after)) + (after ? HIDDEN : "")
	}

	/** Keeps nothing of what comes from now on. */
	enough() {
		this.#full = true
	}
}

/** How often is waited for output that is still open, and how long each time. Bun has read all that a program wrote before it says
 * that it ended, as far as run.test.ts can tell. This is for the case that it once hasn't: more than one wait, because after a
 * moment in which the server did something else, the time is over before anything is read. */
const WAITS = { times: 8, ms: 25 }

/** Waits until all is read that a program wrote which has ended. Its output stays open when it left another one behind, such as
 * a watcher that a hook of Git starts, and that one may run for ever. */
async function through(outputs: readonly Output[]) {
	const end = Promise.all(outputs.map(({ end }) => end))
	for (let wait = 0; wait < WAITS.times && !outputs.every(({ closed }) => closed); wait++) await Promise.race([end, Bun.sleep(WAITS.ms)])
	for (const output of outputs) output.enough()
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
