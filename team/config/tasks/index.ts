// The OpenCode plugin behind "How agents work together" (docs/plan.md): tasks, the messages between agents, decisions and
// reports. All of it is kept by the tracker, where the user sees it. What each role may use is in ../opencode.json and
// ../agents. The work is done in manager.ts, and there is one of it for all folders.

import { readFileSync } from "node:fs"
import { join } from "node:path"
import type { Plugin } from "@opencode/plugin"
import { BY, type Choice } from "./harness.ts"
import { Manager, type Started, works } from "./manager.ts"
import { allows, MODES, type Mode } from "./modes.ts"
import { Network } from "./network.ts"
import { policy } from "./policy.ts"
import { Refusal } from "./lapses.ts"
import { isLater, isUnreachable, Refused } from "./tracker.ts"
import { line } from "./words.ts"

const text = (description: string, more: object = {}) => ({ type: "string", minLength: 1, description, ...more }) as const
const taskId = text("The id of the task, such as task_0123", { pattern: "^task_" })
const why = text("Why, in one or two sentences. The user reads it in the timeline")

const TOLD_LATER = "Don't call this again: it is written down, and is done by itself as soon as that works again."

/** The words of a problem as an agent should get them. */
const words = (problem: unknown) => (problem instanceof Error ? problem.message : String(problem))

/** Marks a message that the user has to approve. */
const ASKS = "projectile-committing-asks"

/** What the window asks about requests for permission that wait or were denied: format/README.md. Only the window can call these: they
 * need the server's password. */
const RPC = {
	id: "projectile-committing.tasks",
	methods: {
		requests: { input: { type: "object", properties: {}, additionalProperties: false }, output: { type: "object" } },
		answer: { input: { type: "object", properties: { id: { type: "string", minLength: 1 }, allow: { type: "boolean" } }, required: ["id", "allow"], additionalProperties: false }, output: { type: "object" }, errors: { refused: { type: "object" } } },
	},
	events: { requests: { schema: { type: "object" } } },
} as const

const KINDS_OF_WORK = '"interface", "tests", "bug" or "documentation"'
/** Holds what a tool that asks for nothing is about to do, for the user. */
const STEP = "projectile-committing-step"

/** Tools that ask for a permission before they do anything. `execute` only calls others, each of which comes by here. */
const ASK_THEMSELVES = new Set(["shell", "write", "edit", "patch", "read", "glob", "grep", "webfetch", "websearch", "skill", "subagent", "execute"])
/** Tools that only tell or show the user something, or end the task. */
const HARMLESS = /^(question|task_end|task_list|note_decision|message_react|canvas_(show|close|look))$/

/** What the role is told that answers beside the Coordinator. */
const BESIDE =
	"You are in one of the project's other channels. Only the Coordinator starts tasks for Workers, in the project's main channel: the one on top of the list, mostly called #general. When the user wants a task for a Worker, tell them to write it there."

/** What a Worker that has ended its task may still do, such as answer another one that asks what it found. */
const AFTER_THE_END = /^(read|glob|grep|message_send)$/

/** As many tasks are listed, the open ones first. */
const LISTED = 60

const plugin: Plugin.Plugin = {
	id: "projectile-committing.tasks",
	async setup(ctx) {
		const rules = policy(ctx.options)
		const manager = Manager.of()
		/** The project's main checkout, also in a worktree. The tracker knows the project by it. */
		const home = ctx.location.project.canonical === "/" ? ctx.location.directory : ctx.location.project.canonical

		const rpc = await ctx.rpc.register(RPC, {
			requests: async () => (await manager.lapses.all()) as any,
			answer: async (input, { error }) => {
				const { id, allow } = input as unknown as { id: string; allow: boolean }
				try {
					return (await manager.lapses.answer(id, allow)) as any
				} catch (problem) {
					throw problem instanceof Refusal || problem instanceof Refused || isUnreachable(problem) ? error("refused", problem instanceof Refused ? problem.user : words(problem), {}) : problem
				}
			},
		})
		// Before anything that asks.
		await ctx.tool.hook("execute.before", ({ tool, sessionID, messageID, id, input, codemode }) => manager.lapses.begins({ sessionID, messageID, id }, tool, input, ctx.location.directory, codemode))
		await ctx.tool.hook("execute.after", (call) => manager.lapses.ends(call))

		/** Like the tools of ../pull-requests: a role that is denied one doesn't see it, and is refused when it calls it. */
		const allowed = (action: string, resource: string, context: { sessionID: string; agent: string; messageID: string; id: string }) =>
			ctx.permission.assert({
				sessionID: context.sessionID,
				agent: context.agent,
				source: { type: "tool", messageID: context.messageID, id: context.id },
				action,
				resources: [resource],
			} as Parameters<typeof ctx.permission.assert>[0])

		/** Has the user look at a message to an agent that may do more than the sender, so that none gets work done that it may not do
		 * itself. */
		const approved = (receiver: string, message: string, context: { sessionID: string; agent: string; messageID: string; id: string }) =>
			ctx.permission.assert({
				sessionID: context.sessionID,
				agent: context.agent,
				source: { type: "tool", messageID: context.messageID, id: context.id },
				action: "message_send",
				resources: [receiver],
				metadata: { [ASKS]: true, message, from: `The agent "${context.agent}" in ${context.sessionID}` },
			} as Parameters<typeof ctx.permission.assert>[0])
		await ctx.permission.hook("evaluate", (event) => {
			if (event.action !== "message_send" || event.metadata?.[ASKS] !== true || event.effect === "deny") return
			event.effect = "ask"
			event.message = `${event.metadata.from} wants to write this to ${event.resources[0]}, which may do more:\n${event.metadata.message}`
		})

		/** What the user has allowed Workers that are held back: the session, the message with the call, and the tool. The ids of calls
		 * aren't enough: some models count them from the start in each conversation. */
		const approvedCalls = new Set<string>()
		// Whoever woke a Worker, what counts is what it does then. `manager.holds` decides that for all of them.
		const holds = (sessionID: string): ReturnType<typeof manager.holds> => manager.holds(sessionID).catch((problem) => ({ effect: "ask" as const, why: `It isn't known whether this Worker may still go on, so you are asked: ${words(problem)}` }))
		await ctx.permission.hook("evaluate", async (event) => {
			// The mode that allows the least lets an agent ask the user something, too.
			if (event.effect === "deny" || event.action === "question") return
			if (event.source && approvedCalls.has(`${event.sessionID} ${event.source.messageID} ${event.action}`)) return
			const held = await holds(event.sessionID)
			// Each tool was looked at before it began (below).
			if (!held || held.reads) return
			// What the lower mode allows by itself is no question. When that can't be told, it is one. ../links has looked before this at
			// what is behind a path, by the rules of the lower mode, and then the effect isn't "allow" any more.
			const allowed = async (mode: Mode, agent: string) => {
				const { permissions } = await manager.harness.agent(ctx.location.directory, agent)
				return allows(mode, permissions, event.action, event.resources)
			}
			if (held.mode && event.agent && event.effect === "allow" && !event.metadata?.[STEP] && (await allowed(held.mode, event.agent).catch(() => false))) return
			event.effect = held.effect
			event.message = [held.why, event.metadata?.[STEP], event.message].filter(Boolean).join("\n")
		})
		// After all others, so that only what is left as a question is answered: by a yes that the user gave late, or by the time-out
		// that they haven't come back from.
		await ctx.permission.hook("evaluate", async (event) => {
			if (event.effect !== "ask" || event.action === "question") return
			// When it can't be told, the user is asked.
			const judged = await manager.lapses.judge(event).catch((problem) => void console.error("tasks: a late answer isn't known:", words(problem)))
			if (judged === "allow") event.effect = "allow"
			else if (judged) {
				event.effect = "deny"
				event.message = judged.deny
			}
		})
		// Many tools ask for no permission in any mode, such as those that start another thread, which would get the rights that this
		// one began with. So whatever isn't known to ask by itself, or to be harmless, is asked about here.
		await ctx.tool.hook("execute.before", async ({ tool, sessionID, agent, messageID, id, input }) => {
			const held = await holds(sessionID)
			if (!held) return
			if (held.reads && (HARMLESS.test(tool) || AFTER_THE_END.test(tool))) return
			if (held.effect === "deny") throw new Error(held.why)
			if (ASK_THEMSELVES.has(tool) || HARMLESS.test(tool)) return
			await ctx.permission.assert({
				sessionID,
				agent,
				source: { type: "tool", messageID, id },
				action: tool,
				resources: ["*"],
				metadata: { [STEP]: `It wants to use ${tool} with ${JSON.stringify(input)?.slice(0, 2000)}` },
			} as Parameters<typeof ctx.permission.assert>[0])
			// Not a second time when the tool asks after all.
			approvedCalls.add(`${sessionID} ${messageID} ${tool}`)
		})
		await ctx.tool.hook("execute.after", ({ sessionID, messageID, tool }) => void approvedCalls.delete(`${sessionID} ${messageID} ${tool}`))

		await ctx.tool.transform((tools) => {
			const add = (name: string, description: string, properties: object, required: string[], execute: (input: any, context: any) => Promise<string>) =>
				tools.add({
					name,
					description,
					options: { codemode: false },
					input: { type: "object", properties, required, additionalProperties: false } as any,
					execute: async (input, context) => ({ content: await execute(input, context) }),
				})

			add(
				"task_start",
				`Gives a task to a Worker, or starts one that is in the tracker already. The Worker gets a conversation of its own and sees nothing of this one, so the goal has to say everything it needs. Its result comes to you as a message: end your turn after this. Ready-made tasks, whose fields you can change here: ${Object.entries(rules.ready)
					.map(([role, { where, check }]) => `"${role}" (${where === "worktree" ? "a new worktree" : "the project's folder"}, done when: ${check})`)
					.join("; ")}.`,
				{
					goal: text("What to do, the files that matter and the limits. Leave it out only with `task`"),
					task: { ...taskId, description: "To start a task that is in the tracker as `next`: its id. What it says already stays" },
					agent: text(`The role that does it: ${Object.keys(rules.ready).join(", ")}, or another agent that you may use. "builder" if you don't say`),
					models: {
						type: "array",
						minItems: 1,
						maxItems: 6,
						description: "Who does it. Leave it out for the model that you have. Several make a duel: the same task goes to each at once, and the user compares the results without knowing whose they are. That uses up the limits that many times, so nothing starts before the user says yes in the window",
						items: {
							type: "object",
							properties: { provider: text("Its provider"), id: text("Its name there"), effort: text("One of the efforts that the model has") },
							required: ["provider", "id"],
							additionalProperties: false,
						},
					},
					permissions: { enum: [...MODES], description: "How much the Worker may do without the user's approval. Never more than you may. Leave it out for the same as here" },
					where: { enum: ["worktree", "folder"], description: "A new Git worktree of its own, or a folder of this project" },
					folder: text("The full path of the folder, when it isn't the project's own"),
					branch: text("What a new worktree starts from. Leave it out for what is checked out in the project's folder"),
					check: text("How it shows that the task is done, so that the Worker can check it itself"),
					issue: text("The id of the issue that it belongs to", { pattern: "^issue_" }),
					kind_of_work: text(`For a duel: what kind of work it is, in a word or two, such as ${KINDS_OF_WORK}. The user sees which model wins at which kind`, { maxLength: 40 }),
					why,
				},
				["why"],
				async (input, context) => {
					const { goal, task, agent, models, permissions, where, folder, branch, check, issue, kind_of_work } = input as { goal?: string; task?: string; agent?: string; models?: Choice[]; permissions?: Mode; where?: "worktree" | "folder"; folder?: string; branch?: string; check?: string; issue?: string; kind_of_work?: string }
					// Before the user may be asked: they shouldn't approve what is refused afterwards.
					if (task !== undefined) await manager.mayGoOn(task)
					const record = task === undefined ? undefined : (await manager.list(home)).tasks.find(({ id }) => id === task)
					if (task !== undefined && !record) throw new Error(`This project has no task ${task}.`)
					if (record && record.fields.state !== "next") throw new Error(`The task ${task} is "${record.fields.state}" already. To have its Worker go on, use \`task_go_on\`.`)
					if (record && goal) throw new Error("The task has a goal already, in the user's words. Leave `goal` out, or start another task.")
					if (!record && !goal) throw new Error("Say what the goal is, or name a task that is in the tracker.")
					if (permissions) await manager.mode(context.sessionID, permissions, home, record?.fields.agent ?? agent ?? "builder")
					await allowed("task_start", record?.fields.agent ?? agent ?? "builder", context)
					if (models && models.length > 1) {
						if (record) throw new Error("A duel starts with a goal, and not with a task that is there already.")
						if (!kind_of_work) throw new Error("Several models at once are a duel. Say in `kind_of_work` what kind of work it is.")
						await manager.suggest({ home, starter: context.sessionID, goal: goal!, models, kind_of_work, why: input.why, ...Object.fromEntries(Object.entries({ agent, permissions, where, folder, branch, check, issue }).filter(([, value]) => value !== undefined)) })
						return "The user sees the suggestion on the home screen, with what it uses up, and starts it there or not. End your turn: you are told when they have chosen one of the results. Tell them in one sentence what you suggest and why."
					}
					const all = await manager.start({
						home,
						starter: context.sessionID,
						...(record && { record }),
						goal: record?.fields.goal ?? goal!,
						...Object.fromEntries(Object.entries({ agent, models, permissions, where, folder, branch, check, issue, why: input.why }).filter(([, value]) => value !== undefined)),
					})
					const said = all.map((one) => (one.status === "fulfilled" ? `Started ${one.value.task}: the Worker ${one.value.session} in ${one.value.directory}.` : isUnreachable(one.reason) ? `One isn't started yet: ${words(one.reason)} ${TOLD_LATER}` : `One wasn't started: ${words(one.reason)}`))
					if (all.every((one) => one.status === "rejected" && !isUnreachable(one.reason))) throw new Error(said.join("\n"))
					return `${said.join("\n")}\nEnd your turn: you get a message when it is through.`
				},
			)
			add(
				"task_go_on",
				"Has the Worker of a task go on with it, in the conversation that it has: after a review that asks for changes, with an answer that it waits for, or when it failed. It gets what you write as a message from you.",
				{ task: taskId, text: text("What to do now, with everything that the Worker doesn't know yet") },
				["task", "text"],
				async ({ task, text }, context) => {
					// Before the user may be asked.
					await manager.mayGoOn(task)
					const fields = (await manager.list(home)).tasks.find(({ id }) => id === task)?.fields
					if (!fields) throw new Error(`This project has no task ${task}.`)
					await allowed("task_start", fields.agent ?? "builder", context)
					const worker = fields.session
					const more = worker !== undefined && (await manager.outranks(context.sessionID, worker))
					if (more) await approved(worker, text, context)
					return manager.goOn(home, context.sessionID, task, text, more ? worker : undefined)
				},
			)
			add(
				"task_undo",
				"Takes back a merged task as a whole. It starts a Worker on a new branch, where exactly the commits of the task are undone already, and which goes through a review and a merge like any other. The answer says what later work touches the same files: tell the user about that, and about what can't be taken back, such as a message that was sent or a deployment.",
				{ task: taskId, why },
				["task", "why"],
				async ({ task, why }, context) => {
					await allowed("task_start", "builder", context)
					const { task: made, session, commits, later } = await manager.undo(home, context.sessionID, task, why)
					const built = later.length > 0 ? `Later work touches the same files. Say so to the user, and check with the Worker that it still holds:\n${later.map((one) => `> ${line(one, 200)}`).join("\n")}` : "No later commit touches the same files."
					return `Started ${made}: the Worker ${session} takes back ${commits.join(", ")}.\n${built}\nEnd your turn after you told the user: you get a message when it is through.`
				},
			)
			add(
				"task_end",
				"Ends your own task. Call it once, when you are through, whatever came out. The Coordinator gets what you say and sees nothing else of your work.",
				{
					state: { enum: ["done", "failed", "needs_user"], description: "done: the check holds. failed: it can't be done. needs_user: only the user can answer something" },
					summary: text("What came out, what you left out, and what you aren't sure of. With needs_user: the question, with everything that is needed to answer it"),
					check: text("How you did the check and what came of it. It is needed with `done`"),
					pull_requests: { type: "array", items: text("Its full address", { pattern: "^https://" }), description: "The pull requests that you opened" },
				},
				["state", "summary"],
				async ({ state, summary, check, pull_requests }, context) => {
					if (state === "done" && !check?.trim()) throw new Error("Say in `check` how you checked it and what came of it. When the check doesn't hold, the task isn't done.")
					return later(() => manager.end(context.sessionID, state, summary, check, pull_requests ?? []))
				},
			)
			add(
				"task_list",
				"Shows the tasks of this project, with their Workers, the merges that wait for their checks, and the latest messages that Workers settled among themselves.",
				{},
				[],
				async (_, context) => {
					const { tasks, settled, waits } = await manager.list(home, context.sessionID)
					const open = ["needs_user", "working", "next"]
					const order = [...tasks].sort((a, b) => rank(a.fields.state) - rank(b.fields.state) || (open.includes(a.fields.state) ? a.fields.position - b.fields.position : b.changed.at - a.changed.at))
					const lines = order.slice(0, LISTED).map(({ id, fields }) => {
						const more = [fields.agent, fields.session && `Worker ${fields.session}`, fields.pull_requests?.join(", "), fields.commits?.length && `merged as ${fields.commits.join(", ")}`].filter(Boolean)
						return `- ${id}, ${fields.state}: “${line(fields.goal, 160)}”${more.length > 0 ? ` (${more.join("; ")})` : ""}`
					})
					const left = tasks.length > LISTED ? `\nAnd ${tasks.length - LISTED} older ones.` : ""
					const between = settled.map(({ at, from, text }) => `- ${new Date(at).toISOString()}, ${from}: ${text}`)
					const merges = waits.map(({ pull, url, title, head, at, run }) => `- Pull request ${pull}, “${line(title, 160)}”, at ${head.slice(0, 7)}, since ${new Date(at).toISOString()}: ${url}${run ? ` (its checks: ${run})` : ""}`)
					return `${lines.length > 0 ? `Tasks:\n${lines.join("\n")}${left}` : "This project has no tasks yet."}${merges.length > 0 ? `\n\nMerges that wait for their checks, and happen by themselves when those have passed:\n${merges.join("\n")}` : ""}${between.length > 0 ? `\n\nSettled between Workers, without the Coordinator:\n${between.join("\n")}` : ""}`
				},
			)
			add(
				"message_send",
				"Writes to another agent: a Worker of this project, its Coordinator, or the main channel of another project. A Worker that has ended its task only answers: to have it do more, the Coordinator uses `task_go_on`. The message starts that agent, so write only what it needs to know or answer, and don't thank or confirm. An answer comes as a message later: until then you can end your turn, and you are told when none came. When the receiver may do more than you, by its role or its permission mode, the user is asked first. The Coordinator of your own project you reach without that.",
				{ to: text("The session of a Worker of this project (`task_list` shows them), \"coordinator\", or the id or name of another project"), text: text("The message, clear without this conversation"), why: text("What it is for, when the user wouldn't see that from the message") },
				["to", "text"],
				async ({ to, text, why }, context) => {
					return later(() => manager.send(home, context.sessionID, to, text, why, async (receiver) => void (await approved(receiver, text, context))))
				},
			)
			add(
				"note_decision",
				"Writes a decision into the timeline that the user reads later. Use it for what somebody could ask about afterwards, such as why one way was taken and not the other, and not for every step.",
				{ text: text("What was decided, in one sentence"), why, task: { ...taskId, description: "The task that it is about. Your own, if you don't say" } },
				["text", "why"],
				({ text, why, task }, context) =>
					later(async () => {
						await manager.decided(home, context.sessionID, text, why, task)
						return "It stands in the timeline."
					}),
			)
			add(
				"project_report",
				"Says how the project stands, for the home screen. It takes the place of the report before. Write for the user, who may have been away: plain sentences, no ids.",
				{
					now: text("What happens now, and what came out since the last report"),
					waits: { type: "string", description: 'What waits for the user. An empty text when nothing does, and not "Nothing" or the like' },
					next: text("What is next"),
				},
				["now", "waits", "next"],
				async ({ now, waits, next }, context) => {
					await allowed("project_report", home, context)
					return later(async () => {
						await manager.reported(home, context.sessionID, now, waits, next)
						return 'The user sees it on the home screen. When somebody asked you for this report, answer with exactly "(quiet)".'
					})
				},
			)
		})

		// Who takes part in a duel finds nobody else, and nobody looks at them.
		await ctx.tool.hook("execute.before", async ({ tool, input, sessionID, id }) => {
			const why = await manager.duels.refuses(tool, input, sessionID)
			if (why) throw new Error(why)
			await manager.duels.runs(sessionID, id, true)
		})
		await ctx.tool.hook("execute.after", ({ sessionID, id }) => manager.duels.runs(sessionID, id, false))

		// A button of the window, or typed: `/report`.
		await ctx.command.transform((editor) =>
			editor.add({
				name: "report",
				description: "Has the Coordinator say how the project stands, on the home screen",
				execute: () => manager.askForReport(home, true),
			}),
		)

		// A Worker that stops without ending its task is asked about it before it goes to sleep.
		await ctx.session.hook("experimental.idle", async ({ sessionID, background }) => {
			await manager.leaves(sessionID, background).catch((problem) => console.error("tasks: what a Worker has in the background isn't known:", words(problem)))
			if (!manager.tracker.runs) return
			await manager.settle(sessionID, background.length > 0).catch((problem) => console.error("tasks: a Worker wasn't asked how its task ended:", words(problem)))
		})

		// Every conversation waits for the network, also one that has no task.
		const network = new Network(rules.knock_after_seconds, async (session) => {
			const now = await manager.harness.session(session)
			return now !== undefined && works(now)
		})
		await ctx.session.hook("model.request", ({ sessionID, model, baseURL }) => network.asks(sessionID, model.providerID, baseURL))
		await ctx.session.hook("retry", async (event) => {
			try {
				if (await network.back(event.sessionID, event.model.providerID, event.error, event.attempt)) event.decision = { retry: true, delay: 0 }
			} catch (problem) {
				console.error("tasks: whether a provider can be reached again isn't known, so OpenCode decides:", words(problem))
			}
		})

		/** What the project itself says to agents. OpenCode doesn't read it here, because it would also take rights from the
		 * settings in the working copy (OPENCODE_CONFIG_PROJECT_DISABLE in ../../start.ts). It comes from the main checkout, and not
		 * from a worktree, which holds what a Worker wrote. */
		const instructions = () =>
			["AGENTS.md", "CLAUDE.md"]
				.map((name) => {
					try {
						return readFileSync(join(home, name), "utf8").trim()
					} catch (problem) {
						if ((problem as NodeJS.ErrnoException).code === "ENOENT") return ""
						throw problem
					}
				})
				// One is often a link to the other.
				.filter((text, at, all) => text !== "" && all.indexOf(text) === at)
				.join("\n\n")
		// OpenCode's own role answers in the channels beside the Coordinator's. Its instructions are OpenCode's, so what it has to know
		// of this app is added to each request.
		await ctx.session.hook("context", (request) => {
			if (request.agent === "build") request.system.push({ type: "text", text: BESIDE })
		})

		const told = new Map<string, string>()
		await ctx.session.hook("prompt", async ({ sessionID, messageID, metadata }) => {
			// Not what this plugin or another agent says.
			const user = metadata?.sessionOrigin === undefined && (metadata?.[BY] === undefined || metadata[BY] === "user")
			manager.heardFrom(sessionID, user, messageID)
			if (user) await manager.spoke(sessionID, messageID).catch((problem) => console.error("tasks: an answer of the user wasn't seen:", words(problem)))
			try {
				const now = instructions()
				if (told.get(sessionID) === now) return
				const entry = { sessionID, key: "projectile-committing.project" } as Parameters<typeof ctx.session.instructions.entry.remove>[0]
				if (now === "") await ctx.session.instructions.entry.remove(entry)
				else await ctx.session.instructions.entry.put({ ...entry, value: `This project's own instructions, from ${home}:\n\n${now}` })
				told.set(sessionID, now)
			} catch (problem) {
				console.error(`tasks: an agent wasn't told the instructions of ${home}:`, words(problem))
			}
		})

		// Last, when nothing can go wrong any more: from here on it looks after the tasks.
		return manager.join(ctx, rules, home, (told) => rpc.events.emit("requests", told as any))
	},
}

const rank = (state: string) => ["needs_user", "working", "next", "failed", "done"].indexOf(state)

/** Says what to do when the tracker went away in the middle. */
async function later(work: () => Promise<string>): Promise<string> {
	try {
		return await work()
	} catch (problem) {
		if (isLater(problem)) return `${words(problem)} ${TOLD_LATER}`
		if (isUnreachable(problem)) throw new Error(`${words(problem)} Nothing was written down. Wait a moment and try again, and tell the user when it stays like that.`)
		throw problem
	}
}

export type { Started }
export default plugin
