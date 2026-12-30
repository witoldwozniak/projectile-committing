// Git worktrees, as OpenCode makes them, with the project's own commands: some run in a new one before its agent starts,
// and some before one is removed. It takes the place of OpenCode's `git`, under the same name, so worktrees from before
// and after are the same to it (packages/core/src/worktree/git.ts there).

import { realpath } from "node:fs/promises"
import { basename, dirname } from "node:path"
import type { Plugin } from "@opencode/plugin"
import { rescue } from "../canvas/trash.ts"
import { made, names } from "./made.ts"
import { forCommands } from "./ours.ts"
import { type Env, type Ran, run } from "./run.ts"
import { Problem } from "./setup.ts"
import { alone, patient } from "./turns.ts"

type Editor = Parameters<Parameters<Plugin.Context["worktree"]["transform"]>[0]>[0]
type Definition = Parameters<Editor["add"]>[0]

export interface Around {
	/** The commands that run then, one after the other. */
	commands(when: "made" | "removed"): string[]
	/** Runs one in `cwd` with all that the project's commands get. */
	run(command: string, cwd: string, signal: AbortSignal): Promise<Ran>
}

export function worktrees(around: Around): Definition {
	return {
		id: "git",
		async create({ sourceDirectory, directory, branch }, { signal }) {
			await git(sourceDirectory, signal, "worktree", "add", "--detach", "--", directory, branch ?? "HEAD")
			try {
				await all("made", directory, signal)
			} catch (problem) {
				// No agent starts in a worktree that isn't ready.
				await git(sourceDirectory, new AbortController().signal, "worktree", "remove", "--force", directory)
				throw problem
			}
			return { directory: await realpath(directory) }
		},
		async remove({ directory, force }, { signal }) {
			const common = await git(directory, signal, "rev-parse", "--path-format=absolute", "--git-common-dir")
			// Looked at first: the commands of one that stays would have run for nothing.
			const left = force ? [] : made(directory)
			if (left.length > 0) throw new Problem(`${directory} holds what the user made on the display and hasn't kept yet: ${names(left)}`)
			if (!force && (await git(directory, signal, "status", "--porcelain")) !== "") throw new Problem(`${directory} holds changes that aren't committed.`)
			try {
				await all("removed", directory, signal)
			} catch (problem) {
				if (!force) throw problem
			}
			// What the user made on the display outlives it all the same. A bare repository has no folder for that.
			if (force && basename(common) === ".git") await rescue(directory, dirname(common))
			await git(common, signal, "worktree", "remove", ...(force ? ["--force"] : []), directory)
		},
		async list(directory, { signal }) {
			const lines = (await git(directory, signal, "worktree", "list", "--porcelain")).split("\n").filter((line) => line.startsWith("worktree "))
			const found = lines.map(async (line, index) => {
				const at = await realpath(line.slice("worktree ".length)).catch(() => undefined)
				return at === undefined ? [] : [{ directory: at, type: index === 0 ? ("root" as const) : ("worktree" as const) }]
			})
			return (await Promise.all(found)).flat()
		},
	}

	async function all(when: "made" | "removed", directory: string, signal: AbortSignal) {
		for (const command of around.commands(when)) {
			const ran = await around.run(command, directory, signal)
			if (ran.exit === 0) continue
			const said = [ran.out, ran.errors].map((text) => text.trim()).filter(Boolean).join("\n").slice(-2000)
			const how = ran.exit === undefined ? "was stopped" : `failed with ${ran.exit}`
			throw new Problem(`${when === "made" ? "The new separate copy (Git worktree) isn't ready" : "The separate copy (Git worktree) wasn't removed"}: \`${command}\` ${how}.${said && `\n\n${said}`}`)
		}
	}
}

const environment = (): Env => ({ ...process.env, ...forCommands(), GIT_TERMINAL_PROMPT: "0" })

async function git(cwd: string, signal: AbortSignal, ...words: string[]) {
	const options = { cwd, env: environment(), signal }
	// Nobody waits for a long checkout just to see a list.
	const changes = words[0] === "worktree" && words[1] !== "list"
	const ran = await (changes ? alone(words, options) : patient(["git", ...words], options))
	if (ran.exit !== 0) throw new Problem(`\`git ${words.slice(0, 2).join(" ")}\` failed: ${ran.errors.trim().slice(-1000)}`)
	return ran.out.trim()
}
