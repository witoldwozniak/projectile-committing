// The OpenCode plugin that says which version of a Claude model answers. Claude Code calls its models "Opus" or "Sonnet", and which
// version that is changes with an update. OpenCode asks it for that too and keeps the answer, but shows only the bare name.
//
// It reads the one entry with that list out of OpenCode's database, because a plugin can't get at the storage of another. So a name
// always fits the list that OpenCode works with, and nobody has to keep a list here. When that entry looks different one day, the
// names stay as OpenCode gives them.

import { Database } from "bun:sqlite"
import { existsSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"
import type { Plugin } from "@opencode/plugin"
import { versioned } from "./names.ts"

const PROVIDER = "claude-agent"
/** What OpenCode calls its own plugin for Claude Code, and where that keeps the models (`provider.ts` there). */
const OWNER = "opencode.provider.claude-agent"
const KEY = `plugin:${[...OWNER].map((sign) => sign.charCodeAt(0).toString(16).padStart(4, "0")).join("")}:models`

/** Which model each name stands for now, such as `claude-…-5-1`. */
function resolved(): Map<string, string> {
	const file = join(process.env.XDG_DATA_HOME || join(homedir(), ".local/share"), "opencode/opencode.db")
	if (!existsSync(file)) throw new Error(`OpenCode's database isn't at ${file}`)
	const database = new Database(file, { readonly: true })
	try {
		const row = database.query("SELECT value FROM kv WHERE key = ?").get(KEY) as { value: string } | null
		const { models } = JSON.parse(row?.value ?? '{"models": []}') as { models: { id: string; resolvedModel?: string }[] }
		return new Map(models.flatMap(({ id, resolvedModel }) => (resolvedModel ? [[id, resolvedModel] as const] : [])))
	} finally {
		database.close()
	}
}

const plugin: Plugin.Plugin = {
	id: "projectile-committing.claude-names",
	async setup(ctx) {
		// OpenCode does this again each time after it stored another list.
		await ctx.provider.transform((editor) => {
			const models = [...(editor.get(PROVIDER)?.models.values() ?? [])]
			if (models.length === 0) return
			try {
				const stands = resolved()
				for (const { id, name } of models) {
					const full = versioned(name, stands.get(id))
					if (full !== name) editor.models.update(PROVIDER, id, (model) => void (model.name = full))
				}
			} catch (problem) {
				console.error("claude-names: the models of Claude Code have no version in their names:", problem)
			}
		})
	},
}

export default plugin
