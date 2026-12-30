// What the server's settings and an agent's own rules deny stays denied. OpenCode puts the rules of a session behind
// them and lets the last one win, so a session that allows everything would undo them. This looks at the agent's rules
// alone, which hold those of the settings too, and says no where they do.
//
// How rules match is copied from OpenCode (packages/core/src/util/wildcard.ts and packages/core/src/permission/policy.ts at
// e78283a2, MIT, see THIRD_PARTY_NOTICES.md). A test compares it with the server itself.

import { replaced } from "./api.ts"
import { KNOWN, keepsToItself, withoutValues } from "./judge.ts"
import { FED, HOLE, type Word } from "./read.ts"
import { Budget, programOf, TooLong, walk } from "./walk.ts"

export interface Rule {
	readonly action: string
	readonly resource: string
	readonly effect: "allow" | "ask" | "deny"
}

export interface Asked {
	action: string
	resources: readonly string[]
	/** OpenCode couldn't take the command apart, so a rule about a part of it can't be compared. */
	opaque?: boolean
}

/** Why the rules of an agent deny it, or nothing when they don't. */
export function denied(rules: readonly Rule[], { action, resources, opaque }: Asked): string | undefined {
	const resource = resources.find((resource) => last(rules, action, resource)?.effect === "deny")
	if (resource !== undefined) return `The settings or the agent's own rules deny this (${action}: ${resource}), and nothing else can allow it.`
	// OpenCode does the same with a command that it can't take apart, but counts the session's rules.
	if (opaque && someDenied(rules, action)) return "This command can't be taken apart, so it can't be compared with what the settings or the agent's own rules deny. Write it plainly, without `eval` or other code that is made while it runs."
	return undefined
}

/** The same for the commands that a shell command runs inside: `sh -c '…'`, `env …`, `xargs …`, by a full path, or behind
 * a tool's own options. OpenCode compares only the text from its beginning. What is certain is denied, and what is only
 * possible is asked for. */
export function deniedInside(rules: readonly Rule[], command: string): { effect: "deny" | "ask"; why: string } | undefined {
	if (!someDenied(rules, "shell")) return undefined
	const budget = new Budget()
	// A rule for everything is about the outer command, which OpenCode judges itself.
	const denials = rules.filter((rule) => rule.effect === "deny" && match("shell", rule.action) && !EVERYTHING.test(rule.resource))
	const begins = denials.map(({ resource }) => resource.split(" ")[0]!)
	// `gh api` can push.
	if (begins.includes("git")) begins.push("gh")
	let possible = false
	try {
		for (const step of walk(command, { itself: keepsToItself, whole: command, budget })) {
			if (step.kind === "unclear" || step.kind === "broken") possible = true
			else if (step.kind === "code") possible ||= denials.some(({ resource }) => inCode(resource, step.text))
			else
				for (const [at, word] of step.words.entries()) {
					if (at > 0 && step.speaks) break
					const program = programOf(word)
					// A pattern that begins with anything fits here only when it fits the whole command too.
					if (!program || (at > 0 && !begins.some((begin) => !/^[*?]/.test(begin) && match(program, begin)))) continue
					budget.spend(step.words.length)
					const spoken = [program, ...bare(program, step.words.slice(at + 1))]
					const plain = (text: string) => text.replaceAll(HOLE, "$").replaceAll(FED, "$")
					// `gh api` counts like what it replaces, and that can also be a command of Git.
					const calls = program === "gh" && spoken[1] === "api" ? replaced(step.words.slice(step.words.findIndex(({ text }, index) => index > at && text === "api") + 1)) : []
					if (!calls) possible ||= denials.some(({ resource }) => /^(gh|git) /.test(resource))
					for (const text of [spoken.join(" "), ...(calls ?? [])].map(plain)) {
						const rule = last(rules, "shell", text)
						if (rule?.effect === "deny" && !EVERYTHING.test(rule.resource)) return { effect: "deny", why: `The settings or the agent's own rules deny \`${text.slice(0, 200)}\`, also inside another command or as a call of \`gh api\`, and nothing else can allow it.` }
					}
					const hole = spoken.findIndex((one) => one.startsWith(HOLE))
					const open = step.more ? `${spoken.join(" ")} ${HOLE}` : hole > 0 && hole < 3 ? spoken.join(" ") : undefined
					if (open !== undefined) possible ||= denials.some(({ resource }) => !/^[*?]/.test(resource) && couldMatch(resource, open.slice(0, 500)))
				}
		}
	} catch (problem) {
		if (!(problem instanceof TooLong)) throw problem
		return { effect: "ask", why: `${problem.message} The settings or the agent's own rules deny some commands. Split it up, and it doesn't have to be asked for.` }
	}
	if (possible)
		return { effect: "ask", why: "The settings or the agent's own rules deny some commands, and it isn't clear from the text whether this runs one of them. Write the command plainly, without `eval`, variables in its first words or a script that is piped into a shell, and it doesn't have to be asked for." }
	return undefined
}

/** The words behind a program without its own options in front of its command: `git -C . push` is `git push`. */
function bare(program: string, words: Word[]): string[] {
	const about = KNOWN.find(({ name, also }) => name === program || also?.includes(program))
	const before = about?.before ?? []
	let at = 0
	if (about?.before || about?.values) while (words[at]?.text.startsWith("-")) at += before.includes(words[at]!.text) || about.values?.includes(words[at]!.text) ? 2 : 1
	return withoutValues(at < words.length ? words.slice(at) : words, about?.values ?? []).map(({ text }) => text)
}

/** Whether code in another language names what a rule denies: its words up to the first wildcard, one behind the other. */
function inCode(resource: string, text: string) {
	const words = resource.split(/[*?]/)[0]!.split(" ").filter(Boolean)
	if (words.length === 0 || /\s-$/.test(resource.split("*")[0]!)) return false
	return new RegExp(`(^|[^\\w.-])${words.map((word) => word.replace(/[.+^${}()|[\]\\]/g, "\\$&")).join(`[\\s'",]+`)}($|[^\\w-])`).test(text)
}

/** Whether a text with holes in it, which can be anything, could fit a pattern. */
export function couldMatch(pattern: string, text: string): boolean {
	// `ends[j]`: the pattern up to here fits the first `j` characters of the text.
	let ends: boolean[] = Array.from({ length: text.length + 1 }, (_, at) => [...text.slice(0, at)].every((char) => char === HOLE))
	const optional = pattern.endsWith(" *")
	for (const [at, char] of [...pattern].entries()) {
		const next: boolean[] = []
		for (let to = 0; to <= text.length; to++) {
			const open = to > 0 && text[to - 1] === HOLE
			next[to] = char === "*" ? ends[to]! || (to > 0 && next[to - 1]!) : (to > 0 && ends[to - 1]! && (char === "?" || char === text[to - 1] || open)) || (open && (next[to - 1]! || ends[to]!))
		}
		if (optional && at === pattern.length - 3 && next[text.length]) return true
		ends = next
	}
	return ends[text.length]!
}

/** A pattern that fits everything. */
export const EVERYTHING = /^\*+(?: \*)?$/

export const last = (rules: readonly Rule[], action: string, resource: string) => {
	const ignoreCase = ignoresCase(action, resource)
	return rules.findLast((rule) => match(action, rule.action) && match(resource, rule.resource, ignoreCase))
}

/** Whether a denial is left that no later rule for everything took back. */
function someDenied(rules: readonly Rule[], action: string) {
	let some = false
	for (const { resource, effect, action: about } of rules) {
		if (!match(action, about)) continue
		if (EVERYTHING.test(resource)) some = effect === "deny"
		else some ||= effect === "deny"
	}
	return some
}

export function match(input: string, pattern: string, ignoreCase = process.platform === "win32") {
	let escaped = pattern
		.replaceAll("\\", "/")
		.replace(/[.+^${}()|[\]\\]/g, "\\$&")
		.replace(/\*/g, ".*")
		.replace(/\?/g, ".")
	if (escaped.endsWith(" .*")) escaped = `${escaped.slice(0, -3)}( .*)?`
	return new RegExp(`^${escaped}$`, ignoreCase ? "si" : "s").test(input.replaceAll("\\", "/"))
}

const PATHS = ["external_directory", "read", "edit"]
const WINDOWS = /^(?:[A-Za-z]:[\\/]|\/\/|\\\\)/

/** Files on macOS and Windows have the same name in capitals. OpenCode also asks the disk, which a plugin can't: a disk
 * that differs from its system is taken like the system. */
function ignoresCase(action: string, resource: string) {
	if (process.platform === "win32") return true
	if (!PATHS.includes(action)) return false
	const prefix = /^(local|[a-z][a-z0-9-]{1,62}|wrk_\w+):/.exec(resource)
	return WINDOWS.test(resource) || (prefix !== null && WINDOWS.test(resource.slice(prefix[0].length))) || process.platform === "darwin"
}
