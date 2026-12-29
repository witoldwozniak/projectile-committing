// The OpenCode plugin for what is behind a path, in every conversation on the team's server: a link counts as what it leads to
// (links.ts), and a search gives nothing out that can't be read freely (contents.ts). It only ever makes things stricter.

import type { Plugin } from "@opencode/plugin"
import { relative, resolve } from "node:path"
import { last, type Rule } from "../setups/denied.ts"
import { Manager } from "../tasks/manager.ts"
import { rules as modeRules } from "../tasks/modes.ts"
import { inFile, kept, moved, reading, renamed, searched, shown, USUAL } from "./contents.ts"
import { pathsOf, reaches, stricter, written } from "./links.ts"
import { files, type Match, search as without } from "./search.ts"

const plugin: Plugin.Plugin = {
	id: "projectile-committing.links",
	async setup(ctx) {
		const { directory: folder, project } = ctx.location
		/** What holds for an agent in a conversation, in OpenCode's order. A Worker whose mode was lowered keeps the rules that it began
		 * with, so for it those of the lower mode count. */
		const rulesOf = async (sessionID: string, agent: string | undefined): Promise<Rule[]> => {
			const [session, agents] = (await Promise.all([ctx.session.get({ sessionID } as any), ctx.agent.list({ location: { directory: folder } } as any)])) as any[]
			const id = agent ?? session.agent
			const found = agents.data.find((one: { id: string }) => one.id === id)
			if (!found) throw new Error(`There is no agent "${id}".`)
			const lowered = (await Manager.of().holds(sessionID))?.mode
			return [...found.permissions, ...(lowered ? modeRules(lowered, found.permissions) : (session.permissions ?? []))]
		}
		await ctx.permission.hook("evaluate", async (event) => {
			const paths = event.effect === "deny" ? undefined : pathsOf(event)
			if (!paths) return
			const place = { folder, project: project.directory }
			const [before, message] = [event.effect, event.message]
			const looks = (rules: Rule[]) => {
				const read = event.action === "grep" ? searched(paths[0]!, { ...place, rules }) : event.action === "edit" ? renamed(event.metadata, { ...place, rules }) : undefined
				// Where the user is asked anyway, only a link is worth a word more.
				return [reaches({ action: event.action, paths, ...place, rules }), read?.effect === before ? undefined : read]
			}
			// Mostly there is nothing to look at, and then nothing to ask OpenCode for.
			if (!reaches({ action: event.action, paths, ...place, rules: [] }) && !(event.action === "grep" ? inFile(paths[0], folder) : event.action === "edit" && moved(event.metadata, folder).length > 0)) return
			const found = await rulesOf(event.sessionID, event.agent)
				.then(looks)
				.catch((problem) => [{ effect: "ask" as const, why: `What holds for the place that this is about can't be told: ${problem instanceof Error ? problem.message : problem}` }])
			const strict = found.filter((look) => look !== undefined && look.effect !== "allow")
			event.effect = strict.reduce((effect, look) => stricter(effect, look!.effect), before)
			event.message = [message, ...strict.map((look) => look!.why)].filter(Boolean).join("\n") || undefined
		})
		await ctx.tool.transform((editor) => {
			editor.update("grep", (tool) => {
				const search = tool.execute
				tool.execute = async (input: any, context) => {
					const rules = await rulesOf(context.sessionID, context.agent)
					// One file was asked about by its name, and where searching itself is a question, the user's answer counts.
					if (inFile(input.path, folder) || last(rules, "grep", input.pattern)?.effect !== "allow" || kept(rules).length === 0) return search(input, context)
					// This asks what there is to ask, tells what is wrong with the search, and is the result when nothing has to be left out.
					const all = await search(input, context)
					const root = written(folder, input.path ?? ".")
					const place = { folder, project: project.directory, rules }
					const isClosed = (path: string) => reading(path, place) !== "allow"
					const named = (await files(root, input.include, context.signal)).filter((path) => isClosed(resolve(root, path)))
					// One of them can be gone again by now.
					const seen = (all.output as Match[]).map(({ entry }) => entry.path).filter(isClosed)
					const closed = [...new Set([...named, ...seen.map((path) => relative(root, resolve(folder, path)))])]
					if (closed.length === 0) return all
					// Nothing of the first one may tell what is in these files, not even how much it found.
					const limit = input.limit ?? USUAL
					const found = await without(root, input, closed, limit + 1, context.signal)
					return shown(found.filter(({ entry }) => !isClosed(resolve(root, entry.path))), limit, closed, root, folder)
				}
			})
		})
	},
}

export default plugin
