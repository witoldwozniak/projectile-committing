// Runs programs for the plugin: with a time limit, without input, and with no secret in what comes back.

import { Forms, merged, type Range } from "./forms.ts"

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
		const [bytes, forms] = [Buffer.from(this.kept), new Forms(secrets)]
		const [before, after] = forms.cut(bytes, TELLING)
		const ranges = forms.find(bytes, true).ranges
		if (this.cut && before > 0) ranges.push([0, before])
		if (!(this.closed && whole) && after > 0) ranges.push([bytes.length - after, bytes.length])
		return replaced(bytes, merged(ranges)).toString()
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

/** `text` without the secrets, in all the forms that `forms.ts` knows. For many texts `Forms` is made only once. */
export function hidden(text: string, secrets: string[] | Forms) {
	const bytes = Buffer.from(text)
	const { ranges } = (secrets instanceof Forms ? secrets : new Forms(secrets)).find(bytes, true)
	return ranges.length === 0 ? text : replaced(bytes, ranges).toString()
}

/** `value` with the secrets hidden in every text of it, also in what an error holds. Where there is something to hide it is a copy, and
 * its errors keep their class, because OpenCode tells by that what they say. */
export function hiddenIn<T>(value: T, forms: Forms): T {
	const copies = new Map<object, object>()
	let found = false
	const of = (one: unknown): unknown => {
		if (typeof one === "string") {
			const text = hidden(one, forms)
			found ||= text !== one
			return text
		}
		if (typeof one !== "object" || one === null) return one
		const kind = Object.getPrototypeOf(one)
		// Others, such as a date, aren't whole without what they keep inside. `_tag`: those of the library that OpenCode is made with.
		if (!Array.isArray(one) && !(one instanceof Error) && kind !== Object.prototype && kind !== null && typeof (one as { _tag?: unknown })._tag !== "string") return one
		const before = copies.get(one)
		if (before) return before
		const copy: object = Array.isArray(one) ? [] : Object.create(kind)
		copies.set(one, copy)
		for (const name of Reflect.ownKeys(one)) {
			const { ...property } = Object.getOwnPropertyDescriptor(one, name)!
			if ("value" in property) property.value = of(property.value)
			Object.defineProperty(copy, name, property)
		}
		return copy
	}
	const all = of(value) as T
	return found ? all : value
}

/** `bytes` with `[hidden]` in place of the ranges, which are in order. */
export function replaced(bytes: Buffer, ranges: Range[]) {
	const pieces: Buffer[] = []
	let at = 0
	for (const [from, to] of ranges) {
		pieces.push(bytes.subarray(at, from), Buffer.from(HIDDEN))
		at = to
	}
	return Buffer.concat([...pieces, bytes.subarray(at)])
}
