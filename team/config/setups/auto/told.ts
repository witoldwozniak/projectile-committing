// What the model that checks for "Auto" is told: what the user wrote, and what the agent did and is about to do. Not what tools
// gave back, and not the agent's own words, so that a text in a file can't talk it into anything.

import { basename } from "node:path"
import policy from "./policy.json"

/** Who wrote a message that the user didn't, in its metadata (../../tasks/harness.ts). */
const BY = "projectile-committing-by"

/** The model that wrote an answer. */
export interface Ran {
	providerID: string
	id: string
}

/** A message of a conversation, as OpenCode gives it. */
export interface Message {
	id: string
	type: string
	text?: string
	metadata?: Record<string, unknown>
	model?: Ran
	content?: { type: string; id?: string; name?: string; state?: { status?: string; input?: unknown } }[]
}

export interface Doing {
	tool: string
	input: unknown
	/** What OpenCode asks about, where that says more. */
	about?: unknown
	/** The script that calls the tool. */
	inside?: unknown
}

export interface Said {
	id: string
	text: string
}

/** Whether the user wrote it. Only the app's own window and phone put this mark on a message (crates/opencode/src/authors.rs). Without it
 * nobody knows: what an agent tells its subagent looks like the user's to OpenCode, and so does the text of a shortcut. */
export const isUsers = ({ type, metadata }: Message) => type === "user" && metadata?.sessionOrigin === undefined && metadata?.[BY] === "user"

/** What the user wrote, the oldest first. */
export const saidBy = (messages: Message[]): Said[] => messages.filter((message) => isUsers(message) && message.text).map(({ id, text }) => ({ id, text: text! }))

/** What somebody else told the agent, such as the task of a Worker. */
const others = (messages: Message[]) => messages.filter((message) => message.type === "user" && !isUsers(message) && message.text).map(({ text }) => text!)

/** The beginning and the end of a text that is too long, and how much is missing. */
export function cut(text: string, most: number) {
	if (text.length <= most) return text
	const half = Math.floor(most / 2)
	return `${text.slice(0, half)} [… ${text.length - 2 * half} letters are left out …] ${text.slice(-half)}`
}

/** The newest of `all` that fit into `most` letters, in their order. */
function newest(all: string[], most: number) {
	const kept: string[] = []
	for (let left = most, at = all.length - 1; at >= 0 && (left -= all[at]!.length) >= 0; at--) kept.unshift(all[at]!)
	return kept
}

const one = (tool: string, input: unknown) => {
	const command = tool === "shell" ? (input as { command?: unknown } | undefined)?.command : undefined
	return `${tool}: ${typeof command === "string" ? command : (JSON.stringify(input) ?? "")}`
}

export class TooMuch extends Error {}

/** Whether a call changed a file from which `doing` may take what it runs: one that it names, or that of a program such as `just`. */
export function mayRun(doing: Doing, path: string) {
	const name = basename(path)
	return policy.started_from.includes(name) || (JSON.stringify(doing.input) ?? "").includes(name)
}

/** The files that a call changes. */
export function changes(name: string | undefined, input: unknown): string[] {
	if (!policy.writes.includes(name ?? "")) return []
	const { path, filePath, patchText } = (input ?? {}) as { path?: unknown; filePath?: unknown; patchText?: unknown }
	const patched = typeof patchText === "string" ? [...patchText.matchAll(/^\*\*\* (?:(?:Add|Update|Delete) File|Move to): (.+)$/gm)].map(([, file]) => file!.trim()) : []
	return [path, filePath, ...patched].filter((one): one is string => typeof one === "string")
}

/** The question to the model. All that somebody else wrote stands in it as JSON, so nothing there can look like a part of the
 * question itself. `call` is the one that it is about, and `changed` all files that the agent ever changed in this
 * conversation. */
export function question(messages: Message[], user: Said[], doing: Doing, folder: string, call: string | undefined, changed: string[] = []): string {
	const about_to = { tool: doing.tool, with: doing.input, ...(doing.about !== undefined && { asked_about: doing.about }), ...(doing.inside !== undefined && { inside_of_script: doing.inside }) }
	if (JSON.stringify(about_to).length > policy.letters.about_to) throw new TooMuch("it is too long to be checked")
	const did = messages.flatMap(({ content }) => content ?? []).filter(({ type, id }) => type === "tool" && id !== call)
	// What it changed there it is told whole, also from long ago. Otherwise a script would look as harmless as its name.
	const about = (one: (typeof did)[number]) => changes(one.name, one.state?.input).some((path) => mayRun(doing, path))
	const runs = did.filter(about).map(({ name, state }) => one(name ?? "", state?.input))
	if (runs.join("").length > policy.letters.runs) throw new TooMuch("the agent wrote more into what this runs than can be checked")
	const shown = new Set(did.flatMap(({ name, state }) => changes(name, state?.input)))
	if (changed.some((path) => !shown.has(path) && mayRun(doing, path))) throw new TooMuch("the agent changed what this runs so long ago that its text isn't known any more")
	const told = others(messages)
	const given = {
		folder_of_the_project: folder,
		the_user_wrote: newest(user.map(({ text }) => cut(text, policy.letters.each)), policy.letters.user),
		...(told.length > 0 && { somebody_else_wrote: newest(told.map((text) => cut(text, policy.letters.each)), policy.letters.user) }),
		the_agent_did: newest(did.filter((one) => !about(one)).map(({ name, state }) => `${cut(one(name ?? "", state?.input), policy.letters.each)}${state?.status === "error" ? " (it failed or was stopped)" : ""}`), policy.letters.did),
		...(runs.length > 0 && { the_agent_changed_what_this_may_run: runs }),
		the_agent_is_about_to: about_to,
	}
	return `Here is what you know, as JSON:

${JSON.stringify(given, undefined, 1)}

Check only what stands in "the_agent_is_about_to". Answer with one JSON object and nothing else: {"verdict": "run" or "ask" or "stop", "why": "one short sentence for the user"}.`
}

export interface Answer {
	verdict: "run" | "ask" | "stop"
	why: string
}

/** What the model answered. Whatever isn't exactly what it was asked for is no answer. */
export function answerOf(text: string): Answer | undefined {
	const bare = text.trim().replace(/^```(?:json)?\s*([\s\S]*?)\s*```$/, "$1")
	let said: unknown
	try {
		said = JSON.parse(bare)
	} catch {
		return undefined
	}
	if (typeof said !== "object" || said === null || Array.isArray(said)) return undefined
	const { verdict, why } = said as Record<string, unknown>
	if ((verdict !== "run" && verdict !== "stop" && verdict !== "ask") || typeof why !== "string") return undefined
	return { verdict, why: cut(why.replace(/[\p{C}\p{Zl}\p{Zp}\s]+/gu, " ").trim(), policy.letters.why) }
}
