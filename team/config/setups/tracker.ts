// Rules out of corrections, and what the user has to hear, which the tracker keeps (format/README.md, "The tracker"). The plugin signs in as agents do,
// so it can suggest a rule and can't make one hold: only the user does that, and the tracker sees to it.

import { createHash } from "node:crypto"
import { existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { type Access, call } from "./line.ts"
import { dataFolder, Problem } from "./setup.ts"

export interface Rule {
	project?: string
	text: string
	state: "suggested" | "on" | "off"
	from: { session: string; message: string }
	/** The rule that it contradicts. */
	against?: string
}

interface Record<Fields> {
	id: string
	revision: number
	fields: Fields
}

/** A rule that holds, as agents are told of it. */
export interface Holding {
	id: string
	text: string
}

interface Listed<Fields> {
	records: Record<Fields>[]
	/** The tracker sends a long list in parts, and says where the next one begins. */
	next?: { skip: number }
}

/** The tracker takes only letters and digits in an id, and the names of other programs have more. */
export const eventId = (which: string[]) => `event_${createHash("sha256").update(JSON.stringify(which)).digest("hex").slice(0, 32)}`

export class Tracker {
	constructor(readonly path = join(dataFolder(), "tracker.json")) {}

	/** Its sign-ins, to hide them. */
	tokens(): string[] {
		try {
			const { tokens = {}, proof } = JSON.parse(readFileSync(this.path, "utf8")) as { tokens?: object; proof?: unknown }
			return [...Object.values(tokens), proof].filter((one): one is string => typeof one === "string")
		} catch {
			// It isn't running, or is just writing them. What asks it for something says so.
			return []
		}
	}

	/** The rules that hold in the project in the folder `home`, or `undefined` when no tracker runs. */
	async rules(session: string, home: string): Promise<Holding[] | undefined> {
		if (!existsSync(this.path)) return undefined
		const [project, records] = await Promise.all([this.project(session, home), this.#list<Rule>(session, "rule")])
		const holding = records.filter(({ fields }) => fields.state === "on" && (!fields.project || fields.project === project))
		// A rule of the project is an exception from the general one that it contradicts, whichever of the two names the other.
		const against = (one: Record<Rule>, other: Record<Rule>) => one.fields.against === other.id || other.fields.against === one.id
		const excepted = (general: Record<Rule>) => !general.fields.project && holding.some((own) => own.fields.project && against(own, general))
		return holding.filter((rule) => !excepted(rule)).map(({ id, fields }) => ({ id, text: fields.text }))
	}

	async suggest(session: string, rule: Omit<Rule, "state">): Promise<void> {
		await this.#call(session, "save", { kind: "rule", fields: { ...rule, state: "suggested" } })
	}

	/** Writes down for the user what happened, in the project's timeline. The same `which` is there once. */
	async asked(session: string, which: string[], about: { project: string; task?: string; text: string; why: string; at: number }): Promise<void> {
		const id = eventId(which)
		const there = (await this.#list(session, "event")).some((record) => record.id === id)
		if (!there) await this.#call(session, "save", { kind: "event", id, revision: 0, fields: { ...about, who: { agent: session }, what: "asked", leads_to: { session } } })
	}

	/** The id of the project's record. */
	async project(session: string, home: string): Promise<string | undefined> {
		const records = await this.#list<{ directory?: string }>(session, "project")
		return records.find(({ fields }) => fields.directory === home)?.id
	}

	async #list<Fields>(session: string, kind: string): Promise<Record<Fields>[]> {
		const all: Record<Fields>[] = []
		for (let skip = 0; ; ) {
			const { records, next } = await this.#call<Listed<Fields>>(session, "list", { kind, skip })
			all.push(...records)
			if (!next) return all
			if (!(next.skip > skip)) throw new Problem("The tracker sends the same part of a list again.")
			skip = next.skip
		}
	}

	async #call<Answer>(session: string, name: string, words: object): Promise<Answer> {
		if (!existsSync(this.path)) throw new Problem("The tracker isn't running, so nothing can be kept there.")
		const access = JSON.parse(readFileSync(this.path, "utf8")) as Access
		const said = await call(access, JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: words, _meta: { "ai.opencode/sessionID": session } } }))
		if (said.status !== 200) throw new Problem(`The tracker answered ${said.status}.`)
		const { result, error } = JSON.parse(said.text) as { result?: { content: { text: string }[]; isError?: boolean }; error?: { message: string } }
		const text = result?.content[0]?.text
		if (!result || text === undefined) throw new Problem(`The tracker doesn't understand this: ${error?.message ?? "it sent no answer"}`)
		if (result.isError) throw new Problem(text)
		return JSON.parse(text) as Answer
	}
}
