// Keeps the team's OpenCode apart from another one on this computer. Whatever the user set for that one in variables, such as
// a file with rules, plugins or a server's password, would count for the team's agents too, after its own rules.

import type { Env } from "./config/setups/run.ts"

const OPENCODES = /^OPENCODE_/i

/** Where the tests put variables for the server. Only code that Bun loads before the start can fill it (`dev/for-tests.ts`),
 * so no variable of the user does. */
export const FOR_TESTS = Symbol.for("projectile-committing.for-tests")

/** Takes all variables of OpenCode out of `env`, those that a later version may read too. Returns their names. */
export function setApart(env: Env = process.env): string[] {
	const names = Object.keys(env).filter((name) => OPENCODES.test(name))
	for (const name of names) delete env[name]
	return names.sort()
}

/** What a test gives the server besides. */
export const given = (): Env => (globalThis as { [FOR_TESTS]?: Env })[FOR_TESTS] ?? {}
