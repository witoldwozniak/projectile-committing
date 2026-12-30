// Tries a key for an AI provider before it is saved, with a question that costs nothing: which models there are, or what the
// key is. `keys.json` says where each provider answers that and how it says that it doesn't know the key. The window reads the
// same file for the pages where one gets a key.
//
// The key goes to its provider only. No word of the answer is passed on, because some providers repeat a part of the key.

import known from "./keys.json"

interface Asks {
	service: string
	url: string
	/** Where the key goes, and what stands before it. */
	header: string
	before?: string
	more?: Record<string, string>
	/** How it says that it doesn't know the key: with this status, and with these words in the answer. */
	wrong: { status: number; says?: string }[]
	/** The page where one gets a key. */
	get: string
}

export type Tried = { is: "works" } | { is: "wrong" } | { is: "not_tried"; why: string }

const LIMIT = 10_000
/** Longer answers are read only so far: lists of models are long, and refusals are short. */
const READ = 4096

export async function tryKey(service: string, key: string, all: Asks[] = known, limit = LIMIT): Promise<Tried> {
	const asks = all.find((one) => one.service === service)
	if (!asks) return { is: "not_tried", why: "The app doesn't know how to ask this provider." }
	// Such a key can't even be sent.
	if (!/^[\x21-\x7e]+$/.test(key)) return { is: "wrong" }
	try {
		const answer = await fetch(asks.url, { headers: { ...asks.more, [asks.header]: `${asks.before ?? ""}${key}` }, redirect: "error", signal: AbortSignal.timeout(limit) })
		if (answer.ok) {
			await answer.body?.cancel()
			return { is: "works" }
		}
		const said = (await answer.text()).slice(0, READ)
		if (asks.wrong.some(({ status, says }) => answer.status === status && (says === undefined || said.includes(says)))) return { is: "wrong" }
		return { is: "not_tried", why: `The provider answered with ${answer.status}.` }
	} catch {
		// The words of the error can hold the address and more.
		return { is: "not_tried", why: "The provider couldn't be reached." }
	}
}
