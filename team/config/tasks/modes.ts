// The four permission modes as OpenCode's rules, for the sessions of tasks. The window has the same in
// crates/opencode/src/permissions.rs, which explains them, and modes.test.ts compares both. A task never gets more than who
// started it: see `granted`.

import { allowsMore } from "../setups/compare.ts"
import { last, type Rule } from "../setups/denied.ts"

/** The one that allows the least first. */
export const MODES = ["ask_first", "accept_edits", "auto", "full_access"] as const
export type Mode = (typeof MODES)[number]

/** Those that somebody can pick. "Auto" isn't among them until it is complete: the window doesn't offer it either
 * (`PermissionMode::is_offered` in crates/types/src/agents.rs), and the tracker takes no task with it. */
export const OFFERED: readonly Mode[] = MODES.filter((mode) => mode !== "auto")

/** Where the mode stands in a session's metadata. The window reads and writes it there. */
export const MODE = "projectile-committing-mode"

const rule = (action: string, resource: string, effect: Rule["effect"]): Rule => ({ action, resource, effect })

/** Ends what our programs wrote. The window takes everything without it for somebody else's, and puts its own denials behind it
 * once more, also "nothing at all" for a role that then allows some things. */
export const END: Rule = rule("projectile-committing", "what comes after this is somebody else's", "deny")

export const OWN: Record<Mode, Rule[]> = {
	ask_first: [
		rule("*", "*", "ask"),
		rule("question", "*", "allow"),
		rule("read", "*", "allow"),
		rule("read", "*.env", "ask"),
		rule("read", "*.env.*", "ask"),
		rule("read", "*.env.example", "allow"),
		rule("read", "*.envrc", "ask"),
		rule("read", "*.git/*config", "ask"),
		rule("read", "*.git/*config.worktree", "ask"),
		rule("glob", "*", "allow"),
		rule("grep", "*", "allow"),
		rule("edit", "*", "ask"),
		rule("edit", "*.git", "ask"),
		rule("edit", "*.git/*", "ask"),
		rule("edit", "*.opencode/*", "ask"),
		rule("edit", "*.claude/*", "ask"),
		rule("edit", "*.agents/*", "ask"),
		rule("edit", "*opencode.json", "ask"),
		rule("edit", "*opencode.jsonc", "ask"),
	],
	accept_edits: [
		rule("*", "*", "ask"),
		rule("question", "*", "allow"),
		rule("read", "*", "allow"),
		rule("read", "*.env", "ask"),
		rule("read", "*.env.*", "ask"),
		rule("read", "*.env.example", "allow"),
		rule("read", "*.envrc", "ask"),
		rule("read", "*.git/*config", "ask"),
		rule("read", "*.git/*config.worktree", "ask"),
		rule("glob", "*", "allow"),
		rule("grep", "*", "allow"),
		rule("edit", "*", "allow"),
		rule("edit", "*.env", "ask"),
		rule("edit", "*.env.*", "ask"),
		rule("edit", "*.env.example", "allow"),
		rule("edit", "*.envrc", "ask"),
		rule("edit", "*.git", "ask"),
		rule("edit", "*.git/*", "ask"),
		rule("edit", "*.opencode/*", "ask"),
		rule("edit", "*.claude/*", "ask"),
		rule("edit", "*.agents/*", "ask"),
		rule("edit", "*opencode.json", "ask"),
		rule("edit", "*opencode.jsonc", "ask"),
	],
	// The same: what is asked about here, the plugin in ../setups looks at first. Without it the user is asked.
	auto: [
		rule("*", "*", "ask"),
		rule("question", "*", "allow"),
		rule("read", "*", "allow"),
		rule("read", "*.env", "ask"),
		rule("read", "*.env.*", "ask"),
		rule("read", "*.env.example", "allow"),
		rule("read", "*.envrc", "ask"),
		rule("read", "*.git/*config", "ask"),
		rule("read", "*.git/*config.worktree", "ask"),
		rule("glob", "*", "allow"),
		rule("grep", "*", "allow"),
		rule("edit", "*", "allow"),
		rule("edit", "*.env", "ask"),
		rule("edit", "*.env.*", "ask"),
		rule("edit", "*.env.example", "allow"),
		rule("edit", "*.envrc", "ask"),
		rule("edit", "*.git", "ask"),
		rule("edit", "*.git/*", "ask"),
		rule("edit", "*.opencode/*", "ask"),
		rule("edit", "*.claude/*", "ask"),
		rule("edit", "*.agents/*", "ask"),
		rule("edit", "*opencode.json", "ask"),
		rule("edit", "*opencode.jsonc", "ask"),
	],
	full_access: [rule("*", "*", "allow")],
}

/** As many patterns are written down for an overlap. */
const MOST = 32

/** Patterns that together fit exactly what both `one` and `other` fit. Nothing when it takes too many. */
export function overlap(one: string, other: string): string[] | undefined {
	const known = new Map<string, Set<string>>()
	let steps = 0
	const head = (text: string) => String.fromCodePoint(text.codePointAt(0)!)
	const meet = (a: string, b: string): Set<string> => {
		const key = `${a}\0${b}`
		let found = known.get(key)
		if (found) return found
		found = new Set()
		if (++steps > MOST * MOST) return found
		const add = (start: string, rest: Set<string>) => {
			for (const pattern of rest) found.add(start + pattern)
		}
		if (a === "" || b === "") {
			if (/^\**$/.test(a + b)) found.add("")
		} else {
			const [x, y] = [head(a), head(b)]
			const [after_x, after_y] = [a.slice(x.length), b.slice(y.length)]
			if (x === "*" && y === "*") {
				add("*", meet(after_x, b))
				add("*", meet(a, after_y))
			} else if (x === "*") {
				add("", meet(after_x, b))
				add(y, meet(a, after_y))
			} else if (y === "*") {
				add("", meet(a, after_y))
				add(x, meet(after_x, b))
			} else if (x === y || x === "?" || y === "?") add(x === "?" ? y : x, meet(after_x, after_y))
		}
		known.set(key, found)
		if (found.size > MOST) steps = Number.POSITIVE_INFINITY
		return found
	}
	// A pattern that ends with " *" fits what is before that alone, too.
	const forms = (pattern: string) => (pattern.endsWith(" *") ? [pattern, pattern.slice(0, -2)] : [pattern])
	const all = new Set(forms(one).flatMap((a) => forms(other).flatMap((b) => [...meet(a, b)])))
	return steps > MOST * MOST || all.size > MOST ? undefined : [...all]
}

/** The rules of a session with `mode`, whose agent has the rules `agents`. OpenCode puts them behind the agent's and lets the
 * last one that fits decide, so what the agent may not do is repeated at the end. */
export function rules(mode: Mode, agents: readonly Rule[]): Rule[] {
	const own = OWN[mode]
	const pattern = (text: string) => /[*?]/.test(text)
	let denied: Rule[] = []
	for (const { action, resource, effect } of agents) {
		if (effect === "deny") {
			denied.push(rule(action, resource, "deny"))
			continue
		}
		// Nothing that was denied for this before counts any more.
		if (resource === "*") denied = denied.filter((before) => action !== "*" && before.action !== action)
		// Whether something may be denied that this is an exception to.
		if (!denied.some((before) => before.action === action || pattern(before.action) || pattern(action))) continue
		const ofAction = own.filter((one) => one.action === action)
		if (resource === "*" && ofAction.length > 0) denied.push(...ofAction)
		else {
			// The mode's narrower rules, such as the one for `*.env`, count there too, and only there: elsewhere it stays denied.
			const [all, ...narrower] = ofAction
			const there = narrower.flatMap((one) => overlap(resource, one.resource)?.map((both) => rule(action, both, one.effect)) ?? [undefined])
			const free = mode === "full_access" || (all?.effect === "allow" && there.every((one) => one !== undefined))
			denied.push(rule(action, resource, free ? "allow" : "ask"), ...(free ? there.map((one) => one!) : []))
		}
	}
	return [...own, ...denied, END]
}

/** Whether an agent with the rules `agents` may do this without a question in `mode`. */
export function allows(mode: Mode, agents: readonly Rule[], action: string, resources: readonly string[]): boolean {
	const all = [...agents, ...rules(mode, agents)]
	return resources.length > 0 && resources.every((resource) => last(all, action, resource)?.effect === "allow")
}

/** The mode of a session, as its metadata has it. `undefined`: none, so what the settings say about its agent holds. One that
 * can't be read is the one that allows the least. */
export function modeOf(metadata: Record<string, unknown> | undefined): Mode | undefined {
	const kept = metadata?.[MODE]
	if (kept === undefined || kept === null) return undefined
	return MODES.includes(kept as Mode) ? (kept as Mode) : "ask_first"
}

/** Whether an agent with the rules `agents` may do more in "ask first" than its rules alone let it: they can ask about reading too,
 * which that mode doesn't. Where the patterns can't tell, the answer is yes. */
export const loosens = (agents: readonly Rule[]) => allowsMore([...agents, ...rules("ask_first", agents)], agents, "ask")

/** The mode for a task that an agent starts, or why it can't have the one that was asked for. `own` is the mode of that
 * agent's session, which the user chose. Without one, the first mode still needs a look at the rules: `loosens`. */
export function granted(asked: Mode | undefined, own: Mode | undefined): { mode?: Mode } | { refused: string } {
	if (asked !== undefined && !OFFERED.includes(asked)) return { refused: `A task can't get the permission mode "${asked}" yet: nobody can pick it so far. Take one of ${OFFERED.join(", ")}, or leave \`permissions\` out for the same mode as here.` }
	if (own === undefined) {
		// What the settings allow holds for both, and only the mode that allows the least can keep to that.
		if (asked === undefined || asked === "ask_first") return asked ? { mode: asked } : {}
		return { refused: `The user gave this conversation no permission mode, so a task can't get "${asked}": it may allow more than the user's settings do. Leave \`permissions\` out, and the settings hold for the Worker too. Only the user can pick a mode for this conversation, or make a task that has one.` }
	}
	const mode = asked ?? own
	if (MODES.indexOf(mode) <= MODES.indexOf(own)) return { mode }
	return { refused: `This conversation has the permission mode "${own}", and a task can't get more: "${mode}" allows more than the user gave you. Leave \`permissions\` out for the same mode. Only the user can make a task with "${mode}".` }
}
