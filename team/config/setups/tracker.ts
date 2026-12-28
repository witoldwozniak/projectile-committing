// Rules out of corrections, which the tracker keeps (format/README.md, "The tracker"). The plugin signs in as agents do,
// so it can suggest a rule and can't make one hold: only the user does that, and the tracker sees to it.

import { existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { dataFolder, Problem } from "./setup.ts"

export interface Rule {
	project?: string
	text: string
	state: "suggested" | "on" | "off"
	from: { session: string; message: string }
}

interface Record<Fields> {
	id: string
	revision: number
	fields: Fields
}

const LIMIT = 5000

export class Tracker {
	constructor(readonly path = join(dataFolder(), "tracker.json")) {}

	/** Its sign-ins, to hide them. */
	tokens(): string[] {
		try {
			return Object.values((JSON.parse(readFileSync(this.path, "utf8")) as { tokens?: object }).tokens ?? {}).filter((one): one is string => typeof one === "string")
		} catch {
			// It isn't running, or is just writing them. What asks it for something says so.
			return []
		}
	}

	/** The rules that hold in the project in the folder `home`, or `undefined` when no tracker runs. */
	async rules(session: string, home: string): Promise<string[] | undefined> {
		if (!existsSync(this.path)) return undefined
		const [project, { records }] = await Promise.all([this.project(session, home), this.#call<{ records: Record<Rule>[] }>(session, "tracker_list", { kind: "rule" })])
		return records.filter(({ fields }) => fields.state === "on" && (fields.project === undefined || fields.project === null || fields.project === project)).map(({ fields }) => fields.text)
	}

	async suggest(session: string, rule: Omit<Rule, "state">): Promise<void> {
		await this.#call(session, "tracker_save", { kind: "rule", fields: { ...rule, state: "suggested" } })
	}

	/** The id of the project's record. */
	async project(session: string, home: string): Promise<string | undefined> {
		const { records } = await this.#call<{ records: Record<{ directory?: string }>[] }>(session, "tracker_list", { kind: "project" })
		return records.find(({ fields }) => fields.directory === home)?.id
	}

	async #call<Answer>(session: string, name: string, words: object): Promise<Answer> {
		if (!existsSync(this.path)) throw new Problem("The tracker isn't running, so nothing can be kept there.")
		const { url, tokens } = JSON.parse(readFileSync(this.path, "utf8")) as { url: string; tokens: { agents: string } }
		const response = await fetch(`${url}/mcp`, {
			method: "POST",
			signal: AbortSignal.timeout(LIMIT),
			headers: { authorization: `Bearer ${tokens.agents}`, accept: "application/json, text/event-stream", "content-type": "application/json" },
			body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: words, _meta: { "ai.opencode/sessionID": session } } }),
		})
		if (!response.ok) throw new Problem(`The tracker answered ${response.status}.`)
		const { result, error } = (await response.json()) as { result?: { content: { text: string }[]; isError?: boolean }; error?: { message: string } }
		const text = result?.content[0]?.text
		if (!result || text === undefined) throw new Problem(`The tracker doesn't understand this: ${error?.message ?? "it sent no answer"}`)
		if (result.isError) throw new Problem(text)
		return JSON.parse(text) as Answer
	}
}
