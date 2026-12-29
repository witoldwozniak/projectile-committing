// `opencode` itself. Its command line finds the running server and signs in on its own. So with `opencode api`, an agent could
// write as the user, answer its own approvals, give itself full access, or start a command as if the user had typed it. The
// program for the user's phone (`crates/phone-server`) is the same: a phone that an agent pairs can do all of that.
// No agent may use it, whatever the setup says. What only tells its version or its options may pass.

import { basename } from "node:path"
import type { Word } from "./read.ts"
import { LAUNCH, programOf, type Step } from "./walk.ts"

export const WHY = "Agents may not use the program `opencode`, which signs in to the running server as the user, nor `projectile-committing-phone`, which pairs a phone that can do the same. Only their `--help` and `opencode --version` may run. If something has to be done with it, ask the user to do it in a terminal."

/** What stands in its place on the `PATH` says. The user reads it too, after a command that they ran with `!`. */
export const INSTEAD = "opencode: this doesn't run in commands of the app, because it signs in to the running server as the user. Use a terminal for this. (Agents: ask the user to do it.)"

export const PHONE = "projectile-committing-phone"
export const INSTEAD_PHONE = `${PHONE}: this doesn't run in commands of the app, because whoever pairs a phone can act as the user. Use a terminal for this. (Agents: ask the user to do it.)`

const NAME = /^(opencode(-ai)?|projectile-committing-phone)$/
/** As `npx` and its like get it. */
const PACKAGE = /^(npm:)?(opencode(-ai)?|projectile-committing-phone|@opencode(-ai)?\/cli[\w-]*)(@[^/]*)?$/
/** These start a program behind words such as `run` or `x`, and most of them also without one. */
const MANAGERS = /^(bun|npm|pnpm|yarn|deno)(@.*)?$/
/** These start nothing else than a program. */
const RUNNERS = /^(npx|bunx|pnpx)$/
/** What runs the command behind such an option. */
const FINDS: Record<string, RegExp> = { find: /^-(exec|execdir|ok|okdir)$/, fd: /^(-x|-X|--exec|--exec-batch)$/ }
/** Their words that start nothing named behind them. */
const STARTS_NOTHING = /^(a|add|i|in|install|ci|isntall|rm|remove|un|uninstall|unlink|up|update|upgrade|outdated|link|ln|ls|list|ll|la|why|explain|info|view|show|v|search|audit|publish|pack|patch|patch-commit|pm|init|create|test|t|build|version|config|c|cache|store|dedupe|prune|rebuild|rb|import|fetch|licenses|help|bin|root|docs|repo|bugs|owner|access|team|token|login|logout|whoami|ping|star|dist-tag|deprecate|set|plugin|constraints|fund|doctor|check|fmt|lint|types|doc|compile|bundle|completions)$/
/** Their options that take the next word. */
const TAKES = /^(-F|-C|-w|--filter|--workspace|--cwd|--dir|--prefix|--config|--env-file|--registry|--cache|--userconfig)$/

/** Options of `npx` and its like that take the next word, and may name what is started. */
const PACKAGES = /^(-p|--package|-c|--call)$/
/** It in the text of a command. */
const INSIDE = /(^|[\s;&|(/])(opencode(-ai)?|projectile-committing-phone)(\s|$)/

/** What only tells something about the program. `team/config/setups/shims.ts` lets the same through. */
export const HARMLESS = ["--version", "-v", "--help", "-h", "debug paths"]
const harmless = (words: Word[]) => words.every(({ fixed }) => fixed) && (HARMLESS.includes(words.map(({ text }) => text).join(" ")) || (words.length > 1 && words.at(-1)!.text === "--help" && words.slice(0, -1).every(({ text }) => /^[a-z]+$/.test(text))))

/** Whether a step starts it to do more than that. `real` finds a program, also behind a link with another name. Where the
 * word can't be the program that is started, it is only a name, such as in `cargo test -p opencode`. */
export function startsItself(step: Step, real: (program: string) => string | undefined): boolean {
	return step.kind === "command" && starts(step.words, step.more, real)
}

/** The program that pairs phones and its package, also as a part of a path. */
const PHONES = /(^|[\s/#=]|^-p)(phone-server|projectile-committing-phone)([@/#\s]|$)/

/** Whether `cargo` builds and starts the program that pairs phones. Building or testing it is fine. */
function runsPhone(words: string[]): boolean {
	const own = words.includes("--") ? words.slice(0, words.indexOf("--")) : words
	// Each word, because one before the command can be the value of an option, and `cargo watch -x` has it in one word.
	return own.some((word) => /^(run|r)(\s|$)/.test(word)) && own.some((word) => PHONES.test(word))
}

/** Whether these words start it. They begin with a program. */
function starts(words: Word[], more: boolean, real: (program: string) => string | undefined): boolean {
	const head = words[0] && programOf(words[0])
	if (head === undefined) return false
	const is = ({ text, sure }: Word, name: RegExp) => sure && (name.test(text) || NAME.test(basename(text)))
	const hit = (at: number, name: RegExp) => is(words[at]!, name) && (more || !harmless(words.slice(at + 1)))
	if (is(words[0]!, NAME)) return hit(0, NAME)
	const link = words[0]!.fixed ? real(words[0]!.text) : undefined
	if (link !== undefined && NAME.test(basename(link))) return more || !harmless(words.slice(1))
	const from = (at: number) => starts(words.slice(at), more, real)
	/** The next word that is no option and no value of one. */
	const plain = (at: number) => {
		while (at < words.length && (words[at]!.text.startsWith("-") || TAKES.test(words[at - 1]!.text) || PACKAGES.test(words[at - 1]!.text))) at++
		return at
	}
	const program = (at: number) => at < words.length && (hit(at, PACKAGE) || from(at))
	/** `npx` and its like, whose options can name it too. */
	const runs = (at: number) => {
		const next = plain(at)
		const options = words.slice(at, next).map(({ text }) => text)
		return options.some((text, index) => PACKAGE.test(text.replace(/^--package=/, "")) || (/^(-c|--call)$/.test(options[index - 1] ?? "") && INSIDE.test(text)) || INSIDE.test(/^--call=(.*)$/s.exec(text)?.[1] ?? "")) || program(next)
	}
	if (RUNNERS.test(head)) return runs(1)
	if (head === "cargo") return runsPhone(words.map(({ text }) => text))
	if (MANAGERS.test(head)) {
		let at = plain(1)
		while (/^(workspaces?|foreach)$/.test(words[at]?.text ?? "")) at = plain(words[at]!.text === "workspace" ? at + 2 : at + 1)
		const word = words[at]?.text ?? ""
		if (/^(x|exec|dlx)$/.test(word)) return runs(at + 1)
		if (/^run(-script)?$/.test(word)) return program(plain(at + 1))
		return !STARTS_NOTHING.test(word) && program(at)
	}
	if (Object.hasOwn(FINDS, head)) return words.some(({ text }, at) => FINDS[head]!.test(text) && program(at + 1))
	if (!LAUNCH.has(head)) return false
	// `mise exec node -- …` names tools first, and they can be programs too.
	const end = /^(mise|rtx)$/.test(head) ? words.findIndex(({ text }) => text === "--") : -1
	if (end > 0) return program(end + 1)
	for (let at = 1; at < words.length; at++) {
		if (hit(at, PACKAGE)) return true
		const { text, fixed } = words[at]!
		// The first word that is a program is the one that is started. Behind an option it can be a value of that.
		if (fixed && !text.startsWith("-") && !words[at - 1]!.text.startsWith("-") && real(text) !== undefined) return from(at)
	}
	return false
}
