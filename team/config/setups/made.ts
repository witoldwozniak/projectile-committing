// What the user has made on the display and nobody has moved into the project yet: new files start in a folder that Git
// doesn't see (crates/editors/README.md). So Git says nothing when they go with their worktree, and it is said here.

import { readdirSync } from "node:fs"
import { join } from "node:path"

/** `FOLDER` of crates/editors/src/new.rs. */
export const FOLDER = ".projectile/new"

/** Those files in `directory`, by their names. */
export function made(directory: string): string[] {
	try {
		const all = readdirSync(join(directory, FOLDER), { recursive: true, withFileTypes: true })
		return all
			.filter((one) => !one.isDirectory() && one.name !== ".gitignore")
			.map((one) => join(one.parentPath, one.name).slice(directory.length + 1))
			.sort()
	} catch (problem) {
		if (["ENOENT", "ENOTDIR"].includes((problem as NodeJS.ErrnoException).code ?? "")) return []
		throw problem
	}
}

/** Why to ask before an agent runs `command` in `directory`: it removes a worktree, and one of them holds such files. Which
 * one it means isn't always clear from the text, so all of the repository's are looked at. */
export function loses(command: string, directory: string): string | undefined {
	if (!/\bworktree\b[\s\S]*\bremove\b/.test(command)) return
	const listed = Bun.spawnSync(["git", "worktree", "list", "--porcelain"], { cwd: directory, env: process.env, stdin: "ignore", stdout: "pipe", stderr: "ignore" })
	// It means a repository elsewhere, and nobody has looked there.
	if (listed.exitCode !== 0) return "This removes a worktree. Files in it that the user made on the display and hasn't kept yet are deleted for good."
	const lines = listed.stdout.toString().split("\n").filter((line) => line.startsWith("worktree "))
	const found = lines.map((line) => line.slice("worktree ".length)).flatMap((at) => made(at).map((file) => join(at, file)))
	return found.length === 0 ? undefined : `This removes a worktree. These files, which the user made on the display and hasn't kept, are deleted for good if they are in it: ${names(found)}`
}

/** The names for a sentence. */
export function names(files: string[]) {
	const [shown, more] = [files.slice(0, 10), files.length - 10]
	return `${shown.join(", ")}${more > 0 ? ` and ${more} more` : ""}.`
}
