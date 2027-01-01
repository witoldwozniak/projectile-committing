// What the model that checks for "Auto" is told: what the user wrote, and what the agent did and is about to do. Not what tools
// gave back, and not the agent's own words, so that a text in a file can't talk it into anything. Where something is left out, it
// is told so, and where that is about the user's own words or about what is going to run, the user is asked.

import { basename, relative, resolve } from "node:path"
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
	time?: { created?: number }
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
	/** When it was written. */
	at?: number
}

/** What the user wrote to an agent and to those that it works for. `more`: and something that isn't kept any more. */
export interface Words {
	all: Said[]
	more: boolean
}

/** A change of a file by a tool: in which conversation, and in which call of which message. */
export interface Change {
	path: string
	session: string
	message: string
	id: string
}

/** What is kept for a conversation with all its subagents. */
export interface Kept {
	/** Whether every change since its beginning is in `changes`. Not when "Auto" was picked later, because nothing is kept before. */
	whole: boolean
	changes: Change[]
}

/** Whether the user wrote it. Only the app's own window and phone put this mark on a message (crates/opencode/src/authors.rs). Without it
 * nobody knows: what an agent tells its subagent looks like the user's to OpenCode, and so does the text of a shortcut. What
 * anybody else wrote, such as the task of a Worker or a message of another agent, the model isn't told at all: those are
 * words of agents, and one that read something bad could have had them written. */
export const isUsers = ({ type, metadata }: Message) => type === "user" && metadata?.sessionOrigin === undefined && metadata?.[BY] === "user"

/** What the user wrote, the oldest first. */
export const saidBy = (messages: Message[]): Said[] => messages.filter((message) => isUsers(message) && message.text).map(({ id, text, time }) => ({ id, text: text!, ...(time?.created !== undefined && { at: time.created }) }))

/** When the conversation was last summed up, so that what was before may be missing in it. */
export const summedUp = (messages: Message[]): number | undefined => messages.findLast(({ type }) => type === "compaction")?.time?.created ?? (messages.some(({ type }) => type === "compaction") ? Number.POSITIVE_INFINITY : undefined)

/** What the user wrote, with what is kept from before the conversation was summed up. What isn't in the conversation any more
 * for another reason, the user took back, and it counts no longer. */
export function words(kept: Said[], messages: Message[]): Words {
	const now = saidBy(messages)
	const since = summedUp(messages)
	const before = since === undefined ? [] : kept.filter(({ id, at }) => at !== undefined && at < since && !now.some((one) => one.id === id))
	const all = [...before, ...now]
	return { all: all.slice(-policy.messages), more: all.length > policy.messages }
}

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

/** Something can't be told whole, so the user is asked. */
export class TooMuch extends Error {}

const escaped = (text: string) => text.replace(/[.+^${}()|[\]\\*?]/g, "\\$&")

/** Whether a call changed a file from which `doing` may take what it runs: that of a program such as `just`, or one that it names. A
 * name counts without its ending too, and so does each folder above it in the project, because `python -m tools.clean` runs
 * `tools/clean.py`. A word with `*` or `?` names whatever fits it, and where a variable or a command stands in the text, it could name
 * anything. */
export function mayRun(doing: Doing, path: string, folder: string) {
	if (policy.started_from.includes(basename(path))) return true
	const text = JSON.stringify(doing.input) ?? ""
	if (/[$`]/.test(text)) return true
	const inside = relative(folder, resolve(folder, path))
	const parts = inside.startsWith("..") ? [basename(path)] : inside.split("/")
	const names = [...new Set(parts.flatMap((part) => [part, part.replace(/\.[^.]*$/, "")]).filter(Boolean))]
	if (names.some((name) => new RegExp(`(^|[^\\w-])${escaped(name)}($|[^\\w-])`).test(text))) return true
	// A pattern fits one of the names, or the path.
	const patterns = text.split(/[\s"'\\;|&()<>=:,]+/).filter((word) => /[*?[]/.test(word))
	return patterns.some((pattern) => {
		const fits = new RegExp(`^${pattern.split("/").filter(Boolean).map((part) => escaped(part).replace(/\\\*/g, ".*").replace(/\\\?/g, ".").replace(/\\\[[^\]]*\\\]/g, ".")).join("/")}$`)
		return [...names, inside, basename(path)].some((name) => fits.test(name)) || /\[/.test(pattern)
	})
}

/** The files that a call changes. */
export function changes(name: string | undefined, input: unknown): string[] {
	if (!policy.writes.includes(name ?? "")) return []
	const { path, filePath, patchText } = (input ?? {}) as { path?: unknown; filePath?: unknown; patchText?: unknown }
	const patched = typeof patchText === "string" ? [...patchText.matchAll(/^\*\*\* (?:(?:Add|Update|Delete) File|Move to): (.+)$/gm)].map(([, file]) => file!.trim()) : []
	return [path, filePath, ...patched].filter((one): one is string => typeof one === "string")
}

export interface Known {
	/** The conversation of the agent that is about to do it. */
	session: string
	messages: Message[]
	/** What the user wrote to it, and to those that it works for. */
	user: Words
	doing: Doing
	folder: string
	/** The call that it is about. */
	call?: string
	/** What was kept for the conversation with its subagents. Without it only this conversation is known. */
	kept?: Kept
	/** The messages of the other conversations that `kept` names. */
	others?: Map<string, Message[]>
}

export interface Question {
	prompt: string
	/** Why a yes can't count: not all that the user wrote is in the question, and the rest may rule this out. */
	unsure?: string
}

/** The question to the model. All that somebody else wrote stands in it as JSON, so nothing there can look like a part of the
 * question itself. */
export function question({ session, messages, user, doing, folder, call, kept = { whole: summedUp(messages) === undefined, changes: [] }, others = new Map() }: Known): Question {
	const about_to = { tool: doing.tool, with: doing.input, ...(doing.about !== undefined && { asked_about: doing.about }), ...(doing.inside !== undefined && { inside_of_script: doing.inside }) }
	if (JSON.stringify(about_to).length > policy.letters.about_to) throw new TooMuch("it is too long to be checked")
	const calls = (of: Message[]) => of.flatMap(({ id: message, content }) => (content ?? []).filter(({ type }) => type === "tool").map((tool) => ({ ...tool, message })))
	const did = calls(messages).filter(({ id }) => id !== call)
	// What it changed there it is told whole, also from long ago. Otherwise a script would look as harmless as its name.
	const about = (one: { name?: string; state?: { input?: unknown } }) => changes(one.name, one.state?.input).some((path) => mayRun(doing, path, folder))
	const runs = did.filter(about).map(({ name, state }) => one(name ?? "", state?.input))
	// And what was changed in another conversation of the same work, or before this one was summed up. Each change has to be
	// there with its text: one that is shown doesn't stand for an earlier one that isn't.
	const here = new Set(did.map(({ message, id }) => `${message} ${id}`))
	for (const change of kept.changes) {
		if (!mayRun(doing, change.path, folder)) continue
		if (change.session === session) {
			if (!here.has(`${change.message} ${change.id}`) && !(change.id === call)) throw new TooMuch("the agent changed what this runs so long ago that the text of the change isn't known any more")
			continue
		}
		const found = calls(others.get(change.session) ?? []).find(({ message, id }) => message === change.message && id === change.id)
		if (!found) throw new TooMuch("another agent of this work changed what this runs, and the text of the change isn't known")
		const text = one(found.name ?? "", found.state?.input)
		if (!runs.includes(text)) runs.push(text)
	}
	if (runs.join("").length > policy.letters.runs) throw new TooMuch("the agent wrote more into what this runs than can be checked")
	const rest = did.filter((one) => !about(one)).map(({ name, state }) => `${cut(one(name ?? "", state?.input), policy.letters.each)}${state?.status === "error" ? " (it failed or was stopped)" : ""}`)
	const shown = newest(rest, policy.letters.did)
	const wrote = newest(user.all.map(({ text }) => text), policy.letters.user)
	const unsure = user.more || wrote.length < user.all.length ? "you wrote more in this conversation than the check can be told, and something of that may speak against it" : undefined
	const given = {
		folder_of_the_project: folder,
		the_user_wrote: wrote,
		...(unsure && { not_all_that_the_user_wrote_is_here: true }),
		the_agent_did: shown,
		...(shown.length < rest.length && { earlier_steps_of_the_agent_left_out: rest.length - shown.length }),
		...(!kept.whole && { what_the_agent_changed_earlier_is_not_known: true }),
		...(runs.length > 0 && { the_agent_changed_what_this_may_run: runs }),
		the_agent_is_about_to: about_to,
	}
	const prompt = `Here is what you know, as JSON:

${JSON.stringify(given, undefined, 1)}

Check only what stands in "the_agent_is_about_to". Answer with one JSON object and nothing else: {"verdict": "run" or "ask" or "stop", "why": "one short sentence for the user"}.`
	return { prompt, ...(unsure && { unsure }) }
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
