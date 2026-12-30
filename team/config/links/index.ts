// The OpenCode plugin for what is behind a path, in every conversation on the team's server: a link counts as what it leads to
// (links.ts), and a search gives nothing out that can't be read freely (contents.ts). It only ever makes things stricter.

import type { Plugin } from "@opencode/plugin"
import { last, type Rule } from "../setups/denied.ts"
import { Manager } from "../tasks/manager.ts"
import { modeOf, rules as modeRules } from "../tasks/modes.ts"
import { closed, EACH, inFile, kept, protects, shown, USUAL } from "./contents.ts"
import { pathsOf, reaches, SEARCHES, stricter, written } from "./links.ts"
import { files, search as searchWithout } from "./search.ts"

const plugin: Plugin.Plugin = {
	id: "projectile-committing.links",
	async setup(ctx) {
		const { directory: folder, project } = ctx.location
		/** What holds for an agent in a conversation, in OpenCode's order. A Worker whose mode was lowered keeps the rules that it began
		 * with, so for it those of the lower mode count. */
		const holds = async (sessionID: string, agent: string | undefined): Promise<{ rules: Rule[]; full: boolean }> => {
			const [session, agents] = (await Promise.all([ctx.session.get({ sessionID } as any), ctx.agent.list({ location: { directory: folder } } as any)])) as any[]
			const id = agent ?? session.agent
			const found = agents.data.find((one: { id: string }) => one.id === id)
			if (!found) throw new Error(`There is no agent "${id}".`)
			const lowered = (await Manager.of().holds(sessionID))?.mode
			const rules = [...found.permissions, ...(lowered ? modeRules(lowered, found.permissions) : (session.permissions ?? []))]
			return { rules, full: (lowered ?? modeOf(session.metadata)) === "full_access" }
		}
		/** What the agent wrote as the `include` of a search for which OpenCode got another one, for the user to see. */
		const includes = new Map<unknown, string | undefined>()
		await ctx.permission.hook("evaluate", async (event) => {
			if (event.metadata && includes.has(event.metadata.include)) event.metadata.include = includes.get(event.metadata.include)
			const paths = event.effect === "deny" ? undefined : pathsOf(event)
			if (!paths) return
			const place = { folder, project: project.directory }
			const step = { action: event.action, paths, metadata: event.metadata, before: event.effect }
			// Which searches and links there are is known without the rules. What was allowed for good isn't told from what is free.
			if (!reaches({ action: event.action, paths, ...place, rules: [] }) && SEARCHES.includes(event.action) && !(event.action === "grep" && inFile(paths[0], folder))) return
			const found = await holds(event.sessionID, event.agent)
				.then(({ rules, full }) => [reaches({ action: event.action, paths, ...place, rules }), ...protects(step, { ...place, rules, full })])
				.catch((problem) => [{ effect: "ask" as const, why: `What holds for the place that this is about can't be told: ${problem instanceof Error ? problem.message : problem}` }])
			const strict = found.filter((look) => look !== undefined && look.effect !== "allow")
			if (strict.length === 0) return
			event.effect = strict.reduce((effect, look) => stricter(effect, look!.effect), event.effect)
			// Each in one line: an agent chooses the names in it, which must not read like words of this program.
			event.message = [event.message, ...strict.map((look) => look!.why.replace(/[\p{Cc}\p{Zl}\p{Zp}]+/gu, " ")), ...(event.effect === "ask" ? [EACH] : [])].filter(Boolean).join("\n")
		})
		await ctx.tool.transform((editor) => {
			editor.update("grep", (tool) => {
				const search = tool.execute
				tool.execute = async (input: any, context) => {
					const { rules } = await holds(context.sessionID, context.agent)
					// One file was asked about by its name, and where searching itself is a question, the user's answer counts.
					if (inFile(input.path, folder) || last(rules, "grep", input.pattern)?.effect !== "allow" || kept(rules).length === 0) return search(input, context)
					// OpenCode's own search asks what there is to ask and tells what is wrong with this one. It opens no file, because how long
					// it takes, and whether it ends at all, would tell what is in them.
					const nothing = `!{**,${crypto.randomUUID()}}`
					includes.set(nothing, input.include)
					try {
						await search({ ...input, include: nothing }, context)
					} finally {
						includes.delete(nothing)
					}
					const root = written(folder, input.path ?? ".")
					const place = { folder, project: project.directory, rules }
					const limit = input.limit ?? USUAL
					for (let tries = 0; tries < 3; tries++) {
						// The agent may write what is ignored, also while this runs, so what is left out doesn't go by it. Only the names that it is told do.
						const [all, usual] = await Promise.all([files(root, input.include, { ignored: true, signal: context.signal }), files(root, input.include, { signal: context.signal })])
						const without = closed(all, root, place)
						const found = without.length === all.length ? [] : await searchWithout(root, input, without, limit + 1, context.signal)
						// Such a file came in between, or has its name since. With its lines only taken out, their number would still tell of them.
						if (closed(found.map(({ entry }) => entry), root, place).length > 0) continue
						return shown(found, limit, closed(usual, root, place).map(({ path }) => path), root, folder)
					}
					throw new Error("Files that can't be read without a question came into this folder while the search went on, three times. Search again.")
				}
			})
		})
	},
}

export default plugin
