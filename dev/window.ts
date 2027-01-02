// The real window, for a script that uses it as a person does: with the pointer and the keyboard of a screen. Where
// something is, the window says itself, on the inspect socket that Rune has in a debug build. The screen is an X server,
// such as Xvfb.

import { connect, type Socket } from "node:net"

/** Something in the window, as the inspect socket describes it. */
export interface Found {
	path: string
	key?: string
	label?: string
	text?: string
	/** From the left, from the top, width and height. */
	rect: [number, number, number, number]
	focused: boolean
}

/** What to look for: a key, words in a label, or words on the screen, and inside of what. */
export interface Query {
	key?: string
	label?: string
	text?: string
	within?: string
	role?: string
}

/** How long somebody reads before they answer. The window ignores an answer to what came less than half a second ago, and on
 * a slow computer it draws that late. Nothing in the window says when that is over. */
const READS_MS = 1200

/** So long something is at one place before it counts as still. Two looks can both be before it begins to move. */
const STILL_MS = 250

/** When to give up on something, so that the end says what was missing. Nothing takes nearly as long. */
export const PATIENCE_MS = 120_000

export class Window {
	#next = 0
	#rest = ""
	readonly #waits = new Map<number, { resolve: (value: any) => void; reject: (problem: Error) => void }>()

	readonly #socket: Socket
	#gone = false

	private constructor(
		socket: Socket,
		readonly display: string,
	) {
		this.#socket = socket
		// So that a letter of several bytes isn't cut in two.
		socket.setEncoding("utf8")
		this.#socket.on("data", (part) => this.#hear(String(part)))
		this.#socket.on("close", () => {
			this.#gone = true
			for (const { reject } of this.#waits.values()) reject(new Error("The window is gone."))
			this.#waits.clear()
		})
		this.#socket.on("error", () => {})
	}

	/** Waits for a window that was started with `--inspect-socket path`. */
	static async at(path: string, display: string): Promise<Window> {
		const socket = await until("the window", () => new Promise<Socket | undefined>((resolve) => {
			const socket = connect(path)
			socket.once("connect", () => resolve(socket))
			socket.once("error", () => resolve(undefined))
		}))
		return new Window(socket, display)
	}

	#hear(part: string) {
		const lines = (this.#rest + part).split("\n")
		this.#rest = lines.pop()!
		for (const line of lines) {
			const { id, result, error } = JSON.parse(line)
			const waits = this.#waits.get(id)
			this.#waits.delete(id)
			if (error) waits?.reject(new Error(`The window: ${error.message}`))
			else waits?.resolve(result)
		}
	}

	ask(method: string, params: object = {}): Promise<any> {
		const id = ++this.#next
		const answer = new Promise<any>((resolve, reject) => {
			// It can go right after somebody reached it, as the one for setting up does. Nobody would answer then.
			if (this.#gone) return reject(new Error("The window is gone."))
			this.#waits.set(id, { resolve, reject })
			this.#socket.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`)
		})
		return within(`an answer of the window to ${method} ${JSON.stringify(params)}`, answer)
	}

	/** All that fits now. */
	async all(query: Query): Promise<Found[]> {
		return (await this.ask("find", { ...query, limit: 50 })).candidates
	}

	/** Waits for something. When several fit, it is the first. */
	see(query: Query, limit?: number): Promise<Found> {
		return until(`${JSON.stringify(query)} in the window`, async () => (await this.all(query))[0], limit)
	}

	/** Waits until there is nothing of the kind any more. */
	async gone(query: Query, limit?: number) {
		await until(`the end of ${JSON.stringify(query)}`, async () => (await this.all(query)).length === 0, limit)
	}

	/** Puts the pointer on something that stands still, and presses the button. */
	async click(query: Query, limit?: number): Promise<Found> {
		const found = await this.point(query, limit)
		await this.#presses(query, found)
		return found
	}

	/** The same for an answer, such as to an approval, which somebody reads before. */
	async answer(query: Query, limit?: number): Promise<Found> {
		await this.point(query, limit)
		await Bun.sleep(READS_MS)
		// It may have moved meanwhile.
		const found = await this.point(query, limit)
		await this.#presses(query, found)
		return found
	}

	/** Presses the button, and says when and where. The window says with the same clock what it did then, when it is
	 * started with `PROJECTILE_COMMITTING_TRACE`, so a click that led nowhere can be followed. */
	async #presses(query: Query, found: Found) {
		console.log(clicked(Date.now(), query, found.rect))
		await this.#desk("click", "1")
	}

	async point(query: Query, limit?: number): Promise<Found> {
		const found = await this.#still(query, limit)
		const [left, top, width, height] = found.rect
		await this.#desk("mousemove", String(Math.round(left + width / 2)), String(Math.round(top + height / 2)))
		return found
	}

	async type(words: string) {
		await this.#desk("type", "--delay", "15", "--", words)
	}

	async press(...keys: string[]) {
		await this.#desk("key", ...keys)
	}

	/** Takes a picture of the whole screen. */
	async picture(path: string) {
		await run(["import", "-window", "root", path], this.display)
	}

	async #still(query: Query, limit?: number): Promise<Found> {
		let before = ""
		let since = Date.now()
		return until(`${JSON.stringify(query)} to stand still`, async () => {
			const [found] = await this.all(query)
			const now = JSON.stringify(found?.rect)
			if (now !== before) [before, since] = [now, Date.now()]
			return found !== undefined && Date.now() - since >= STILL_MS ? found : undefined
		}, limit)
	}

	#desk(...words: string[]) {
		return run(["xdotool", ...words], this.display)
	}
}

/** The line for a click at `at`, in milliseconds since 1970, like the lines of the window's trace. */
export function clicked(at: number, query: Query, rect: number[]): string {
	return `click ${at} ${JSON.stringify(query)} at ${JSON.stringify(rect)}`
}

async function run(command: string[], display: string) {
	const child = Bun.spawn(command, { env: { ...process.env, DISPLAY: display }, stdout: "ignore", stderr: "pipe" })
	if ((await child.exited) !== 0) throw new Error(`\`${command.join(" ")}\` failed: ${await new Response(child.stderr).text()}`)
}

/** Waits for `answer`, but not forever. */
async function within<T>(what: string, answer: Promise<T>, limit = PATIENCE_MS): Promise<T> {
	const { promise: late, reject } = Promise.withResolvers<never>()
	const timer = setTimeout(() => reject(new Error(`It took too long: ${what}`)), limit)
	try {
		return await Promise.race([answer, late])
	} finally {
		clearTimeout(timer)
	}
}

export async function until<T>(what: string, look: () => Promise<T | undefined | false>, limit = PATIENCE_MS): Promise<T> {
	const end = Date.now() + limit
	for (;;) {
		// What it asks may hang, such as a window that doesn't answer.
		const found = await within(what, look(), Math.max(end - Date.now(), 0))
		if (found) return found
		if (Date.now() > end) throw new Error(`It took too long: ${what}`)
		await Bun.sleep(100)
	}
}
