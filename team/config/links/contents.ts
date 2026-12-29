// What a search may give back. OpenCode asks about a search by the words that are looked for, not by the files it goes through, so
// "accept edits" gave out the lines of an `.env`, while reading that file is asked about.

import { statSync } from "node:fs"
import { relative, resolve } from "node:path"
import { last, type Rule } from "../setups/denied.ts"
import { inside, real, rootsOf, stricter, written } from "./links.ts"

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

/** The names of files that can't be read without a question, as the rules write them. */
export function kept(rules: readonly Rule[]): string[] {
	let names = ["*"]
	for (const { action, resource, effect } of rules) {
		if (action !== "read" && action !== "*") continue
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

export interface Match {
	entry: { path: string }
	line: number
	text: string
	submatches: readonly unknown[]
}

/** How many lines OpenCode's search gives when nobody says. */
export const USUAL = 100
/** So many lines may be in files that are left out before others are missing for them. */
export const SPARE = 2000
/** As much text as OpenCode gives an agent at once. */
const BYTES = 50 * 1024

/** The result of a search without the files that can't be read freely. The agent is told each time that they were left out, and
 * never whether something was found in them: with that it could guess a password letter by letter. */
export function shown(matches: readonly Match[], cut: boolean, limit: number | undefined, place: Place) {
	const judged = new Map<string, boolean>()
	const free = (path: string) => {
		if (!judged.has(path)) judged.set(path, reading(path, place) === "allow")
		return judged.get(path)!
	}
	const found = matches.filter(({ entry }) => free(entry.path))
	const most = limit ?? USUAL
	const given = found.slice(0, most)
	const note = `(Not searched: files named ${kept(place.rules).join(", ")}. They can't be read without a question: use \`read\`, or \`grep\` with the file itself as \`path\`, and the user is asked.)`
	const lines = [given.length === 0 ? "No matches found" : `Found ${given.length} matches`]
	let bytes = Buffer.byteLength(lines[0]!)
	let [file, count] = ["", 0]
	for (const { entry, line, text } of given) {
		const next = [...(entry.path === file ? [] : [...(file ? [""] : []), `${resolve(place.folder, entry.path)}:`]), `  Line ${line}: ${text}`]
		bytes += next.reduce((sum, one) => sum + Buffer.byteLength(one) + 1, 0)
		if (bytes > BYTES - 1024) break
		lines.push(...next)
		file = entry.path
		count++
	}
	const truncated = cut || count < found.length
	if (truncated) lines.push("", `(Results are truncated: showing first ${count} results. Consider using a more specific path or pattern.)`)
	return { output: given, content: [...lines, "", note].join("\n"), metadata: { matches: given.length, truncated } }
}
