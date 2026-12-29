// Git while somebody makes a worktree of the same repository. Many of its commands read the entries of all worktrees, and give up
// when one is only half there: `worktree add`, `list` and `remove`, `switch -C`, `branch -D`, `fetch` and `gc`.

import { join } from "node:path"
import { type Ran, run } from "./run.ts"

type Options = Parameters<typeof run>[1]

/** The file in the repository that whoever changes its worktrees holds. */
export const LOCK = "projectile-committing-worktrees.lock"
/** What Git names then. The words around it are in the user's language. */
const HALF = /\/worktrees\/[^\n]*\/commondir/
/** So often it is tried, with a longer pause each time. That is about three seconds. */
const TRIES = 6
const PAUSE_MS = 200

/** Runs a command, and again when it met a worktree that somebody had only half made, such as an agent in its shell. Git has done
 * nothing then. */
export async function patient(command: string[], options: Options): Promise<Ran> {
	for (let tries = 1; ; tries++) {
		const ran = await run(command, options)
		if (ran.exit === 0 || !HALF.test(ran.errors)) return ran
		if (tries === TRIES) return { ...ran, errors: `${ran.errors.trim()}\n\nAnother worktree was only half made, and that stays so. \`git worktree prune\` in the project's folder takes such entries away, and those of worktrees whose folders aren't there.` }
		await Bun.sleep(PAUSE_MS * tries)
	}
}

/** `git …` for what changes worktrees or branches: one after the other for each repository, also from several programs. Git holds the
 * lock itself, so it ends with Git, also after a kill. */
export async function alone(words: string[], options: Options): Promise<Ran> {
	// Going on without the lock would only fail now and then, and nobody would know why.
	if (!Bun.which("flock", { PATH: options.env.PATH ?? "" })) return { out: "", errors: "The program `flock` isn't there. It comes with util-linux, and without it two worktrees could be made at the same moment, which Git can't do.", late: false, cut: false }
	const found = await run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], options)
	// What is wrong is said by the command itself.
	return patient(found.exit === 0 ? ["flock", join(found.out.trim(), LOCK), "git", ...words] : ["git", ...words], options)
}
