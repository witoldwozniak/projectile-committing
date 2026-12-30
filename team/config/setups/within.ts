// What changed in a repository inside of the project, for the window. OpenCode isn't asked: it would load the folder, and with it
// whatever configuration and plugins lie there. This Git starts no program that the repository names (../../front/README.md),
// also in a server of the user's own, which has another one.

import { realpathSync, statSync } from "node:fs"
import { join } from "node:path"
import { isIn } from "../canvas/files.ts"
import { inFront, OURS } from "../../front/front.ts"
import { type Env, run } from "./run.ts"

/** One of its files, as OpenCode tells of those of the project. The path begins in the project. */
export interface Row {
	file: string
	status: "added" | "deleted" | "modified"
	additions: number
	deletions: number
	/** Nothing where there are no lines, or too many. */
	patch?: string
}

export interface Within {
	/** How many of its files changed since its last commit. */
	changed: number
	/** Only when they were asked for. */
	files?: Row[]
}

/** Why nobody can look. The words are for the user. */
export class NotWithin extends Error {}

const LIMIT_MS = 10_000
/** More of a list of names or of the changes isn't read. */
const MOST = 16 * 1024 * 1024
/** Of so many new files the lines are read, one after the other. The others are only named. */
const NEW = 200
/** Lines around a change, as the window asks OpenCode for them. */
const AROUND = 3
/** The Git in front sees to this too. Two locks would have to fail. */
const QUIET = ["--no-ext-diff", "--no-textconv"]

export async function within(directory: string, path: string, whole: boolean, env: Env): Promise<Within> {
	const git = async (folder: string, words: string[], most = MOST, fine = [0]) => {
		const ran = await run(["git", "--no-optional-locks", "-C", folder, "-c", "core.quotepath=false", ...words], { cwd: directory, env: { ...inFront(env), ...OURS, LC_ALL: "C" }, limit: LIMIT_MS, most })
		if (ran.late) throw new NotWithin(`Git didn't answer in ${path}.`)
		if (ran.exit === undefined || !fine.includes(ran.exit)) throw new NotWithin(`Git can't read the repository in ${path}. It says:\n${ran.errors.trim().slice(0, 500)}`)
		return ran
	}
	const top = (await git(directory, ["rev-parse", "--show-toplevel"])).out.trim()
	const inner = join(top, path)
	const missing = () => new NotWithin(`There is no repository in ${path} any more.`)
	try {
		// A link could lead out of the project.
		if (!isIn(realpathSync(top), realpathSync(inner))) throw missing()
		statSync(join(inner, ".git"))
	} catch (problem) {
		throw problem instanceof NotWithin || !["ENOENT", "ENOTDIR"].includes((problem as NodeJS.ErrnoException).code ?? "") ? problem : missing()
	}
	const names = (await git(inner, ["status", "--porcelain=v1", "-z", "--untracked-files=all", "--no-renames"])).out
	const entries = names.split("\0").filter(Boolean).map((entry) => ({ code: entry.slice(0, 2), name: entry.slice(3) }))
	if (!whole) return { changed: entries.length }

	const before = `${path.replace(/\/+$/, "")}/`
	const prefixes = [`--src-prefix=a/${before}`, `--dst-prefix=b/${before}`, "--no-renames", `--unified=${AROUND}`]
	const base = (await git(inner, ["rev-parse", "--verify", "--quiet", "HEAD"], MOST, [0, 1])).out.trim()
	// Before the first commit everything is new, also what was added already.
	const since = base || (await git(inner, ["hash-object", "-t", "tree", "/dev/null"])).out.trim()
	const [counts, kinds, text] = [
		await git(inner, ["diff", ...QUIET, "--numstat", "-z", "--no-renames", since]),
		await git(inner, ["diff", ...QUIET, "--name-status", "-z", "--no-renames", since]),
		await git(inner, ["diff", ...QUIET, ...prefixes, since]),
	]
	const letters = kinds.out.split("\0")
	// A line of a file never stands at the very beginning of a line here, so this is a heading.
	const patches = text.cut ? [] : text.out.split(/^(?=diff --git )/m).filter(Boolean)
	const rows = counts.out.split("\0").filter(Boolean).map((line, at): Row => {
		const [more, less, ...name] = line.split("\t")
		const letter = letters[at * 2]
		const patch = patches[at]
		return { file: before + name.join("\t"), status: letter === "A" ? "added" : letter === "D" ? "deleted" : "modified", additions: Number(more) || 0, deletions: Number(less) || 0, ...(patch !== undefined && { patch }) }
	})
	const fresh = entries.filter(({ code }) => code === "??")
	for (const [at, { name }] of fresh.entries()) {
		const row: Row = { file: before + name, status: "added", additions: 0, deletions: 0 }
		// One that ends like this is another repository.
		if (at < NEW && !name.endsWith("/")) {
			// It ends with 1 when they differ, which they do unless the file is empty.
			const told = await git(inner, ["diff", ...QUIET, "--no-index", ...prefixes, "--", "/dev/null", name], MOST, [0, 1])
			if (!told.cut && told.out) {
				row.patch = told.out
				const hunks = told.out.indexOf("\n@@ ")
				if (hunks !== -1) row.additions = told.out.slice(hunks + 1).split("\n").filter((line) => line.startsWith("+")).length
			}
		}
		rows.push(row)
	}
	return { changed: entries.length, files: rows.toSorted((a, b) => (a.file < b.file ? -1 : 1)) }
}
