// Keeps the display of each conversation and thread, and changes one at a time.

import { type Canvas, current, EMPTY, isAt, renamed, tabs } from "./layout.ts"
import { SHOWN } from "./recent.ts"
import { MADE } from "./trash.ts"

/** The storage of a plugin, as far as it's needed here. */
export interface Storage {
	get(key: string): Promise<unknown>
	set(key: string, value: any): Promise<void>
	remove(key: string): Promise<void>
	scan(options: { prefix: string; after?: string }): Promise<{ entries: readonly { key: string }[]; next?: string }>
}

/** Before the id of a conversation that OpenCode doesn't know: since when, in milliseconds since 1970. */
const MISSING = "missing:"
/** So long a display waits for its conversation. */
const WAITS = 7 * 24 * 60 * 60_000

export class Store {
	readonly #storage: Storage
	readonly #changed: (session: string, canvas: Canvas) => Promise<void>
	/** The last change that was asked for. The next one waits for it, so none is lost. */
	#last: Promise<unknown> = Promise.resolve()

	constructor(storage: Storage, changed: (session: string, canvas: Canvas) => Promise<void>) {
		this.#storage = storage
		this.#changed = changed
	}

	async read(session: string): Promise<Canvas> {
		const stored = (await this.#storage.get(session)) as Parameters<typeof current>[0] | undefined
		return stored ? current(stored) : EMPTY
	}

	change(session: string, change: (canvas: Canvas) => Canvas): Promise<Canvas> {
		return this.#inTurn(async () => {
			const canvas = change(await this.read(session))
			await this.#storage.set(session, canvas)
			// Somebody uses it, so the time begins anew. The plugin of another project may have noted it.
			await this.#storage.remove(MISSING + session)
			await this.#changed(session, canvas)
			return canvas
		})
	}

	forget(session: string): Promise<void> {
		return this.#inTurn(async () => {
			await this.#storage.remove(session)
			await this.#storage.remove(MISSING + session)
		})
	}

	/** Forgets the conversations that were deleted while no plugin listened: it's loaded only while a project is in use. One without
	 * a message is missing too, although it may be open in a window. So a display goes only when that is so for a week. */
	async forgetUnless(exists: (session: string) => Promise<boolean>, now = Date.now()): Promise<void> {
		for (const session of await this.#sessions()) {
			if (await exists(session)) {
				await this.#storage.remove(MISSING + session)
				continue
			}
			const since = (await this.#storage.get(MISSING + session)) as number | undefined
			if (since === undefined) await this.#storage.set(MISSING + session, now)
			else if (now - since >= WAITS) await this.forget(session)
		}
	}

	/** The conversations that have the file `path` of their folder on their display. */
	async showing(path: string): Promise<string[]> {
		const found: string[] = []
		for (const session of await this.#sessions())
			if (tabs(await this.read(session)).some(({ item }) => item.kind === "file" && item.path === path)) found.push(session)
		return found
	}

	/** The conversations that have `path` of their folder on their display, or something in it. */
	async showingIn(path: string): Promise<string[]> {
		const found: string[] = []
		for (const session of await this.#sessions()) if (tabs(await this.read(session)).some(({ item }) => isAt(item, path))) found.push(session)
		return found
	}

	/** The file or folder `from` is `to` now. */
	rename(session: string, from: string, to: string) {
		return this.change(session, (canvas) => renamed(canvas, from, to))
	}

	async #sessions(): Promise<string[]> {
		const all: string[] = []
		let after: string | undefined
		do {
			const { entries, next } = await this.#storage.scan({ prefix: "", ...(after !== undefined && { after }) })
			all.push(...entries.map(({ key }) => key).filter((key) => ![MADE, MISSING, SHOWN].some((other) => key.startsWith(other))))
			after = next
		} while (after !== undefined)
		return all
	}

	#inTurn<T>(work: () => Promise<T>): Promise<T> {
		const turn = this.#last.then(work)
		// Whoever asked for it hears of a failure. The next one goes ahead anyway.
		this.#last = turn.catch(() => {})
		return turn
	}
}
