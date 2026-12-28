// `opencode` itself. Its command line finds the running server and signs in on its own. So with `opencode api`, an agent could
// write as the user, answer its own approvals, give itself full access, or start a command as if the user had typed it.
// No agent may use it, whatever the setup says. What only tells its version or its options may pass.

import { basename } from "node:path"
import type { Word } from "./read.ts"
import { LAUNCH, programOf, type Step } from "./walk.ts"

export const WHY = "Agents may not use the program `opencode`: it signs in to the running server as the user. Only `opencode --version` and `--help` may run. If something has to be done with it, ask the user to do it in a terminal."

/** What stands in its place on the `PATH` says. The user reads it too, after a command that they ran with `!`. */
export const INSTEAD = "opencode: this doesn't run in commands of the app, because it signs in to the running server as the user. Use a terminal for this. (Agents: ask the user to do it.)"

const NAME = /^opencode(-ai)?$/
/** As `npx` and its like get it. */
const PACKAGE = /^(opencode(-ai)?|@opencode(-ai)?\/cli[\w-]*)(@[^/]*)?$/
/** These start a program only behind such a word. */
const MANAGERS = /^(bun|npm|pnpm|yarn|deno)$/
const STARTS = /^(x|exec|dlx|run)$/

/** What only tells something about the program. `team/config/setups/shims.ts` lets the same through. */
export const HARMLESS = ["--version", "-v", "--help", "-h", "debug paths"]
const harmless = (words: Word[]) => words.every(({ fixed }) => fixed) && (HARMLESS.includes(words.map(({ text }) => text).join(" ")) || (words.length > 1 && words.at(-1)!.text === "--help" && words.slice(0, -1).every(({ text }) => /^[a-z]+$/.test(text))))

/** Whether a step starts it to do more than that. `real` finds a program behind a link with another name. Elsewhere in a
 * command the word is only a name, such as in `cargo test -p opencode`. */
export function startsItself(step: Step, real: (program: string) => string | undefined): boolean {
	if (step.kind !== "command") return false
	const { words, more } = step
	const head = programOf(words[0]!)
	if (head === undefined) return false
	const hit = (at: number, name: RegExp) => {
		const { text, sure } = words[at]!
		if (!sure || !(name.test(text) || NAME.test(basename(text)))) return false
		return more || !harmless(words.slice(at + 1))
	}
	if (hit(0, NAME)) return true
	const link = words[0]!.fixed ? real(words[0]!.text) : undefined
	if (link !== undefined && NAME.test(basename(link))) return !harmless(words.slice(1))
	const from = MANAGERS.test(head) ? words.findIndex(({ text }) => STARTS.test(text)) : LAUNCH.has(head) ? 0 : -1
	return from >= 0 && words.some((_, at) => at > from && hit(at, PACKAGE))
}
