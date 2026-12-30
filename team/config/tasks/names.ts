// Hides the names of models in what an agent wrote during a duel. The window does the same with what it hears from the harness
// (crates/types/src/blind.rs), by the same rules: the tests of both use names.json.

import plain from "./plain-words.json"

export const HIDDEN = "[hidden]"
/** A shorter part of a name stands in too many other words. */
const SHORTEST = 3

const words = (name: string) => name.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean)
const isPlain = (word: string) => plain.words.includes(word) || !/\p{L}/u.test(word)

/** What to look for: each name whole, however its words are put together, and each word of it that is no ordinary one. */
export function patterns(names: Iterable<string>): RegExp | undefined {
	const found = new Set<string>()
	for (const name of names) {
		const parts = words(name)
		if (parts.some((part) => !isPlain(part))) found.add(parts.join("[^\\p{L}\\p{N}]{0,3}"))
		for (const part of parts) if ([...part].length >= SHORTEST && !isPlain(part)) found.add(part)
	}
	if (found.size === 0) return undefined
	// The longest first, so that a whole name goes at once.
	const all = [...found].sort((a, b) => b.length - a.length || (a < b ? -1 : 1))
	return new RegExp(`(?<![\\p{L}\\p{N}])(?:${all.join("|")})(?![\\p{L}])`, "giu")
}

export function hide(text: string, names: Iterable<string>): string {
	const pattern = patterns(names)
	return pattern ? text.replace(pattern, HIDDEN) : text
}
