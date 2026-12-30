// What holds when the rules in this folder don't: nothing is allowed. OpenCode's own agents, such as "build", are there without any
// file of ours, and may do almost everything. So the start (../../start.ts) gives the server one more rule from outside this
// folder, which denies everything. As long as the plugin runs that judges what agents do, it takes that rule away again. When
// the folder goes away or the plugin doesn't load, the rule stays, also in a project that is opened only then.

import type { Plugin } from "@opencode/plugin"
import type { Rule } from "./denied.ts"

/** Nobody else writes it so: `**` fits the same as `*`. */
const FLOOR: Rule = { action: "*", resource: "**", effect: "deny" }
/** OpenCode adds its settings to the agents after all plugins have begun, so the rule isn't there before. As long as that usually
 * takes, it is looked at without a pause. */
const SOON_MS = 1000
const PAUSE_MS = 5
/** After that, something is wrong. */
const LATE_MS = 60_000

export const isFloor = ({ action, resource, effect }: Rule) => action === FLOOR.action && resource === FLOOR.resource && effect === FLOOR.effect

/** The settings that OpenCode gets by its variable OPENCODE_CONFIG_CONTENT, with the rule behind all others. */
export function withFloor(content = "{}"): string {
	const settings = JSON.parse(content) as { permissions?: Rule[] }
	return JSON.stringify({ ...settings, permissions: [...(settings.permissions ?? []), FLOOR] })
}

const hasFloor = (content = "{}") => ((JSON.parse(content) as { permissions?: Rule[] }).permissions ?? []).some(isFloor)

/** Takes the rule away from all agents in this folder. OpenCode applies such changes in the order in which they were registered, so
 * this one has to come after OpenCode's own. That works while OpenCode is still loading the last of its plugins, and whoever asks
 * for an agent waits until all are loaded. So nobody sees the rule in between. */
export async function lift(ctx: Plugin.Context, content = process.env.OPENCODE_CONFIG_CONTENT) {
	if (!hasFloor(content)) return
	const began = Date.now()
	while (!(await agents(ctx)).some(({ permissions }) => permissions.some(isFloor))) {
		if (Date.now() - began > LATE_MS) throw new Error("the rule that denies everything didn't come within a minute")
		await (Date.now() - began < SOON_MS ? new Promise((done) => setImmediate(done)) : Bun.sleep(PAUSE_MS))
	}
	await ctx.agent.transform((editor) => {
		for (const { id } of editor.list()) {
			editor.update(id, ({ permissions }) => {
				for (let at = permissions.length - 1; at >= 0; at--) if (isFloor(permissions[at]!)) permissions.splice(at, 1)
			})
		}
	})
}

const agents = async (ctx: Plugin.Context) => ((await ctx.agent.list()) as unknown as { data: { permissions: Rule[] }[] }).data
