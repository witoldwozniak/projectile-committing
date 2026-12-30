// What a run does while its provider can't be reached: it waits, and goes on when something answers there again. OpenCode tries
// again by itself for about a minute and a half, and then the run would end as failed, with the task that it works on.

import type { Failure } from "./harness.ts"

/** What Bun and Node call a connection that didn't come about. A certificate that isn't trusted, for example, is no such thing. */
const NOT_THERE = new Set(["ECONNREFUSED", "ConnectionRefused", "ENOTFOUND", "EAI_AGAIN", "DNSException", "ENETUNREACH", "EHOSTUNREACH", "ENETDOWN", "ECONNRESET", "ETIMEDOUT", "ConnectionClosed", "FailedToOpenSocket", "UND_ERR_CONNECT_TIMEOUT", "UND_ERR_SOCKET"])
/** So long one knock may take. */
const KNOCK_MS = 10_000

/** Whether anything answers at `address`, whatever it says. Nothing about the conversation goes there, and no model is asked. It
 * takes the same way as OpenCode's own requests, also through a proxy. */
export async function answers(address: string): Promise<boolean> {
	try {
		await (await fetch(new URL(address).origin, { method: "HEAD", redirect: "manual", signal: AbortSignal.timeout(KNOCK_MS) })).body?.cancel()
		return true
	} catch (problem) {
		const { name, code, cause } = problem as { name?: string; code?: string; cause?: { code?: string } }
		return name !== "TimeoutError" && !NOT_THERE.has(code ?? cause?.code ?? "")
	}
}

/** Claude Code's own program, which talks to its service itself. */
const CLAUDE = "claude-agent"
/** What OpenCode names as the address of every provider that it reaches through the AI SDK. There is nothing. */
const NOWHERE = "ai-sdk.local"

/** Whether a request failed because nothing could be reached. OpenCode says it by the type, and Claude Code's program at the end of
 * its words: "API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)". */
function away(provider: string, { type, message = "" }: Failure): boolean {
	return provider === CLAUDE ? NOT_THERE.has(/\(([A-Za-z_]+)\)\s*$/.exec(message)?.[1] ?? "") : type === "provider.transport"
}

export class Network {
	/** Where the last request of each conversation went. */
	readonly #addresses = new Map<string, string>()

	/** `pauses`: the seconds between two knocks, the last one for good. `runs`: whether the conversation still works. */
	constructor(
		readonly pauses: number[],
		readonly runs: (session: string) => Promise<boolean>,
		readonly knocks = answers,
	) {}

	asks(session: string, provider: string, address: string | undefined) {
		const at = provider === CLAUDE ? process.env.ANTHROPIC_BASE_URL || "https://api.anthropic.com" : address
		if (at && URL.canParse(at) && new URL(at).hostname !== NOWHERE) this.#addresses.set(session, at)
		else this.#addresses.delete(session)
	}

	/** A request of `session` failed with `error`. Returns once it is worth another try, and whether there is to be one whatever OpenCode
	 * thinks. The first time nobody waits here: a connection that broke once is no outage, and with that try the window hears of it. */
	async back(session: string, provider: string, error: Failure, attempt: number): Promise<boolean> {
		const address = this.#addresses.get(session)
		if (!address || !away(provider, error)) return false
		// OpenCode tries nothing again there, because the program has done that itself, for three minutes.
		const again = provider === CLAUDE
		if (attempt <= 2) return again
		let waited = false
		for (let at = 0; !(await this.knocks(address)); at++) {
			waited = true
			await Bun.sleep(this.pauses[Math.min(at, this.pauses.length - 1)]! * 1000)
			// The user stopped it, or it is over in another way.
			if (!(await this.runs(session))) return false
		}
		return again || waited
	}
}
