// What an agent reads when the rules of its role refuse something. OpenCode only says "Permission denied: shell" then, and asks
// no plugin before it does. Its error still holds the parts that it took the command into, and the rules that it judged them
// by. This puts both into words. It decides nothing: whatever comes here was refused already.
//
// The error is OpenCode's `Permission.BlockedError` at e78283a2 (packages/core/src/permission.ts). When it looks different one
// day, its own words stay.

import { EVERYTHING, last, type Rule } from "./denied.ts"

interface Blocked {
	permission: string
	resources: readonly string[]
	/** The rules about this action, of the agent and of its conversation, in OpenCode's order. */
	rules: readonly Rule[]
	/** Why, when a plugin or a policy said it. These words count, so there is nothing to add. */
	reason?: string
}

/** As much is told of each kind, and of each text. The rest would only fill the conversation. */
const MOST = { parts: 6, patterns: 20, letters: 200 }

/** Puts into `error` why a rule refused the call. Any other error stays as it is, also one with which the user declined it. */
export function explain(error: { message: string; error?: unknown }, tool: string, hide: (text: string) => string = (text) => text): void {
	const blocked = error.error
	if (!isBlocked(blocked) || blocked.reason !== undefined || error.message !== plain(blocked)) return
	const words = why(blocked, tool, hide)
	if (!words) return
	// The window knows a refusal by how it begins (crates/opencode/src/translate.rs), and OpenCode tells the agent what the inner one says.
	error.message = blocked.reason = `${plain(blocked)}. ${words}`
}

const plain = ({ permission }: Blocked) => `Permission denied: ${permission}`

function isBlocked(error: unknown): error is Blocked {
	const { _tag, permission, resources, rules } = (error ?? {}) as Record<string, unknown>
	return _tag === "Permission.BlockedError" && typeof permission === "string" && Array.isArray(resources) && Array.isArray(rules)
}

/** Nothing when these rules don't refuse it: then something else did, and nobody knows here what. */
function why({ permission, resources, rules }: Blocked, tool: string, hide: (text: string) => string): string | undefined {
	const judged = unique(resources).map((resource) => ({ resource, rule: last(rules, permission, resource) }))
	const refused = judged.filter(({ rule }) => rule?.effect === "deny")
	if (refused.length === 0) return undefined
	/** What the agent wrote, without a secret in it. It is hidden before it is cut, because half a secret isn't recognized. */
	const quoted = (texts: string[], most: number) => {
		const shown = texts.slice(0, most).map((text) => {
			const line = hide(text).replace(/[\p{Cc}\p{Zl}\p{Zp}]+/gu, " ")
			return `\`${line.length > MOST.letters ? `${line.slice(0, MOST.letters)}…` : line}\``
		})
		return shown.join(", ") + (texts.length > most ? ` and ${texts.length - most} more` : "")
	}
	const { listed, asked, never } = list(rules, permission)
	const said = [`The rules for you refused this, not the user${tool === "shell" ? ", and nothing of it ran" : ""}.`]

	const forbidden = Map.groupBy(refused.filter(({ rule }) => !EVERYTHING.test(rule!.resource)), ({ rule }) => rule!.resource)
	for (const [pattern, parts] of forbidden) said.push(`The rule ${quoted([pattern], 1)} forbids ${quoted(parts.map(({ resource }) => resource), MOST.parts)}.`)

	const missing = refused.filter(({ rule }) => EVERYTHING.test(rule!.resource)).map(({ resource }) => resource)
	if (missing.length > 0) {
		if (listed.length + asked.length === 0) said.push(`They allow no \`${permission}\` at all.`)
		// `*` is what OpenCode asks with when it is about no part in particular.
		else said.push(`Not on the list of what you may ${permission === "shell" ? "run" : "do"}: ${missing.includes("*") ? "this" : quoted(missing, MOST.parts)}.`)
	}

	if (listed.length > 0) said.push(`On the list: ${quoted(listed, MOST.patterns)}.`)
	if (asked.length > 0) said.push(`On the list, but the user is asked: ${quoted(asked, MOST.patterns)}.`)
	if (listed.length + asked.length > 0) {
		if (never.length > 0) said.push(`Forbidden in these too: ${quoted(never, MOST.patterns)}.`)
		said.push("`*` stands for any text.")
	}
	return said.join(" ")
}

/** What is allowed, where everything else is denied. Without such a list all three are empty. */
function list(rules: readonly Rule[], action: string) {
	const from = rules.findLastIndex(({ resource }) => EVERYTHING.test(resource))
	const behind = rules[from]?.effect === "deny" ? rules.slice(from + 1) : []
	// A later rule can take a whole pattern back.
	const still = (effect: Rule["effect"]) => unique(behind.filter((rule) => rule.effect === effect).map(({ resource }) => resource)).filter((pattern) => last(rules, action, pattern)?.effect === effect)
	return { listed: still("allow"), asked: still("ask"), never: still("deny") }
}

const unique = (texts: readonly string[]) => [...new Set(texts)]
