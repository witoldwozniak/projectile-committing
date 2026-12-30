// Why Git can't look at a folder, for the window: OpenCode only gives it an empty list of changes.

import { existsSync } from "node:fs"
import { dirname, join } from "node:path"
import { type Env, run } from "./run.ts"

export interface Repository {
	state: "works" | "no_folder" | "no_git" | "none" | "bare" | "not_yours" | "broken"
	/** Git's own words. */
	says: string | null
}

/** Git says it in a moment. On a network drive that hangs, nobody waits for ever. */
const LIMIT_MS = 10_000
/** Only the beginning helps. */
const SAYS = 500

export async function repository(directory: string, env: Env): Promise<Repository> {
	if (!existsSync(directory)) return { state: "no_folder", says: null }
	if (!Bun.which("git", { PATH: env.PATH ?? "" })) return { state: "no_git", says: null }
	// In the user's language, nobody could tell what it is about.
	const ran = await run(["git", "rev-parse", "--is-bare-repository", "--is-inside-work-tree"], { cwd: directory, env: { ...env, LC_ALL: "C" }, limit: LIMIT_MS })
	const [bare, inside] = ran.out.trim().split("\n")
	if (ran.exit === 0) return { state: inside === "true" ? "works" : bare === "true" ? "bare" : "none", says: null }
	const says = ran.late ? "Git didn't answer." : ran.errors.trim().slice(0, SAYS)
	if (says.includes("dubious ownership")) return { state: "not_yours", says }
	// Git says of a damaged one too that it is none.
	if (says.includes("not a git repository") && !above(directory)) return { state: "none", says: null }
	return { state: "broken", says }
}

/** Whether `.git` stands in the folder or in one above it. */
function above(directory: string): boolean {
	return existsSync(join(directory, ".git")) || (dirname(directory) !== directory && above(dirname(directory)))
}
