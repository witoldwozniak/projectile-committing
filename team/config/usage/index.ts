// The OpenCode plugin with the tool `usage_look`: what is used of the limits of the user's subscriptions. It only reads, and takes
// nothing from the agent. Only the Coordinator has it: who may use it is in ../opencode.json and ../agents, and OpenCode hides a
// tool that a role is denied.

import { join } from "node:path"
import type { Plugin } from "@opencode/plugin"
import { dataFolder } from "../setups/setup.ts"
import { ask, Unasked } from "./ask.ts"
import { words } from "./words.ts"

const plugin: Plugin.Plugin = {
	id: "projectile-committing.usage",
	async setup(ctx) {
		await ctx.tool.transform((tools) => {
			tools.add({
				name: "usage_look",
				description:
					"Says how much is used of each limit of the user's subscriptions, such as \"5 hours\" and \"Week\", when it resets, and how old the numbers are. It only reads, and an answer is kept for a few minutes, so calling it again at once brings nothing new.",
				options: { codemode: false },
				input: { type: "object", properties: {}, additionalProperties: false },
				execute: async (_, context) => {
					const looked = await ask(join(dataFolder(), "delivery.sock"), context.signal)
					try {
						return { content: words(looked, Date.now()) }
					} catch {
						// What can't be read isn't repeated, because nobody knows what is in it.
						throw new Unasked("The answer about the limits can't be understood, so nothing is known of them now. Parts of the app may be of different versions.")
					}
				},
			})
		})
	},
}

export default plugin
