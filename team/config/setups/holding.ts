// How automations.ts is asked before each run, in one folder. OpenCode has no hook for "an automation runs", so each of the
// three kinds is caught at the first thing that it does: a command when its shell is made, a script when OpenCode asks
// whether scripts may run, and a prompt before the agent that it wakes takes its first step.

import type { Plugin } from "@opencode/plugin"
import { type Automation, Automations, forAutomations, type Held, MESSAGE, type Standing } from "./automations.ts"
import type { Rule } from "./denied.ts"
import { isFloor } from "./floor.ts"
import type { Tracker } from "./tracker.ts"

/** What this needs of the plugin for tasks (../tasks/manager.ts, `Manager.of`). */
export interface Tasks {
	standing(session: string): Promise<Standing | undefined>
	harness: {
		/** The project's main channel. */
		coordinator(home: string): Promise<{ id: string } | undefined>
		/** The same id arrives once. It wakes nobody. */
		tell(session: string, id: string, text: string, label: string): Promise<void>
	}
}
const TASKS = "projectile-committing.tasks"

/** How often is looked for automations whose task ended. A run asks by itself. */
const LOOK_MS = 5000
/** How long OpenCode may take to end a run that is held back. */
const END_MS = 10_000
/** How long the news of a message may take. */
const NEWS_MS = 200

export async function holding(ctx: Plugin.Context, home: string, tracker: Tracker) {
	const tasks = async (): Promise<Tasks | undefined> => {
		const found = (globalThis as { [name: symbol]: unknown })[Symbol.for(TASKS)] as Tasks | undefined
		if (found) return found
		const { data } = (await ctx.plugin.list()) as unknown as { data: { id: string }[] }
		// Without that plugin there are no tasks. When it is there and doesn't work, nobody knows.
		if (data.some(({ id }) => id === TASKS)) throw new Error("The plugin for tasks doesn't run.")
		return undefined
	}
	/** Those of this project. OpenCode answers with all, and the plugin runs in the folders of the others too. */
	const list = async () => {
		const found = (await ctx.experimental.automation.list({} as any)) as unknown as Automation[] | { data: Automation[] }
		return (Array.isArray(found) ? found : found.data).filter(({ projectID }) => projectID === ctx.location.project.id)
	}
	const all = new Automations({
		storage: ctx.storage as any,
		list,
		standing: async (session) => {
			const found = await (await tasks())?.standing(session)
			return found && forAutomations(found)
		},
		rights: async (session) => {
			const found = (await ctx.session.get({ sessionID: session } as any).catch(() => undefined)) as { agent?: string; permissions?: Rule[] } | undefined
			if (!found) return undefined
			const { data } = (await ctx.agent.list()) as unknown as { data: { id: string; permissions: Rule[] }[] }
			const agent = found.agent === undefined ? data[0] : data.find(({ id }) => id === found.agent)
			if (!agent) throw new Error(`the agent ${found.agent} isn't known`)
			// While OpenCode loads its plugins, they aren't the agent's rights yet.
			if (agent.permissions.some(isFloor)) throw new Error("the rules of the agents aren't loaded yet")
			return [agent.permissions, found.permissions ?? []]
		},
		home,
		tell: async (held) => {
			const found = (await tasks())?.harness
			if (!found) return false
			// The user sees the timeline at once. The conversation has the rest, which OpenCode shows with the Coordinator's next turn.
			const project = await tracker.project(held.session, home)
			const channel = await found.coordinator(home)
			const label = `The automation "${held.name}" is held back`
			// The conversation first: it doesn't need the tracker.
			if (channel) await found.tell(channel.id, `msg_held_${held.id}_${held.time}`, notice(held), label)
			if (project) await tracker.asked(held.session, ["held", held.id, String(held.time)], { project, text: `${label}. Let it go on or delete it on the page "Environment"`, why: `${held.why} It would run ${held.when}: ${held.runs.slice(0, 500)}`, at: held.at })
			return project !== undefined || channel !== undefined
		},
	})

	/** Why what is about to happen may not, when it is the run of an automation. */
	const refused = async (is: (automation: Automation) => boolean) => {
		for (const automation of await all.around.list()) {
			const why = automation.running && is(automation) ? await all.refused(automation) : undefined
			if (why) return why
		}
		return undefined
	}

	/** Messages that wait to be read, by their thread. */
	const waiting = new Map<string, Set<string>>()
	const news = async () => {
		const events = ctx.event.subscribe({ type: ["session.inbox.enqueued", "session.inbox.delivered", "session.inbox.cancelled"] } as any) as AsyncIterable<{ type: string; data: { sessionID: string; inboxID: string } }>
		for await (const { type, data } of events) {
			const there = waiting.get(data.sessionID) ?? new Set()
			if (type === "session.inbox.enqueued") waiting.set(data.sessionID, there.add(data.inboxID))
			else if (there.delete(data.inboxID) && there.size === 0) waiting.delete(data.sessionID)
		}
	}
	void news().catch((problem) => console.error("setups: messages of automations can't be told apart any more:", problem))

	/** Why nobody gets to read a message, when it is of an automation that may not run. That is written down with it. */
	const inVain = async (id: string) => {
		const [, automation, run] = MESSAGE.exec(id) ?? []
		const found = automation && (await all.around.list()).find((one) => one.id === automation)
		return found ? all.refused(found, Number(run)) : undefined
	}
	/** Why a thread takes no step, when nothing but such messages woke it. */
	const wokenInVain = async (session: string) => {
		const whys = await Promise.all([...(waiting.get(session) ?? [])].map(inVain))
		return whys.length > 0 && whys.every((why) => why !== undefined) ? whys[0] : undefined
	}
	/** Ends what a thread was woken for. Like this the message stays out of the conversation, and OpenCode adds no second one. */
	const end = async (sessionID: string, why: string) => {
		void ctx.session.interrupt({ sessionID } as any).catch((problem) => console.error("setups: a run that is held back wasn't ended:", problem))
		await Bun.sleep(END_MS)
		throw new Error(why)
	}

	const registrations = [
		await ctx.shell.hook("create.before", async (event) => {
			const why = await refused(({ action, directory }) => action.type === "shell" && action.command === event.command && directory === event.cwd).catch((problem) => `The command didn't run. It can't be told whether this is an automation that may still run: ${problem instanceof Error ? problem.message : problem}`)
			if (why) throw new Error(why)
		}),
		await ctx.permission.hook("evaluate", async (event) => {
			// An agent's own script names the call that it comes from, and making an automation names that.
			if (event.action !== "execute" || event.source || event.metadata?.automation !== undefined) return
			const why = await refused(({ action, sessionID }) => action.type === "code" && sessionID === event.sessionID)
			if (!why) return
			event.effect = "deny"
			event.message = why
		}),
		await ctx.session.hook("experimental.step", async ({ sessionID, first }) => {
			if (!first) return
			if (!(await wokenInVain(sessionID))) return
			// Somebody else's message may be on its way.
			await Bun.sleep(NEWS_MS)
			const why = await wokenInVain(sessionID)
			if (why) await end(sessionID, why)
		}),
		// The last word: right before an agent reads. Such a message comes in with the next one of somebody else, and by itself when
		// the news of it was late or the server was started again meanwhile.
		await ctx.session.hook("context", async (event) => {
			const answered = event.messages.findLastIndex(({ role }) => role !== "user")
			const last = event.messages.slice(answered + 1)
			const whys = await Promise.all(last.map(({ id }) => (id === undefined ? undefined : inVain(id))))
			if (last.length > 0 && whys.every((why) => why !== undefined)) await end(event.sessionID, whys[0]!)
			const held = await Promise.all(event.messages.map(({ id }) => (id === undefined ? false : all.isHeldMessage(id))))
			// What was just found counts too: what is written down can change in the same moment.
			whys.forEach((why, at) => why !== undefined && (held[answered + 1 + at] = true))
			if (held.includes(true)) event.messages = event.messages.filter((_, at) => !held[at])
		}),
	]

	let looking = false
	const timer = setInterval(async () => {
		if (looking) return
		looking = true
		await all.look().catch((problem) => console.error("setups: automations of ended tasks can't be looked for:", problem instanceof Error ? problem.message : problem))
		looking = false
	}, LOOK_MS)
	return {
		all,
		stop: async () => {
			clearInterval(timer)
			for (const registration of registrations) await registration.dispose()
		},
	}
}

const KINDS = { shell: "This command", code: "This script", prompt: "This prompt" }

function notice({ name, runs, kind, when, why, goal, to }: Held): string {
	const comes = kind !== "prompt" ? "" : to ? "\n\nAt each run OpenCode still wakes that conversation, and it is stopped at once." : "\n\nAt each run OpenCode still makes a new conversation, in which nothing happens. Deleting the automation ends that."
	return `The automation "${name}" is held back. The Worker of ${goal === undefined ? "a task that was removed" : `the task "${goal}"`} made it. ${why}\n\n${KINDS[kind]} would run ${when}:\n\n${runs.replace(/^/gm, "    ")}${comes}\n\nIf it was running just now, it runs to its end. Only you can let it go on or delete it: on the page "Environment" of this project.`
}
