// What a search may give back. OpenCode asks about a search by the words that are looked for, not by the files it goes through, so
// "accept edits" gave out the lines of an `.env`, while reading that file is asked about.

import { statSync } from "node:fs"
import { join, relative, resolve, sep } from "node:path"
import { last, match, type Rule } from "../setups/denied.ts"
import { inside, real, rootsOf, stricter, written } from "./links.ts"
import { LINE, type Match, SUBMATCHES } from "./search.ts"

type Effect = Rule["effect"]

export interface Place {
	/** The folder of the conversation, and that of its project. */
	folder: string
	project: string
	rules: readonly Rule[]
}

/** What the rules say about reading a file, under the name it has and under the one it really is. */
export function reading(path: string, { folder, project, rules }: Place): Effect {
	const named = written(folder, path)
	const to = real(named)
	if (to === undefined) return "ask"
	const nameIn = (roots: string[], place: string) => (roots.some((root) => inside(root, place)) ? relative(roots[0]!, place) : place)
	const roots = rootsOf(folder, project)
	const names = [nameIn(roots, named), nameIn(roots.map((root) => real(root) ?? root), to)]
	return names.map((name) => last(rules, "read", name)?.effect ?? "ask").reduce(stricter)
}

/** Which of the files that a search from `root` finds can't be read freely: `reading` for very many at once. A search follows no
 * links, so only `root` itself can be behind one. */
export function closed<File extends { path: string }>(all: readonly File[], root: string, { folder, project, rules }: Place): File[] {
	const to = real(root)
	if (to === undefined) return [...all]
	const plain = (text: string) => text.replaceAll("\\", "/").toLowerCase()
	// Most names don't even hold the longest piece of a pattern, such as ".env".
	const pieces = kept(rules).map((name) => plain(name).split(/[*?]+/).map((piece) => piece.trim()).sort((a, b) => b.length - a.length)[0]!)
	const roots = rootsOf(folder, project)
	const places = [{ at: root, roots }, { at: to, roots: roots.map((root) => real(root) ?? root) }]
	return all.filter(({ path }) =>
		places.some(({ at, roots }) => {
			const place = join(at, path)
			const name = place.startsWith(roots[0]! + sep) ? place.slice(roots[0]!.length + 1) : roots.some((root) => inside(root, place)) ? relative(roots[0]!, place) : place
			const text = plain(name)
			return pieces.some((piece) => text.includes(piece)) && last(rules, "read", name)?.effect !== "allow"
		}),
	)
}

/** The names of files that can't be read without a question, as the rules write them. */
export function kept(rules: readonly Rule[]): string[] {
	let names = ["*"]
	for (const { action, resource, effect } of rules) {
		if (!match("read", action)) continue
		names = resource === "*" ? [] : names.filter((name) => name !== resource)
		if (effect !== "allow") names.push(resource)
	}
	return names
}

const isFile = (path: string) => {
	try {
		return statSync(path).isFile()
	} catch {
		return false
	}
}

/** Whether a search is in this one file, which it then names. */
export const inFile = (path: string | undefined, folder: string) => path !== undefined && isFile(written(folder, path))

/** Why a search in this one file isn't free, or nothing when it is. */
export function searched(path: string, place: Place): { effect: Effect; why: string } | undefined {
	if (!inFile(path, place.folder)) return undefined
	const effect = reading(path, place)
	return effect === "allow" ? undefined : { effect, why: `This search shows what is in “${path}”, which can't be read without a question either.` }
}

/** The files that a patch gives another name, from what OpenCode shows of it: each has the new name, and the old one in its patch. */
export function moved(metadata: Record<string, unknown> | undefined, folder: string): { from: string; to: string }[] {
	const files = Array.isArray(metadata?.files) ? (metadata.files as { file?: unknown; patch?: unknown }[]) : []
	return files.flatMap(({ file, patch }) => {
		const from = typeof patch === "string" ? /^Index: (.+)$/m.exec(patch)?.[1] : undefined
		return from !== undefined && typeof file === "string" && resolve(folder, from) !== resolve(folder, file) ? [{ from, to: file }] : []
	})
}

/** Why a patch isn't free that gives a file another name, under which anybody could read it. */
export function renamed(metadata: Record<string, unknown> | undefined, place: Place): { effect: Effect; why: string } | undefined {
	for (const { from, to } of moved(metadata, place.folder)) {
		const effect = reading(from, place)
		if (effect !== "allow") return { effect, why: `This gives “${relative(place.folder, resolve(place.folder, from))}”, which can't be read without a question, the name “${to}”.` }
	}
	return undefined
}

/** How many lines OpenCode's search gives when nobody says. */
export const USUAL = 100
/** As much text as OpenCode gives an agent at once. */
const BYTES = 50 * 1024
/** So many files that were left out are named. */
const NAMED = 10

/** The result of a search in `root` that left out the files `without`, for the agent, in OpenCode's words. `found` has one line more than it asked for
 * when there are more. */
export function shown(found: readonly Match[], limit: number, without: readonly string[], root: string, folder: string) {
	const given = found.slice(0, limit).map((match) => ({ ...match, entry: { ...match.entry, path: relative(folder, resolve(root, match.entry.path)) } }))
	const names = [...without].sort().slice(0, NAMED).map((path) => relative(folder, resolve(root, path)))
	const more = without.length - names.length
	const note = without.length > 0 && `(Not searched: ${names.join(", ")}${more > 0 ? `, and ${more} more` : ""}. They can't be read without a question: use \`read\`, or \`grep\` with the file itself as \`path\`, and the user is asked.)`
	const lines = [given.length === 0 ? "No matches found" : `Found ${given.length} matches`]
	let bytes = Buffer.byteLength(lines[0]!) + Buffer.byteLength(note || "")
	let [file, count] = ["", 0]
	for (const { entry, line, text, submatches } of given) {
		const others = submatches.length > 1 && text.length > LINE ? ` (${submatches.length < SUBMATCHES ? submatches.length : `${submatches.length}+`} matches, showing the first)` : ""
		const next = [...(entry.path === file ? [] : [...(file ? [""] : []), `${resolve(folder, entry.path)}:`]), `  Line ${line}${others}: ${text}`]
		bytes += next.reduce((sum, one) => sum + Buffer.byteLength(one) + 1, 0)
		if (bytes > BYTES - 1024) break
		lines.push(...next)
		file = entry.path
		count++
	}
	const truncated = count < found.length
	if (truncated) lines.push("", `(Results are truncated: showing first ${count} results. Consider using a more specific path or pattern.)`)
	return { output: given, content: [...lines, ...(note ? ["", note] : [])].join("\n"), metadata: { matches: given.length, truncated } }
}
