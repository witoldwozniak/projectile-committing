// Which files the user types in, and in which tab they are. Agents wait: they can't change such a file, cover the tab or close it. The
// window says so again while it goes on, with the time until which it holds, so a window that crashed locks nothing for long.

import { realpath } from "node:fs/promises"
import { resolve } from "node:path"
import { Refusal } from "./layout.ts"

/** The most a window can ask for at once. */
const LONGEST = 10 * 60_000

export class Typing {
	/** Until when, by the file's full path. All sessions of the folder share it. */
	readonly #until = new Map<string, number>()
	/** Until when the user is in a tab, by its session and number. */
	readonly #tabs = new Map<string, number>()

	/** The user types in `path` until `until`. A time that has passed ends it. */
	async set(directory: string, path: string, until: number, now = Date.now()) {
		const file = await full(directory, path)
		hold(this.#until, file, until, now)
	}

	/** The user is in the tab `tab` of `session` until `until`. */
	setTab(session: string, tab: string, until: number, now = Date.now()) {
		hold(this.#tabs, name(session, tab), until, now)
	}

	hasTab(session: string, tab: string, now = Date.now()): boolean {
		return holds(this.#tabs, name(session, tab), now)
	}

	async has(directory: string, path: string, now = Date.now()): Promise<boolean> {
		if (this.#until.size === 0) return false
		return holds(this.#until, await full(directory, path), now)
	}

	/** Refuses a tool that would change a file the user types in. */
	async check(directory: string, tool: string, input: unknown) {
		for (const path of targets(tool, input))
			if (await this.has(directory, path))
				throw new Refusal(
					`The user types in ${JSON.stringify(path)} now, so it can't be changed. It's free again a few minutes after they stop. Go on with something else, or ask them.`,
				)
	}
}

const name = (session: string, tab: string) => JSON.stringify([session, tab])

function hold(all: Map<string, number>, key: string, until: number, now: number) {
	if (until <= now) all.delete(key)
	else all.set(key, Math.min(until, now + LONGEST))
}

function holds(all: Map<string, number>, key: string, now: number): boolean {
	const until = all.get(key)
	if (until !== undefined && until <= now) all.delete(key)
	return until !== undefined && until > now
}

/** The files that a tool of OpenCode's is about to change. A shell command can change any, and nothing here can tell. */
export function targets(tool: string, input: unknown): string[] {
	const { path, patchText } = (input ?? {}) as { path?: unknown; patchText?: unknown }
	if (tool === "edit" || tool === "write") return typeof path === "string" ? [path] : []
	if (tool === "patch" && typeof patchText === "string")
		return [...patchText.matchAll(/^\s*\*\*\* (?:Add File|Update File|Delete File|Move to):(.+)$/gm)].map(([, file]) => file!.trim())
	return []
}

/** One name for each file, also when a link leads to it. */
async function full(directory: string, path: string): Promise<string> {
	const file = resolve(directory, path)
	return realpath(file).catch(() => file)
}
