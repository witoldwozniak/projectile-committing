// Takes back the commits of a task in a worktree of its own: exactly those, as one commit that names them. What doesn't go
// by itself is left to the Worker.

import { forCommands } from "../setups/ours.ts"
import { PLENTY } from "../setups/run.ts"
import { alone, patient } from "../setups/turns.ts"
import { Refused } from "./tracker.ts"

const LIMIT = 120_000

export async function git(cwd: string, ...words: string[]) {
	const options = { cwd, env: { ...process.env, ...forCommands(), GIT_TERMINAL_PROMPT: "0" }, limit: LIMIT, most: PLENTY }
	const ran = await (words[0] === "switch" ? alone(words, options) : patient(["git", ...words], options))
	// A list without its beginning would give the wrong order.
	if (ran.cut) throw new Refused(`\`git ${words.slice(0, 2).join(" ")}\` says more than can be read here, because the history is too long. It has to be done by hand.`)
	return { ok: ran.exit === 0, out: ran.out.trim(), errors: ran.errors.trim().slice(-1000) }
}

async function must(cwd: string, ...words: string[]) {
	const { ok, out, errors } = await git(cwd, ...words)
	if (!ok) throw new Error(`\`git ${words.slice(0, 2).join(" ")}\` failed: ${errors}`)
	return out
}

/** Every commit that was made or checked out in the folder. Each worktree has a log of its own, so it says who made what. */
export async function madeIn(folder: string): Promise<Set<string>> {
	const { ok, out } = await git(folder, "log", "--walk-reflogs", "--format=%H", "HEAD")
	return new Set(ok ? out.split("\n") : [])
}

/** The branch that everything is merged into, as it is on the server. In a repository without one it is the local one. */
async function main(home: string, base: string) {
	if (!(await git(home, "remote", "get-url", "origin")).ok) return "HEAD"
	await must(home, "fetch", "--quiet", "origin")
	const named = await git(home, "symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD")
	return named.ok ? named.out : `origin/${base}`
}

export interface Look {
	/** Where the change starts: a commit, so that it is the same when it is made again. */
	base: string
	/** Those to take back, the newest first. */
	commits: string[]
	/** Later commits that touch the same files, each in a line. */
	later: string[]
}

/** What has to be known before anything is made. */
export async function look(home: string, base: string, commits: string[]): Promise<Look> {
	const tip = await main(home, base)
	for (const commit of commits) {
		if (!/^[0-9a-f]{40,64}$/.test(commit)) throw new Refused(`The tracker names "${commit}", which is no full hash of a commit.`)
		if (!(await git(home, "merge-base", "--is-ancestor", commit, tip)).ok) throw new Refused(`The commit ${commit} isn't on ${tip}, so it can't be taken back there.`)
	}
	const at = await must(home, "rev-parse", tip)
	const order = (await must(home, "rev-list", "--topo-order", at)).split("\n")
	const sorted = [...new Set(commits)].sort((a, b) => order.indexOf(a) - order.indexOf(b))
	const files = (await Promise.all(sorted.map((commit) => must(home, "show", "--first-parent", "--format=", "--name-only", "-z", commit)))).flatMap((names) => names.split("\0")).filter(Boolean)
	const later = files.length === 0 ? "" : await must(home, "log", "--oneline", "--no-decorate", `${sorted.at(-1)}..${at}`, "--", ...new Set(files))
	const own = new Set(await Promise.all(sorted.map((commit) => must(home, "rev-parse", "--short", commit))))
	return { base: at, commits: sorted, later: later.split("\n").filter((one) => one && !own.has(one.split(" ")[0]!)) }
}

export interface Made {
	branch: string
	done: string[]
	left: string[]
}

/** Makes the change in the new worktree `tree`. `signature` are the lines that say whose commit it is. */
export async function undo(tree: string, { base, commits }: Look, branch: string, title: string, signature: string): Promise<Made> {
	await must(tree, "switch", "--quiet", "-C", branch, base)
	const done: string[] = []
	for (const commit of commits) {
		const parents = (await must(tree, "rev-list", "--parents", "-n", "1", commit)).split(" ").length - 1
		const tried = await git(tree, "revert", "--no-commit", ...(parents > 1 ? ["-m", "1"] : []), commit)
		if (!tried.ok) {
			// An older one may build on what is left of this one, so it stops here.
			await must(tree, "reset", "--quiet", "--hard")
			await git(tree, "revert", "--quit")
			break
		}
		done.push(commit)
		const text = `${title}\n\nTakes back ${commit}.\n\n${signature}`
		// One that a later commit took back already leaves nothing to do.
		await must(tree, "commit", "--quiet", "--allow-empty", "-m", text)
	}
	return { branch, done, left: commits.slice(done.length) }
}
