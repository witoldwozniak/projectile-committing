// The three permission modes as OpenCode's rules, for the sessions of tasks. The window has the same in
// crates/opencode/src/permissions.rs, which explains them, and modes.test.ts compares both. A task never gets more than who
// started it: see `granted`.

import { last, type Rule } from "../setups/denied.ts"

/** The one that allows the least first. */
export const MODES = ["ask_first", "accept_edits", "full_access"] as const
export type Mode = (typeof MODES)[number]

/** Where the mode stands in a session's metadata. The window reads and writes it there. */
export const MODE = "projectile-committing-mode"

const rule = (action: string, resource: string, effect: Rule["effect"]): Rule => ({ action, resource, effect })

/** Ends what our programs wrote. The window takes everything without it for somebody else's, and puts its own denials behind it
 * once more, also "nothing at all" for a role that then allows some things. */
export const END: Rule = rule("projectile-committing", "what comes after this is somebody else's", "deny")

export const OWN: Record<Mode, Rule[]> = {
	ask_first: [rule("*", "*", "ask"), rule("question", "*", "allow")],
	accept_edits: [
		rule("*", "*", "ask"),
		rule("question", "*", "allow"),
		rule("read", "*", "allow"),
		rule("read", "*.env", "ask"),
		rule("read", "*.env.*", "ask"),
		rule("read", "*.env.example", "allow"),
		rule("glob", "*", "allow"),
		rule("grep", "*", "allow"),
		rule("edit", "*", "allow"),
		rule("edit", "*.env", "ask"),
		rule("edit", "*.env.*", "ask"),
		rule("edit", "*.env.example", "allow"),
	],
	full_access: [rule("*", "*", "allow")],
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
			const free = mode === "full_access" || (ofAction.length > 0 && ofAction.every((one) => one.effect === "allow"))
			denied.push(rule(action, resource, free ? "allow" : "ask"))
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

/** The mode for a task that an agent starts, or why it can't have the one that was asked for. `own` is the mode of that
 * agent's session, which the user chose. */
export function granted(asked: Mode | undefined, own: Mode | undefined): { mode?: Mode } | { refused: string } {
	if (own === undefined) {
		// What the settings allow holds for both, and only a mode that asks for everything can't allow more than that.
		if (asked === undefined || asked === "ask_first") return asked ? { mode: asked } : {}
		return { refused: `The user gave this conversation no permission mode, so a task can't get "${asked}": it may allow more than the user's settings do. Leave \`permissions\` out, and the settings hold for the Worker too. Only the user can pick a mode for this conversation, or make a task that has one.` }
	}
	const mode = asked ?? own
	if (MODES.indexOf(mode) <= MODES.indexOf(own)) return { mode }
	return { refused: `This conversation has the permission mode "${own}", and a task can't get more: "${mode}" allows more than the user gave you. Leave \`permissions\` out for the same mode. Only the user can make a task with "${mode}".` }
}
