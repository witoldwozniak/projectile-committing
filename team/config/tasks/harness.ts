// What this plugin asks of OpenCode, in one place. The names of its fields are here and nowhere else in this folder.

import type { Plugin } from "@opencode/plugin"
import type { Rule } from "../setups/denied.ts"
import { MODE, type Mode, modeOf } from "./modes.ts"
import { Refused, Unreachable } from "./tracker.ts"

/** The session that a task's session reports to, in its metadata. It isn't OpenCode's `parentID`: OpenCode wakes a parent
 * after every run of its child, also when the child only answered another Worker. */
export const PARENT = "projectile-committing-parent"
/** Who wrote a message that the user didn't, in the message's metadata (crates/opencode/README.md, "Who wrote a message"). */
export const BY = "projectile-committing-by"
const PROGRAM = "tasks"

/** What OpenCode calls the effort that a model has by itself. It is none of those that can be picked. */
export const DEFAULT = "default"

export interface Session {
	id: string
	agent?: string
	model?: { id: string; providerID: string; variant?: string }
	title?: string
	parentID?: string
	projectID: string
	location: { directory: string }
	metadata?: Record<string, unknown>
	permissions?: Rule[]
	/** In US dollars. */
	cost?: number
	outcome?: "succeeded" | "failed" | "interrupted"
	time: { created: number; updated: number; busy?: number; idle?: number }
}

/** The error of a model, or of what is around it. */
export interface Failure {
	type?: string
	message?: string
	response?: { body?: string }
}

export interface Agent {
	id: string
	mode?: string
	permissions: Rule[]
}

export interface Model {
	id: string
	providerID: string
	name?: string
	variants?: { id: string }[]
}

export type Choice = { provider: string; id: string; effort?: string }

/** Marks a message that is meant to wake its conversation. OpenCode says that it has a message, and only then begins the run that
 * reads it. When it ends in between, the adapter of the window and of Delivery finds the message by this and wakes the conversation
 * (`left_unread` in crates/opencode/src/halts.rs). */
export const WAKES = "projectile-committing-wakes"

/** How long the plugin may take to start in another folder. */
const START_MS = 20_000

/** How long the settings may take after that. */
const SETTLE_MS = 5000

/** How long it may take for one answer, */
const ANSWER_MS = 30_000
/** and for a new worktree, in which the project's own commands run first, such as installing packages. */
const TREE_MS = 20 * 60_000

/** Waits only so long, and then says for what. */
async function within<T>(what: string, work: Promise<T>, late: () => Error = () => new Unreachable(`OpenCode didn't answer within ${ANSWER_MS / 1000} seconds. It was asked for ${what}.`), limit = ANSWER_MS): Promise<T> {
	let timer: ReturnType<typeof setTimeout> | undefined
	try {
		return await Promise.race([work, new Promise<never>((_, reject) => (timer = setTimeout(() => reject(late()), limit)))])
	} finally {
		clearTimeout(timer)
	}
}

/** Whether OpenCode says that there is no such thing, and not that something went wrong. */
const isGone = (problem: unknown) => /not ?found/i.test(`${(problem as { _tag?: string })?._tag ?? ""} ${(problem as Error)?.name ?? ""} ${(problem as Error)?.message ?? problem}`)

/** Whoever starts a session needs one, so that no way to a running Worker forgets to ask whether it may run. Only `#mayRun` in
 * manager.ts makes them for Workers. */
export class Pass {
	constructor(readonly to: "a Worker" | "a Coordinator") {}
}

export class Harness {
	/** The plugin runs once in each folder, and any of these can be asked about all. */
	constructor(
		readonly ctx: () => Plugin.Context,
		/** The one that runs in a folder. Only that one reaches the requests for approvals there. */
		readonly ctxIn: (directory: string) => Plugin.Context | undefined,
	) {}

	/** OpenCode's name for the project of each folder. Only the plugin that runs there is told. */
	readonly projects = new Map<string, string>()
	/** The main checkout that each folder belongs to. Its setup and its secrets are those that agents get there. */
	readonly homes = new Map<string, string>()

	async session(sessionID: string): Promise<Session | undefined> {
		try {
			return (await within("a conversation", this.ctx().session.get({ sessionID } as any))) as unknown as Session
		} catch (problem) {
			if (isGone(problem)) return undefined
			throw problem
		}
	}

	async mode(sessionID: string): Promise<Mode | undefined> {
		return modeOf((await this.session(sessionID))?.metadata)
	}

	/** The conversation with the project's Coordinator that was started last, which is its main channel. The window and Delivery
	 * take the same one: format/coordinator.json has the rule. All pages are read, from what was changed
	 * longest ago: one that changes meanwhile moves to the end, where it is still found. */
	async coordinator(home: string): Promise<Session | undefined> {
		let latest: Session | undefined
		for (let cursor: string | undefined; ; ) {
			const page = (await within("the conversations of a project", this.ctx().session.list((cursor ? { cursor } : { directory: home, parentID: null, archived: false, order: "asc", limit: 100 }) as any))) as unknown as { data: Session[]; cursor?: { next?: string } }
			for (const found of page.data) {
				if (found.agent !== "coordinator" || found.parentID) continue
				const later = latest && (found.time.created - latest.time.created || (found.id > latest.id ? 1 : -1))
				if (later === undefined || later > 0) latest = found
			}
			cursor = page.cursor?.next ?? undefined
			if (!cursor || page.data.length === 0) return latest
		}
	}

	/** This starts the plugin there too. */
	async agents(directory: string): Promise<Agent[]> {
		return ((await within(`the agents in ${directory}`, this.ctx().agent.list({ location: { directory } } as any))) as unknown as { data: Agent[] }).data
	}

	/** The agent `id` in a folder with its rules, once OpenCode has put the settings in: right after a folder is first used, it
	 * names agents without what is denied to them, or not at all. */
	async agent(directory: string, id: string): Promise<Agent> {
		await this.project(directory)
		const end = Date.now() + START_MS
		for (let before = ""; ; await Bun.sleep(50)) {
			const agents = await this.agents(directory)
			const found = agents.find((agent) => agent.id === id)
			if (found && before === JSON.stringify(found)) return found
			before = JSON.stringify(found) ?? ""
			// The settings are there when an agent of theirs is, and then the one that isn't there won't come.
			if (!found && Date.now() > end - START_MS + SETTLE_MS && agents.length > 0) throw new Refused(`There is no agent "${id}" in ${directory}. There are: ${agents.map((agent) => agent.id).join(", ")}.`)
			if (Date.now() > end) throw new Error(`OpenCode doesn't say what the agent "${id}" may do in ${directory}.`)
		}
	}

	async home(directory: string): Promise<string> {
		await this.project(directory)
		return this.homes.get(directory)!
	}

	/** OpenCode's own name for the project in a folder. */
	async project(directory: string): Promise<string> {
		const end = Date.now() + START_MS
		for (await this.agents(directory); ; await Bun.sleep(20)) {
			const found = this.projects.get(directory)
			if (found) return found
			if (Date.now() > end) throw new Error(`The plugin for tasks doesn't start in ${directory}.`)
		}
	}

	/** The models in a folder, once OpenCode has loaded it. It says that there are none for a moment, also when it names the agents
	 * already. */
	async models(directory: string): Promise<Model[]> {
		const end = Date.now() + START_MS
		for (let before = -1; ; await Bun.sleep(50)) {
			const { data } = (await within(`the models in ${directory}`, this.ctx().model.list({ location: { directory } } as any))) as unknown as { data: Model[] }
			if (data.length > 0 && data.length === before) return data
			if (Date.now() > end) throw new Refused(`OpenCode names no models in ${directory}, so nobody can work there. The user has to sign in at a provider.`)
			before = data.length
		}
	}

	/** The providers in a folder, with the names that they give themselves. */
	async providers(directory: string): Promise<{ id: string; name: string }[]> {
		return ((await within(`the providers in ${directory}`, this.ctx().provider.list({ location: { directory } } as any))) as unknown as { data: { id: string; name: string }[] }).data
	}

	/** Makes the session, or finds the one with that id. */
	async create(session: { id: string; directory: string; agent: string; title: string; model?: Choice; mode?: Mode; permissions?: Rule[]; parent?: string }) {
		const { id, directory, agent, title, model, mode, permissions, parent } = session
		// A run that begins while there are no models fails, and nothing tries it again.
		await this.models(directory)
		const made = this.ctx().session.create({
			id,
			title,
			agent,
			location: { directory },
			metadata: { ...(mode && { [MODE]: mode }), ...(parent && { [PARENT]: parent }) },
			...(permissions && { permissions }),
			...(model && { model: { id: model.id, providerID: model.provider, ...(model.effort && { variant: model.effort }) } }),
		} as any)
		await within("a new conversation", made)
	}

	/** Gives a session its first message, or one that it has already under this id. */
	async begin(_: Pass, sessionID: string, id: string, text: string) {
		await within("the first message", this.ctx().session.prompt({ sessionID, id, text, metadata: { [BY]: { program: PROGRAM } } } as any))
	}

	/** Tells an agent something that this program says. The same id arrives once. With a pass it starts the agent, and otherwise the
	 * agent reads it in its next run. `about`: the conversation that the window opens from there. `wakes`: also when OpenCode ends before it has begun to read. */
	async tell(sessionID: string, id: string, text: string, label: string, pass?: Pass, wakes = false, about?: string) {
		await within("a message", this.ctx().session.synthetic({ sessionID, id, text, description: label, resume: pass !== undefined, metadata: { [BY]: { program: PROGRAM, ...(about && { about }) }, ...(wakes && { [WAKES]: true }) } } as any))
	}

	/** Sends back a step that waits for an approval, and the agent reads why. `false`: the user was faster. */
	async again(sessionID: string, requestID: string, message: string): Promise<boolean> {
		try {
			const directory = (await this.session(sessionID))?.location.directory
			const there = directory === undefined ? undefined : this.ctxIn(directory)
			if (!there) throw new Error(`The plugin for tasks doesn't run in ${directory ?? "the folder of that conversation"}, so a step there still waits for an approval.`)
			await within("an answer to a request", there.permission.reply({ sessionID, requestID, decision: "reject", message } as any))
			return true
		} catch (problem) {
			if (!isGone(problem)) throw problem
			return false
		}
	}

	/** Why the last run of a conversation failed. */
	async failure(sessionID: string): Promise<Failure | undefined> {
		const messages = (await within("a conversation", this.ctx().session.context({ sessionID } as any))) as unknown as { type: string; error?: Failure }[]
		return messages.findLast(({ type }) => type === "assistant")?.error
	}

	/** `goes_on`: with what was written to it meanwhile, which is lost otherwise. */
	async stop(sessionID: string, goes_on = false) {
		await within("the end of a run", this.ctx().session.interrupt({ sessionID, ...(goes_on && { resume: true }) } as any))
	}

	async trees(projectID: string): Promise<string[]> {
		return ((await within("the worktrees", this.ctx().worktree.list({ projectID } as any))) as unknown as { directory: string }[]).map(({ directory }) => directory)
	}

	/** A new worktree of the repository in the folder `of`. The project's own commands ran in it when this returns. */
	async tree(projectID: string, of: string, name: string, branch?: string): Promise<string> {
		const made = this.ctx().worktree.create({ projectID, from: of, name, ...(branch && { branch }) } as any)
		const late = () => new Error(`The new separate copy (Git worktree) wasn't ready within ${TREE_MS / 60_000} minutes. Its commands may still be running.`)
		return ((await within("a worktree", made, late, TREE_MS)) as unknown as { directory: string }).directory
	}

	/** Finds worktrees that OpenCode doesn't know, such as one that a kill left half made. */
	async lookForTrees(projectID: string) {
		await within("a look for worktrees", this.ctx().worktree.refresh({ projectID } as any))
	}

	/** Refuses when something in it isn't committed. */
	async dropTree(projectID: string, directory: string) {
		await within("the end of a worktree", this.ctx().worktree.remove({ projectID, directory, force: false } as any))
	}

	/** The conversations in a folder, with their subagents. */
	async sessionsIn(directory: string): Promise<Session[]> {
		const all: Session[] = []
		for (let cursor: string | undefined; ; ) {
			const page = (await within("the conversations in a folder", this.ctx().session.list((cursor ? { cursor } : { directory, limit: 100 }) as any))) as unknown as { data: Session[]; cursor?: { next?: string } }
			all.push(...page.data)
			cursor = page.cursor?.next ?? undefined
			if (!cursor || page.data.length === 0) return all
		}
	}

	async removeTree(projectID: string, directory: string) {
		await within("the end of a worktree", this.ctx().worktree.remove({ projectID, directory, force: true } as any))
	}
}
