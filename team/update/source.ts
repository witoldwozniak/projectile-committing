// The app's own clone of its repository, from which an update is built. It is neither the user's clone nor the folder that
// agents work in, because neither may decide what gets installed.

import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { Problem } from "../problem.ts"
import { REPOSITORY } from "../repository.ts"
import { isCommit, short } from "./github.ts"

const ADDRESS = `https://github.com/${REPOSITORY}.git`

/** Runs a program and returns how it ended. */
export type Run = (command: string[], cwd: string) => Promise<{ code: number; out: string; errors: string }>

/** Everything that Git reads besides the repository, off: a setting or a hook could put other code there. */
const ONLY = ["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "core.attributesFile=/dev/null", "-c", "protocol.allow=never", "-c", "submodule.recurse=false"]
export const GIT = { GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_NOSYSTEM: "1", GIT_TERMINAL_PROMPT: "0", GIT_ATTR_NOSYSTEM: "1" }

/** Puts exactly `commit` into `folder`, and nothing else beside what was built before. It has to be on main's own line, and
 * after the version in use. */
export async function fetchSource(folder: string, commit: string, installed: string | undefined, run: Run, address = ADDRESS) {
	if (!isCommit(commit)) throw new Error("That is no commit.")
	mkdirSync(folder, { recursive: true, mode: 0o700 })
	const kind = address.split(":")[0]!.replace(/^\/.*/, "file")
	const git = async (...args: string[]) => {
		const { code, out, errors } = await run(["git", ...ONLY, "-c", `protocol.${kind}.allow=always`, ...args], folder)
		if (code !== 0) throw new Error(errors.trim() || `\`git ${args[0]}\` ended with ${code}.`)
		return out.trim()
	}
	if (!existsSync(join(folder, ".git"))) await git("init", "--quiet", "--template=")
	// Only this program writes there. Whatever else came in is gone, and so is what a stop left behind.
	writeFileSync(join(folder, ".git/config"), "[core]\n\trepositoryformatversion = 0\n\tbare = false\n")
	for (const file of ["index.lock", "HEAD.lock", "shallow.lock", "info/attributes", "info/exclude", "info/grafts", "objects/info/alternates"]) rmSync(join(folder, ".git", file), { force: true })
	try {
		await git("fetch", "--quiet", "--force", "--no-tags", "--no-recurse-submodules", address, "+refs/heads/main:refs/update/main")
	} catch (problem) {
		throw new Problem(`The new version can't be fetched from GitHub: ${(problem as Error).message}`)
	}
	try {
		// What was merged is on main's own line. What a branch had before that isn't, and nobody checked it as main.
		const line = (await git("rev-list", "--first-parent", "refs/update/main")).split("\n")
		const at = line.indexOf(commit)
		if (at < 0) throw new Problem(`${short(commit)} isn't on main, so it isn't built.`)
		const before = installed === undefined ? -1 : line.indexOf(installed)
		if (before >= 0 && before <= at) throw new Problem(`${short(commit)} isn't newer than the version in use, so it isn't built.`)
		await git("checkout", "--quiet", "--force", "--detach", commit)
		// Twice with force: a folder with a repository of its own would stay otherwise. What Cargo built saves most of the time.
		await git("clean", "--quiet", "-ffdx", "--exclude=/target")
		const [head, differs] = [await git("rev-parse", "HEAD"), await git("status", "--porcelain")]
		if (head !== commit || differs !== "") throw new Error(`the folder isn't what ${short(commit)} is. ${differs}`)
	} catch (problem) {
		if (problem instanceof Problem) throw problem
		// The next try begins with a new clone.
		rmSync(join(folder, ".git"), { recursive: true, force: true })
		throw new Problem(`The new version can't be put into ${folder}: ${(problem as Error).message}`)
	}
}
