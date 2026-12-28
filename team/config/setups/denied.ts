// What the server's settings and an agent's own rules deny stays denied. OpenCode puts the rules of a session behind
// them and lets the last one win, so a session that allows everything would undo them. This looks at the agent's rules
// alone, which hold those of the settings too, and says no where they do.
//
// How rules match is copied from OpenCode (packages/core/src/util/wildcard.ts and packages/core/src/permission/policy.ts at
// e78283a2, MIT, see THIRD_PARTY_NOTICES.md). A test compares it with the server itself.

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

const last = (rules: readonly Rule[], action: string, resource: string) => {
	const ignoreCase = ignoresCase(action, resource)
	return rules.findLast((rule) => match(action, rule.action) && match(resource, rule.resource, ignoreCase))
}

/** Whether a denial is left that no later rule for everything took back. */
function someDenied(rules: readonly Rule[], action: string) {
	let some = false
	for (const { resource, effect, action: about } of rules) {
		if (!match(action, about)) continue
		if (/^\*+(?: \*)?$/.test(resource)) some = effect === "deny"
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
