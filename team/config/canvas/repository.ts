// Takes a file back to its last committed version, and undoes that. This Git starts no program that the repository names
// (../../front/README.md), also in a server of the user's own, which has another one.

import { createHash } from "node:crypto"
import { lstat, readFile, readlink } from "node:fs/promises"
import { join } from "node:path"
import { inFront, OURS } from "../../front/front.ts"
import { run } from "../setups/run.ts"
import { Refusal } from "./layout.ts"

const LIMIT_MS = 10_000
/** How many letters of names are read at most. */
const MOST_NAMES = 4 * 1024 * 1024
const env = () => ({ ...inFront(process.env), ...OURS, LC_ALL: "C" })

export class Repository {
	constructor(readonly directory: string) {}

	async #git(words: string[], cwd = this.directory) {
		// No path is a pattern here.
		const ran = await run(["git", "--literal-pathspecs", ...words], { cwd, env: env(), limit: LIMIT_MS })
		if (ran.exit !== 0) throw new Refusal(ran.late ? "Git didn't answer." : `Git couldn't do it. It says: ${ran.errors.trim().slice(0, 500)}`)
		return ran.out
	}

	async root(): Promise<string> {
		return (await this.#git(["rev-parse", "--show-toplevel"])).replace(/\n$/, "")
	}

	/** The files in this folder whose names end like that, in any case of their letters, and that Git knows or would take. `all`: none
	 * is missing. `undefined`: there is no Git here. */
	async ending(endings: string[]): Promise<{ paths: string[]; all: boolean } | undefined> {
		const list = (...which: string[]) =>
			run(["git", "ls-files", "-z", ...which, "--", ...endings.map((ending) => `:(icase)*${ending}`)], { cwd: this.directory, env: env(), limit: LIMIT_MS, most: MOST_NAMES })
		// Those that it knows stand in one file. For the others it goes through all folders, which can take long.
		const ran = await Promise.all([list("--cached"), list("--others", "--exclude-standard")])
		if (ran.some(({ errors }) => errors.includes("not a git repository"))) return undefined
		// Where the beginning was cut off, the first name isn't whole.
		const names = ran.filter(({ exit }) => exit === 0).flatMap(({ out, cut }) => out.split("\0").slice(cut ? 1 : 0))
		return { paths: [...new Set(names.filter(Boolean))], all: ran.every(({ exit, cut }) => exit === 0 && !cut) }
	}

	/** Whether the last commit has a file there. */
	async committed(path: string): Promise<boolean> {
		const root = await this.root()
		const known = await run(["git", "rev-parse", "--verify", "--quiet", "HEAD"], { cwd: root, env: env(), limit: LIMIT_MS })
		// Before the first commit there is none.
		if (known.exit === 1) return false
		const entry = await this.#git(["ls-tree", "-z", "HEAD", "--", path], root)
		if (entry.startsWith("160000 ")) throw new Refusal(`${JSON.stringify(path)} is a repository of its own. Only what changed in a file can be discarded.`)
		return entry !== ""
	}

	/** Refuses a file whose content goes through a program on its way out of Git: without that, it would come back as something
	 * else. Git LFS is the user's own. */
	async checked(path: string) {
		const [, , filter] = (await this.#git(["check-attr", "-z", "filter", "--", path], await this.root())).split("\0")
		if (filter && !["unspecified", "unset", "lfs"].includes(filter))
			throw new Refusal(`What changed in ${JSON.stringify(path)} can't be discarded here: Git needs the program "${filter}" for this file, and the app doesn't start it. \`git restore\` in a terminal does it.`)
	}

	/** What Git has noted for the next commit. */
	async noted(path: string): Promise<string | null> {
		const entry = await this.#git(["ls-files", "--stage", "-z", "--", path], await this.root())
		const all = entry.split("\0").filter(Boolean)
		if (all.length > 1 || (all[0] && !/^\d+ [0-9a-f]+ 0\t/.test(all[0]))) throw new Refusal(`${JSON.stringify(path)} waits for a merge to be finished.`)
		return all[0]?.split("\t")[0] ?? null
	}

	/** To the last commit, in the folder and in what Git has noted. */
	async restore(path: string, committed: boolean) {
		const root = await this.root()
		await (committed ? this.#git(["checkout", "--quiet", "HEAD", "--", path], root) : this.#git(["rm", "--cached", "--quiet", "--force", "--ignore-unmatch", "--", path], root))
	}

	async note(path: string, noted: string | null) {
		const root = await this.root()
		if (noted === null) return void (await this.#git(["rm", "--cached", "--quiet", "--force", "--ignore-unmatch", "--", path], root))
		const [mode, number] = noted.split(" ")
		await this.#git(["update-index", "--add", "--cacheinfo", mode!, number!, path], root)
	}
}

/** A link is a file here, wherever it leads. */
export async function kindOf(path: string): Promise<"file" | "folder" | undefined> {
	try {
		return (await lstat(path)).isDirectory() ? "folder" : "file"
	} catch (problem) {
		if (["ENOENT", "ENOTDIR"].includes((problem as NodeJS.ErrnoException).code ?? "")) return undefined
		throw problem
	}
}

/** Two contents that differ have different ones. */
export async function print(path: string): Promise<string> {
	const is = await lstat(path)
	const content = is.isSymbolicLink() ? await readlink(path) : await readFile(join(path))
	return createHash("sha256").update(`${is.mode}\0`).update(content).digest("hex")
}
