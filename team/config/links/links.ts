// Where a path really leads. OpenCode's rules go by the path as it is written, so through a link inside the project that leads
// out, a file outside would count as one of the project, and an `.env` under another name as any file.

import { lstatSync, readlinkSync, statSync } from "node:fs"
import { homedir } from "node:os"
import { dirname, isAbsolute, join, parse, relative, resolve, sep } from "node:path"
import { last, type Rule } from "../setups/denied.ts"

type Effect = Rule["effect"]
const STRICT: Effect[] = ["allow", "ask", "deny"]
export const stricter = (one: Effect, other: Effect): Effect => (STRICT.indexOf(one) >= STRICT.indexOf(other) ? one : other)

/** As many links in a row as Linux follows. */
const MOST = 40

/** The real place of an absolute path, also of one that isn't there yet, such as a file that is about to be written: a link to
 * something that doesn't exist makes it there. `undefined`: it can't be known. */
export function real(path: string): string | undefined {
	const { root } = parse(path)
	const split = (text: string) => text.split(sep === "\\" ? /[\\/]/ : "/").filter((part) => part !== "" && part !== ".")
	let at = root
	let links = 0
	const left = split(path.slice(root.length))
	while (left.length > 0) {
		const part = left.shift()!
		if (part === "..") {
			at = dirname(at)
			continue
		}
		const next = join(at, part)
		let link: string | undefined
		try {
			if (lstatSync(next).isSymbolicLink()) link = readlinkSync(next)
		} catch (problem) {
			// What isn't there has no links in it either. A way through it and back out leads nowhere until somebody makes it.
			const missing = ["ENOENT", "ENOTDIR"].includes((problem as NodeJS.ErrnoException).code ?? "")
			return missing && !left.includes("..") ? join(next, ...left) : undefined
		}
		if (link === undefined) {
			at = next
			continue
		}
		if (++links > MOST) return undefined
		if (isAbsolute(link)) {
			at = parse(link).root
			link = link.slice(at.length)
		}
		left.unshift(...split(link))
	}
	return at
}

export const inside = (folder: string, path: string) => {
	const way = relative(folder, path)
	return way === "" || (way !== ".." && !way.startsWith(`..${sep}`) && !isAbsolute(way))
}

const isFolder = (path: string) => {
	try {
		return statSync(path).isDirectory()
	} catch {
		return false
	}
}

/** The absolute path of one as a request names it. */
export const written = (folder: string, path: string) => resolve(folder, path === "~" || path.startsWith("~/") ? join(homedir(), path.slice(1)) : path)

/** The folders that count as the project. One that isn't in a repository has the whole disk as its project, which says nothing. */
export const rootsOf = (folder: string, project: string) => [folder, project].filter((root) => root !== parse(root).root)

export interface Step {
	action: string
	/** As the request names them: from the folder of the conversation, or absolute. */
	paths: readonly string[]
	/** The folder of the conversation, and that of its project, such as the whole worktree. */
	folder: string
	project: string
	/** All that hold for whoever does it, in their order. */
	rules: readonly Rule[]
}

/** What the rules say about the real places of a step, and why. Nothing when no link changes where it leads. */
export function reaches({ action, paths, folder, project, rules }: Step): { effect: Effect; why: string } | undefined {
	const roots = rootsOf(folder, project)
	const real_roots = roots.map((root) => real(root))
	const effect = (of: string, resource: string): Effect => last(rules, of, resource)?.effect ?? "ask"
	let found: { effect: Effect; why: string } | undefined
	for (const path of paths) {
		const named = written(folder, path)
		const to = real(named)
		const at = roots.findIndex((root) => inside(root, named))
		// The project's own folder may be behind a link, which the user chose.
		const plain = at < 0 ? named : real_roots[at] && join(real_roots[at], relative(roots[at]!, named))
		if (to !== undefined && to === plain) continue
		const says = [
			to === undefined ? effect("external_directory", "*") : "allow",
			// A search asks for a pattern and not for a path.
			...(to === undefined || SEARCHES.includes(action) ? [] : [effect(action, real_roots.some((root) => root && inside(root, to)) ? relative(real_roots[0] ?? folder, to) || "." : to)]),
			...(to === undefined || real_roots.some((root) => root && inside(root, to)) ? [] : [effect("external_directory", join(isFolder(to) ? to : dirname(to), "*"))]),
		].reduce(stricter)
		const why = to === undefined ? `It can't be told where “${path}” really leads.` : `“${path}” leads through a link to ${to}.`
		if (!found || stricter(says, found.effect) !== found.effect) found = { effect: says, why }
	}
	return found
}

/** Tools whose requests name what is searched for, and where only beside it. */
export const SEARCHES = ["glob", "grep"]

/** The paths that a request of OpenCode's is about. Nothing for one that is about something else. */
export function pathsOf({ action, resources, metadata }: { action: string; resources: readonly string[]; metadata?: Record<string, unknown> }): readonly string[] | undefined {
	if (action === "read" || action === "edit") return resources
	if (!SEARCHES.includes(action)) return undefined
	return [typeof metadata?.path === "string" ? metadata.path : "."]
}
