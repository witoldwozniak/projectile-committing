// The OpenCode plugin that has a link count as what it leads to, in every conversation on the team's server (links.ts). It only ever
// makes the answer to a request stricter.

import type { Plugin } from "@opencode/plugin"
import type { Rule } from "../setups/denied.ts"
import { pathsOf, reaches, stricter } from "./links.ts"

const plugin: Plugin.Plugin = {
	id: "projectile-committing.links",
	async setup(ctx) {
		const { directory: folder, project } = ctx.location
		/** What holds for an agent in a conversation, in OpenCode's order. */
		const rulesOf = async (sessionID: string, agent: string | undefined): Promise<Rule[]> => {
			const [session, agents] = (await Promise.all([ctx.session.get({ sessionID } as any), ctx.agent.list({ location: { directory: folder } } as any)])) as any[]
			const id = agent ?? session.agent
			const found = agents.data.find((one: { id: string }) => one.id === id)
			if (!found) throw new Error(`There is no agent "${id}".`)
			return [...found.permissions, ...(session.permissions ?? [])]
		}
		await ctx.permission.hook("evaluate", async (event) => {
			const paths = event.effect === "deny" ? undefined : pathsOf(event)
			if (!paths) return
			const step = { action: event.action, paths, folder, project: project.directory }
			// Without a link there is nothing to ask OpenCode for, and that is nearly always so.
			if (!reaches({ ...step, rules: [] })) return
			const found = await rulesOf(event.sessionID, event.agent)
				.then((rules) => reaches({ ...step, rules }))
				.catch((problem) => ({ effect: "ask" as const, why: `A link is on the way, and what holds for the place behind it can't be told: ${problem instanceof Error ? problem.message : problem}` }))
			if (!found || found.effect === "allow") return
			event.effect = stricter(event.effect, found.effect)
			event.message = [event.message, found.why].filter(Boolean).join("\n")
		})
	},
}

export default plugin
