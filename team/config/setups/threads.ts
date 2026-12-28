// OpenCode's own tools let an agent write to any thread of the server, start one anywhere and move one, and nothing asks. So
// a thread that has to ask for each command could have another one run it, and a thread of a project with limits could work
// in a project without them. Here is what it may reach: threads of its own project that may do no more than itself.
//
// It is about the tools of agents only. A plugin such as that for tasks makes its threads through OpenCode's own calls.

import { existsSync } from "node:fs"
import { dirname, join, resolve } from "node:path"
import { denied, last, type Rule } from "./denied.ts"
import { real } from "./guard.ts"

/** The one that allows the least first, as the window writes them (crates/opencode/src/permissions.rs). */
const MODES = ["ask_first", "accept_edits", "full_access"]
const MODE = "projectile-committing-mode"

const INSTEAD = "To give work to somebody else, make a task or write a message with the tracker's tools, or tell the user."

/** What is known of a thread. */
export interface Thread {
	id: string
	projectID: string
	agent?: string
	permissions?: readonly Rule[]
	metadata?: Record<string, unknown>
	location: { directory: string }
}

export interface Known {
	/** The thread that calls the tool. */
	caller: Thread
	thread(id: string): Promise<Thread>
	/** The agents of the project, the one that OpenCode takes by itself first. */
	agents: readonly { id: string; permissions: readonly Rule[] }[]
	/** The main checkout and the worktrees of the project. */
	folders: readonly string[]
	/** Which thread made an automation. `undefined`: nobody here saw it. */
	made(automation: string): Promise<string | undefined>
}

const text = (value: unknown) => (typeof value === "string" ? value : undefined)

/** Why the call isn't allowed, or `undefined`. */
export async function refused(tool: string, input: unknown, known: Known): Promise<string | undefined> {
	const given = (input ?? {}) as Record<string, unknown>
	const target = async (id: string | undefined) => (id === undefined || id === known.caller.id ? undefined : more(await known.thread(id), known))
	const folder = (directory: string | undefined, what: string) => (directory === undefined || isOwn(resolve(known.caller.location.directory, directory.trim().replace(/^~(?=\/|$)/, () => process.env.HOME ?? "~")), known.folders) ? undefined : `${what} ${INSTEAD}`)
	switch (tool) {
		case "opencode_session_create":
			return folder(text(given.directory), "Agents may start a thread only in their own project and its worktrees.") ?? role(text(given.agent), known)
		case "opencode_session_move":
			return folder(text(given.directory), "A thread stays in its project. Agents may move one only to the project's own worktrees.") ?? target(text(given.sessionID))
		case "opencode_session_prompt":
		case "opencode_session_interrupt":
		case "opencode_session_rename":
			return target(text(given.sessionID))
		case "automation_update":
		case "automation_pause":
		case "automation_resume":
		case "automation_delete":
			if ((await known.made(String(given.id))) !== known.caller.id) return `Only the thread that made an automation may change it. ${INSTEAD}`
			return target(aim(given))
		case "automation_create":
			return target(aim(given))
		// These change nothing.
		case "automation_list":
		case "opencode_session_search":
		case "opencode_session_read":
			return undefined
		default:
			return /^(opencode_session|automation)_/.test(tool) ? `Nobody knows here what this tool does to other threads. ${INSTEAD}` : undefined
	}
}

/** The thread that an automation writes to. */
function aim({ action }: Record<string, unknown>) {
	const { to } = (action ?? {}) as { to?: { session?: unknown } }
	return text(to?.session)
}

/** Whether a folder is of the project, and not of another repository inside it. */
export function isOwn(directory: string, folders: readonly string[]): boolean {
	const roots = folders.map(real)
	for (let at = real(directory); ; at = dirname(at)) {
		if (roots.includes(at)) return true
		if (existsSync(join(at, ".git")) || dirname(at) === at) return false
	}
}

const rulesOf = (id: string | undefined, { agents }: Known) => (id === undefined ? agents[0] : agents.find((agent) => agent.id === id))

/** Why an agent may not start a thread in this role. */
function role(id: string | undefined, known: Known) {
	const [own, other] = [rulesOf(known.caller.agent, known), rulesOf(id, known)]
	// OpenCode says itself that there is no such agent.
	if (!other) return undefined
	if (!own || last(own.permissions, "subagent", other.id)?.effect !== "allow") return `The settings don't let you start the agent "${other.id}". ${INSTEAD}`
	return lets(other.permissions, own.permissions) ? `The agent "${other.id}" may do things that are denied to you, so you can't start a thread with it. ${INSTEAD}` : undefined
}

/** Why a thread is out of reach. */
function more(thread: Thread, known: Known) {
	const { caller } = known
	if (thread.projectID !== caller.projectID) return `This thread is in another project. ${INSTEAD}`
	const [own, other] = [rulesOf(caller.agent, known), rulesOf(thread.agent, known)]
	if (!own || !other) return `Nobody knows what the agent of this thread may do. ${INSTEAD}`
	const modes = [thread, caller].map(({ metadata }) => metadata?.[MODE]).map((mode) => (mode === undefined ? undefined : MODES.indexOf(String(mode))))
	const [its, mine] = modes
	// Without a mode for both, only the same rules are sure to allow no more.
	const wider = its !== undefined && mine !== undefined ? its < 0 || its > mine : its !== mine || JSON.stringify(thread.permissions ?? []) !== JSON.stringify(caller.permissions ?? [])
	if (wider) return `This thread may do more without asking than you may. ${INSTEAD}`
	return lets(other.permissions, own.permissions) || lets(thread.permissions ?? [], (caller.permissions ?? []).filter((rule) => rule.effect === "deny"), other.permissions) ? `This thread may do things that are denied to you. ${INSTEAD}` : undefined
}

/** Whether `rules` let something through that `denying` deny. `beside` are rules that hold too. */
function lets(rules: readonly Rule[], denying: readonly Rule[], beside: readonly Rule[] = []) {
	return denying.some((rule, at) => {
		if (rule.effect !== "deny") return false
		// One that was taken back later isn't one.
		if (last(denying.slice(at), rule.action, rule.resource)?.effect !== "deny") return false
		const asked = { action: rule.action, resources: [rule.resource] }
		return denied(rules, asked) === undefined && denied(beside, asked) === undefined
	})
}
