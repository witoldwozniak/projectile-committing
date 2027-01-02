// The OpenCode plugin behind "What agents have to work with" (docs/plan.md): it holds agents to how far they may go with
// each tool, gives their commands the project's variables and secrets, runs the project's commands, and tells agents
// what they have. The window writes the setup (setup.ts) and asks the plugin what is there over the RPC below.

import { existsSync, realpathSync, statSync } from "node:fs"
import { join, resolve } from "node:path"
import type { Plugin } from "@opencode/plugin"
import { withoutFront } from "../../front/front.ts"
import type { Automation } from "./automations.ts"
import { brief, rules } from "./brief.ts"
import { commandsOf, type ProjectCommand, wordsOf } from "./commands.ts"
import { denied, deniedInside, type Rule } from "./denied.ts"
import { Direnv, type Envrc, shown } from "./direnv.ts"
import { Floor } from "./floor.ts"
import { Forms } from "./forms.ts"
import { changes, isKept, names, PERHAPS, WHY, writesGuarded } from "./guard.ts"
import { holding } from "./holding.ts"
import { judge, reaches } from "./judge.ts"
import { kept as setupThatCounts } from "./kept.ts"
import { tryKey } from "./keys.ts"
import { folderOf, type Where } from "./looking.ts"
import { loses } from "./made.ts"
import { references } from "./opens.ts"
import { close, forCommands, gitHub, hold, inPlace, serverOnly, takeGitHub, values } from "./ours.ts"
import { patience } from "./patience.ts"
import { Pauses } from "./pauses.ts"
import { explain } from "./refusal.ts"
import { type Env, hidden, hiddenIn, run } from "./run.ts"
import { own as ownPass, Secrets } from "./secrets.ts"
import { Problem } from "./setup.ts"
import { Settings } from "./settings.ts"
import { first, kept, shells as sharedShells } from "./shells.ts"
import { refusing, stopping } from "./shims.ts"
import { look, type Tool } from "./tools.ts"
import { repository } from "./repository.ts"
import { NotWithin, within } from "./within.ts"
import { refused, type Thread } from "./threads.ts"
import { gitHubIn, notYet, type Stands, tokens, type Which } from "./tokens.ts"
import { Tracker } from "./tracker.ts"
import { worktrees } from "./worktree.ts"

// Before all else, because any program of the user could read the server's password until then.
const closed = close()
if (!closed && process.platform === "linux") console.error("setups: the server can't be closed to other programs of this user, so they can read its password and the team's sign-ins")
// Here and not in `setup`: OpenCode starts MCP servers and other programs as soon as the plugins are loaded.
hold()

const ID = "projectile-committing.setups"

/** The version of what the window can ask and rely on. It grows when that changes. */
const VERSION = 1

/** One that is shorter than this is no real sign-in, and hiding it would tear holes into every text. */
const SHORTEST = 8
/** How long a call waits for the plugin to start. */
const START_MS = 20_000
/** After a start that failed, the next call tries again, but not more often than this. */
const AGAIN_MS = 3000
/** Said when an agent is about to change what it is held to. */
const GUARDED = "This writes to `.git`, or to what tells agents how to work here (`.opencode`, `.claude`, `.agents`, `opencode.json`). Programs run or follow what is there without a question, so it is asked for each time."
const SETTINGS = "This changes OpenCode's settings or a plugin, which say what agents may do. It is always asked for."
/** How long what was found out about the tools counts, for what agents are told. The page always asks again. */
const TOOLS_MS = 5 * 60_000
/** How often the plugin looks whether the setup or the `justfile` changed. */
const CHANGED_MS = 1000
/** How much of a command's output comes into the conversation. */
const SHOWN = 16_000

/** What was registered with OpenCode, and can be taken back. */
type Registration = Awaited<ReturnType<Plugin.Context["tool"]["transform"]>>

const answer = { type: "object" } as const
const text = { type: "string" } as const
const maybe = { anyOf: [text, { type: "null" }] } as const
/** Only the window can call these: they need the server's password. */
const RPC = {
	id: ID,
	methods: {
		let_go: { input: { type: "object", properties: { id: text, runs: text, to: maybe, when: text, why: text, mark: maybe }, required: ["id", "runs", "to", "when", "why", "mark"], additionalProperties: false }, output: answer, errors: { refused: answer } },
		delete_automation: { input: { type: "object", properties: { id: text }, required: ["id"], additionalProperties: false }, output: answer, errors: { refused: answer } },
		take_sign_in: { input: { type: "object", properties: { token: text, agents: text, team: { type: "boolean" } }, required: ["token"], additionalProperties: false }, output: answer, errors: { refused: answer } },
		take_github_token: { input: { type: "object", properties: { token: text, team: { type: "boolean" } }, required: ["token"], additionalProperties: false }, output: answer, errors: { refused: answer } },
		/** Where a token is that the team looks for (tokens.ts). None is in it, and the answer says nothing. */
		expect_token: { input: { type: "object", properties: { which: { enum: ["github", "pass"] }, stands: { enum: ["comes", "silent", "none"] } }, required: ["which", "stands"], additionalProperties: false }, output: answer },
		/** Where Proton Pass keeps the agents' token, and where all secrets are that it has to open, as the setup that counts has both. */
		token_place: { input: { type: "object", properties: {}, additionalProperties: false }, output: { type: "object", properties: { place: text, secrets: { type: "array", items: text } }, required: ["place", "secrets"], additionalProperties: false }, errors: { refused: answer } },
		try_key: { input: { type: "object", properties: { service: text, key: text }, required: ["service", "key"], additionalProperties: false }, output: answer },
		check_sign_in: { input: { type: "object", properties: {}, additionalProperties: false }, output: answer, errors: { refused: answer } },
		repository: { input: { type: "object", properties: {}, additionalProperties: false }, output: { type: "object", properties: { state: text, says: maybe }, required: ["state", "says"], additionalProperties: false } },
		within: { input: { type: "object", properties: { path: text, whole: { type: "boolean" } }, required: ["path", "whole"], additionalProperties: false }, output: { type: "object", properties: { changed: { type: "integer" }, files: { type: "array", items: answer } }, required: ["changed"], additionalProperties: false }, errors: { refused: answer } },
		take_setups: { input: { type: "object", properties: { before: answer, setups: answer }, required: ["before", "setups"], additionalProperties: false }, output: answer, errors: { refused: answer } },
		leave_setups: { input: { type: "object", properties: {}, additionalProperties: false }, output: answer, errors: { refused: answer } },
		allow_envrc: { input: { type: "object", properties: { file: text, mark: text }, required: ["file", "mark"], additionalProperties: false }, output: answer, errors: { refused: answer } },
		look: { input: { type: "object", properties: {}, additionalProperties: false }, output: answer, errors: { refused: answer } },
		version: { input: { type: "object", properties: {}, additionalProperties: false }, output: answer } },
	events: {},
} as const

const listed = (answer: unknown) => (answer as { data: unknown[] }).data

const plugin: Plugin.Plugin = {
	id: ID,
	async setup(ctx) {
		const directory = ctx.location.directory
		/** The project's main checkout: the setup is kept under it, also for the worktrees. */
		const home = ctx.location.project.canonical === "/" ? directory : ctx.location.project.canonical
		const file = setupThatCounts()
		const secrets = new Secrets(undefined, undefined, () => file.setups().agents_token)
		const direnv = new Direnv((envrc, content) => file.allows(envrc, content))
		const shells = sharedShells()
		const tracker = new Tracker()
		const settings = new Settings(ctx.storage, directory)

		// First of all, so that no folder is ever without a limit: until the rest is there, nothing is allowed. A start that
		// fails isn't passed on, because OpenCode would take this away with the rest.
		/** What a tool meets before it runs, whether it asks for something or not. */
		let before: Parameters<typeof ctx.tool.hook<"execute.before">>[1] | undefined
		let decide: Parameters<typeof ctx.permission.hook<"evaluate">>[1] | undefined
		let failed: string | undefined
		let starting: Promise<void> | undefined
		let tried = 0
		/** Two starts at once would register everything twice. */
		let trying = false
		const started = async () => {
			if (failed && !trying && Date.now() - tried >= AGAIN_MS) void attempt()
			await Promise.race([starting, Bun.sleep(START_MS)])
			return failed ?? "it hasn't started yet. Try again"
		}
		const nothing = (why: string | undefined) => `What agents may do in this folder can't be told, so nothing is allowed: ${why}. Tell the user. The next call tries again by itself.`
		await ctx.permission.hook("evaluate", async (event) => {
			const why = decide ? undefined : await started()
			if (decide) return decide(event)
			event.effect = "deny"
			event.message = nothing(why)
		})
		/** Some tools ask for no permission, so each one is stopped here too. OpenCode asks only the hooks that were there when the call
		 * began, so this one stays, and the start says what it does. */
		let gate: Promise<unknown> | undefined
		const floor = new Floor(ctx)
		const gated = () => (gate ??= (async () => {
			await ctx.tool.hook("execute.before", async (event) => {
				const why = before ? undefined : await started()
				if (!before) throw new Error(nothing(why))
				const held = await floor.holds()
				if (held) throw new Error(nothing(held))
				return before(event)
			})
			// From here on these two decide, and the rule from outside can go. When that fails, the next call tries it again and says why.
			void floor.lift().catch((problem) => console.error("setups: the rule from outside still holds in this folder:", problem))
		})().catch((problem) => {
			gate = undefined
			throw problem
		}))
		// When this fails, the start below tries it again, and says why.
		await Promise.race([gated().catch(() => {}), Bun.sleep(START_MS)])
		let prepare: Parameters<typeof ctx.shell.hook<"create.before">>[1] | undefined
		await ctx.shell.hook("create.before", (event) => {
			for (const name of serverOnly()) delete event.env[name]
			return prepare?.(event)
		})
		// Also before the rest, so that no automation runs that isn't asked about.
		const { all: automations, stop: letAll } = await holding(ctx, home, tracker)
		let answers: { look(): Promise<object> } | undefined
		await ctx.rpc.register(RPC, {
			let_go: async (input, { error }) => {
				const { id, runs, to, when, why: held, mark } = input as unknown as { id: string; runs: string; to: string | null; when: string; why: string; mark: string | null }
				const why = await automations.letGo(id, { runs, to: to ?? undefined, when, why: held, mark: mark ?? undefined })
				if (why) throw error("refused", why, {})
				return {}
			},
			delete_automation: async (input, { error }) => {
				const { id } = input as unknown as { id: string }
				// Only one that is held back: the others aren't this page's.
				if (!(await automations.held(home)).some((held) => held.id === id)) throw error("refused", "This automation isn't there any more, or it goes on already.", {})
				await ctx.experimental.automation.delete({ automationID: id } as any)
				await automations.look()
				return {}
			},
			take_sign_in: async (input, { error }) => {
				const { token, agents, team } = input as unknown as { token: string; agents?: string; team?: boolean }
				try {
					secrets.take(token, agents)
					tokens().came("pass", team)
				} catch (problem) {
					throw problem instanceof Problem ? error("refused", problem.message, {}) : problem
				}
				return {}
			},
			take_github_token: async (input, { error }) => {
				try {
					const { token, team } = input as unknown as { token: string; team?: boolean }
					takeGitHub(token)
					tokens().came("github", team)
				} catch (problem) {
					throw problem instanceof Problem ? error("refused", problem.message, {}) : problem
				}
				return {}
			},
			take_setups: async (input, { error }) => {
				try {
					const { before, setups } = input as unknown as { before: unknown; setups: unknown }
					await file.take(ctx.storage, before, setups)
				} catch (problem) {
					throw problem instanceof Problem ? error("refused", problem.message, {}) : problem
				}
				return {}
			},
			leave_setups: async () => {
				await file.leave(ctx.storage)
				return {}
			},
			allow_envrc: async (input, { error }) => {
				try {
					const { file: envrc, mark } = input as unknown as { file: string; mark: string }
					await direnv.allow(directory, envrc, mark, process.env)
					await file.allow(ctx.storage, envrc, mark)
				} catch (problem) {
					throw problem instanceof Problem ? error("refused", problem.message, {}) : problem
				}
				return {}
			},
			expect_token: async (input) => {
				const { which, stands } = input as unknown as { which: Which; stands: Stands }
				tokens().set(which, stands)
				return {}
			},
			token_place: async (_, { error }) => {
				try {
					// It may be asked for before this folder has started.
					await file.begin(ctx.storage)
					const setups = file.setups()
					return { place: setups.agents_token, secrets: references(setups) }
				} catch (problem) {
					throw problem instanceof Problem ? error("refused", problem.message, {}) : problem
				}
			},
			try_key: async (input) => {
				const { service, key } = input as unknown as { service: string; key: string }
				return (await tryKey(service, key)) as any
			},
			check_sign_in: async (_, { error }) => {
				try {
					const found = await secrets.check()
					tokens().came("pass")
					return found as any
				} catch (problem) {
					throw problem instanceof Problem ? error("refused", hidden(problem.message, hiding()), {}) : problem
				}
			},
			repository: async () => (await repository(directory, process.env)) as any,
			within: async (input, { error }) => {
				const { path, whole } = input as { path: string; whole: boolean }
				try {
					return (await within(directory, path, whole, process.env)) as any
				} catch (problem) {
					throw problem instanceof NotWithin ? error("refused", hidden(problem.message, hiding()), {}) : problem
				}
			},
			version: async () => ({ version: VERSION, closed, github: gitHub() !== undefined, agents: secrets.told, team: tokens().team }) as any,
			look: async (_, { error }) => {
				const refused = (why: string) => error("refused", hidden(why, hiding()), {})
				const why = answers ? undefined : await started()
				if (!answers) throw refused(`The limits of the page "Environment" can't be read, so agents may do nothing in this folder: ${why}. Open this page again once that is put right.`)
				try {
					return (await answers.look()) as any
				} catch (problem) {
					throw problem instanceof Problem ? refused(problem.message) : problem
				}
			},
		})
		/** Everything that no output may show: the project's secrets, and the sign-ins of the server and the tracker. */
		const hiding = () => [...secrets.values, ...values().map((value) => value.replace(/^PROTON_PASS_PERSONAL_ACCESS_TOKEN=/, "")), ...tracker.tokens()].filter((value) => value.length >= SHORTEST || secrets.values.includes(value))

		/** `still` fails once this start took too long and isn't the one that counts any more. */
		const start = async (keep: (registration: Registration) => void, still: () => void) => {
			await gated()
			await settings.remember()
			await file.begin(ctx.storage)

			/** Why an agent may not reach another thread with one of OpenCode's own tools (threads.ts). */
			const outOfReach = async ({ tool, input, sessionID, agent }: { tool: string; input: unknown; sessionID: string; agent: string }) => {
				const thread = async (id: string) => (await ctx.session.get({ sessionID: id } as Parameters<typeof ctx.session.get>[0])) as unknown as Thread
				const { projectID, ...caller } = await thread(sessionID)
				const trees = (await ctx.worktree.list({ projectID } as Parameters<typeof ctx.worktree.list>[0])) as unknown as { directory: string }[]
				return refused(tool, input, {
					caller: { ...caller, projectID, agent },
					thread,
					agents: listed(await ctx.agent.list()) as { id: string; permissions: Rule[] }[],
					folders: [directory, home, ...trees.map((tree) => tree.directory)],
					made: async (automation) => (await ctx.storage.get(`automation:${automation}`)) as string | undefined,
				})
			}

			/** What a command in `cwd` gets, on top of `base`, and which of it are secrets. */
			const environment = async (cwd: string, base: Env, withhold = false): Promise<{ env: Env; secret: string[]; envrc: Envrc }> => {
				const { all, own, general } = file.of(home)
				const env: Env = { ...base, ...forCommands() }
				for (const name of serverOnly()) delete env[name]
				const reading = withhold ? Object.fromEntries(Object.keys(all.secrets).map((name) => [name, undefined])) : secrets.read(all.secrets)
				const [envrc, values] = await Promise.all([direnv.read(cwd, env), reading])
				const loaded = envrc.state === "loaded" ? envrc.variables : {}
				// The nearer to the project, the later: the general lines, its `.envrc`, its own lines.
				Object.assign(env, general.variables)
				for (const [name, value] of Object.entries(loaded)) env[name] = value ?? undefined
				Object.assign(env, own.variables)
				const secret = Object.keys(values).filter((name) => name in own.secrets || !(name in loaded))
				for (const name of secret) env[name] = values[name]
				Object.assign(env, ownPass())
				const never = [...reaches(all.tools)].filter(([, reach]) => reach === "never").map(([tool]) => tool)
				const path = withoutFront(env.PATH ?? "")
				env.PATH = `${refusing(shells, never, path)}:${path}`
				return { env, secret, envrc }
			}

			/** Waits for the agents' sign-in when the project has secrets that can't be read without it, and says where it is then. */
			const signInFor = async (signal?: AbortSignal): Promise<Stands> => {
				const { secrets: needed } = file.of(home).all
				if (Object.keys(needed).length === 0 || !tokens().expected("pass")) return "there"
				// Agents may still be signed in at Proton Pass from an earlier start.
				if (await secrets.read(needed).then(() => true, () => false)) return "there"
				return tokens().settled("pass", signal)
			}

			const inShell = async (command: string, cwd: string, words: string[] = [], signal?: AbortSignal) => {
				await signInFor(signal)
				signal?.throwIfAborted()
				// When it still isn't there, this says so.
				const { env } = await environment(cwd, process.env)
				return run(["bash", "-c", command, "bash", ...words], { cwd, env, signal, hide: hiding() })
			}

			/** Waits for a token that is on its way when a command needs it, and refuses the command when it still isn't there then. The
			 * agent goes on with something else, and hears when it comes. */
			const waitForTokens = async (sessionID: string, command: string) => {
				const sendAway = async (which: Which) => {
					await tokens().sentAway(sessionID, which).catch((problem) => console.error("setups: an agent won't hear by itself that a token came:", problem instanceof Error ? problem.message : problem))
					throw new Problem(notYet(which))
				}
				if (["comes", "silent"].includes(await signInFor())) await sendAway("pass")
				if (!tokens().expected("github")) return
				const asks = gitHubIn(command)
				if (!asks) return
				const stands = await tokens().settled("github")
				if (asks === "needs" && stands !== "there" && stands !== "none") await sendAway("github")
			}

			// How far agents may go

			/** The commands of agents as they were written, by their thread and call: a permission is asked for in parts. Some
			 * providers count their calls from the beginning in each thread. */
			const written = new Map<string, { command: string; where: Where }>()
			const callOf = ({ sessionID, id }: { sessionID: string; id: string }) => `${sessionID} ${id}`
			/** Commands that OpenCode is going to start: the calls that want one, and what ends each shell that was made for it.
			 * OpenCode doesn't say for which call it makes a shell, and two agents can want the same command at the same moment. */
			const wanted = new Map<string, { calls: Set<string>; ends: ((well: boolean) => void)[]; well: boolean }>()
			const over = (id: string, command: string, well: boolean) => {
				const want = wanted.get(command)
				if (!want?.calls.delete(id)) return
				// One that ended well may still be starting its command in the background, whatever became of the others.
				want.well ||= well
				if (want.calls.size > 0) return
				wanted.delete(command)
				for (const end of want.ends) end(want.well)
			}
			const beginning: NonNullable<typeof before> = async (event) => {
				if (/^(opencode_session|automation)_/.test(event.tool)) {
					const why = await outOfReach(event).catch((problem) => `What that thread may do can't be told: ${problem instanceof Error ? problem.message : problem}`)
					if (why) throw new Error(why)
				}
				if (event.tool !== "shell") return
				const { command, workdir } = event.input as { command?: unknown; workdir?: unknown }
				if (typeof command === "string") {
					written.set(callOf(event), { command, where: { directory, ...(typeof workdir === "string" && { workdir }) } })
					const want = wanted.get(command) ?? { calls: new Set(), ends: [], well: false }
					wanted.set(command, want)
					want.calls.add(callOf(event))
				}
				// Said here, because the call can only be refused here. A command never runs without what it should have.
				try {
					await waitForTokens(event.sessionID, typeof command === "string" ? command : "")
					await environment(directory, process.env)
				} catch (problem) {
					written.delete(callOf(event))
					if (typeof command === "string") over(callOf(event), command, false)
					throw problem instanceof Problem ? new Error(`The command didn't run. ${problem.message} Tell the user.`) : problem
				}
			}
			keep(await ctx.tool.hook("execute.after", async (event) => {
				// Also when the user refused it, or its session is gone.
				const command = written.get(callOf(event))?.command
				if (command !== undefined) over(callOf(event), command, event.status === "completed")
				written.delete(callOf(event))
				if (event.tool === "opencode_session_create" && event.status === "completed") {
					const { sessionID } = ((event.result as { output?: unknown }).output ?? {}) as { sessionID?: unknown }
					if (typeof sessionID === "string") await automations.started(sessionID, event.sessionID)
				}
				if (event.tool === "automation_create" && event.status === "completed") {
					const { id } = ((event.result as { output?: unknown }).output ?? {}) as { id?: unknown }
					if (typeof id === "string") {
						await ctx.storage.set(`automation:${id}`, event.sessionID)
						await automations.made(id, event.sessionID)
					}
				}
				shells.takeBack(event.status === "completed" ? JSON.stringify(event.result) : event.error.message)
				// A command may have written a secret to a file, which another tool then reads.
				const hide = new Forms(hiding())
				if (event.status === "completed") event.result = hiddenIn(event.result, hide)
				else {
					explain(event.error, event.tool, (text) => hidden(text, hide))
					event.error = hiddenIn(event.error, hide)
				}
			}))
			/** The rules of the agent that acts, with those of the settings and without the session's. */
			const actor = async (sessionID: string, agent: string | undefined): Promise<{ id: string; rules: readonly Rule[] }> => {
				const id = agent ?? ((await ctx.session.get({ sessionID } as Parameters<typeof ctx.session.get>[0])) as { agent?: string }).agent
				const agents = listed(await ctx.agent.list()) as { id: string; permissions: Rule[] }[]
				// The first one is the one that OpenCode takes when none is named.
				const found = id === undefined ? agents[0] : agents.find((one) => one.id === id)
				if (!Array.isArray(found?.permissions)) throw new Error(`the agent ${id ?? "of this thread"} isn't known`)
				return { id: found.id, rules: found.permissions }
			}
			const deciding: typeof decide = async (event) => {
				const refuse = (why: string) => {
					event.effect = "deny"
					event.message = why
				}
				/** A command that OpenCode runs later on its own, each time that something happens. It is only asked for once. */
				const automation = event.action === "shell" && event.metadata?.automation !== undefined && typeof event.metadata.command === "string" ? event.metadata.command : undefined
				const call = automation === undefined && event.source ? written.get(callOf({ sessionID: event.sessionID, id: event.source.id })) : undefined
				const whole = automation ?? call?.command
				/** The folders that a path in the command can be meant from. */
				const places = [...new Set([directory, ...(call ? [folderOf(call.where)] : [])])]
				/** What the rules of the agent leave to the user. */
				let ask: string | undefined
				try {
					const opaque = event.action === "shell" && typeof event.metadata?.reason === "string"
					await settings.remember()
					const { id, rules } = await actor(event.sessionID, event.agent)
					const asked = { action: event.action, resources: event.resources, opaque }
					const why = denied(rules, asked) ?? (await settings.denied(id, rules, asked, event.action === "shell" ? (whole ?? event.resources.join("\n")) : undefined, call?.where))
					if (why) return refuse(why)
					for (const command of event.action === "shell" ? [...event.resources, ...(whole ? [whole] : [])] : []) {
						const inside = deniedInside(rules, command)
						if (inside?.effect === "deny") return refuse(inside.why)
						ask ??= inside?.why
					}
				} catch (problem) {
					return refuse(`What the settings and the agent's rules deny can't be read, so nothing is allowed: ${problem instanceof Error ? problem.message : problem}`)
				}
				if (event.action === "grep" || event.action === "glob") {
					const path = typeof event.metadata?.path === "string" ? event.metadata.path : "."
					// A search reads what is in the files below, a list of names doesn't.
					if (isKept(path, directory, event.action === "grep") || (event.action === "glob" && event.resources.some((pattern) => isKept(pattern, resolve(directory, path))))) refuse(WHY)
					return
				}
				if (event.action === "edit" || event.action === "external_directory" || event.action === "read") {
					const paths = event.resources.map((path) => path.replace(/^local:/, ""))
					if (paths.some((path) => isKept(path, directory))) return refuse(WHY)
					if (event.action === "edit" && paths.some((path) => settings.isOne(resolve(directory, path)))) {
						event.effect = "ask"
						event.message = SETTINGS
					}
					return
				}
				if (event.action !== "shell") return
				const commands = [...event.resources, ...(whole ? [whole] : [])]
				try {
					const touched = commands.flatMap((command) => places.map((place) => names(command, place)))
					if (touched.includes("deny")) return refuse(WHY)
					if (touched.includes("ask")) ask = PERHAPS
					const own = settings.own()
					if (commands.some((command) => places.some((place) => changes(command, place, own)))) ask = SETTINGS
					else if (commands.some((command) => places.some((place) => writesGuarded(command, place, home)))) ask = GUARDED
					if (automation !== undefined) {
						const names = Object.keys(file.of(home).all.secrets).filter((name) => new RegExp(`\\b${name}\\b`).test(automation))
						if (names.length > 0) return refuse(`This automation would run without ${names.join(" and ")}: an automation's command gets no secrets, because its output can't be kept clean of them. Run it with the shell tool instead.`)
					}
					const reason = event.metadata?.reason
					const { effect, why } = judge({ parts: event.resources, whole, tools: reaches(file.of(home).all.tools), real: realProgram, where: call?.where, ...(typeof reason === "string" && { opaque: reason }) })
					ask ??= commands.flatMap((command) => places.map((place) => loses(command, place))).find(Boolean)
					if (!effect && !ask) return
					event.effect = effect ?? "ask"
					event.message = why ?? ask
				} catch (problem) {
					// Whatever went wrong, nobody knows how far the agent may go.
					if (problem instanceof Problem) return refuse(problem.message)
					event.effect = "ask"
					event.message = `How far agents may go with this command can't be told: ${problem}`
				}
			}
			const realProgram = (program: string) => {
				const path = Bun.which(program, { PATH: process.env.PATH ?? "", cwd: directory })
				return path ? realpathSync(path) : undefined
			}

			// Variables and secrets

			still()
			prepare = async (event) => {
				const base = { ...event.env }
				const want = wanted.get(event.command)
				let shell: () => string
				let found: Awaited<ReturnType<typeof environment>>
				try {
					found = await environment(event.cwd, base)
					const given = Object.fromEntries(found.secret.map((name) => [name, found.env[name]!]))
					// Nobody could rename them for this one (below). It isn't an agent's as far as is known, so it gets nothing of ours.
					const loads = want ? [] : first(found.env, base)
					const names = found.secret.join(" and ")
					shell = () => {
						if (loads.length > 0) return names ? stopping(shells, event.shell, `The command didn't run. This project sets ${loads.join(" and ")}, so a command that you type gets no secrets, and it would run without ${names}. An agent can run it, or you in a terminal.`) : event.shell
						const { path, ended } = shells.announce(event.shell, { command: event.command, cwd: event.cwd, waits: want !== undefined }, { secrets: given, hide: hiding() })
						want?.ends.push(ended)
						return path
					}
				} catch (problem) {
					if (!(problem instanceof Problem)) throw problem
					// A secret that can't be read. Anything else goes wrong here again.
					found = await environment(event.cwd, base, true)
					shell = () => stopping(shells, event.shell, `The command didn't run. ${problem.message}`)
				}
				// The secrets come with our shell. OpenCode takes that for agents and for the user's `!`, and puts an
				// automation's own back, so that one can't ask for them either. There the variables aren't set: a script would send whatever stood in them as its token.
				for (const name of found.secret) delete found.env[name]
				// The shell tool sets it after this. Anything else has none, also when the server was started by an agent.
				delete found.env.OPENCODE_SESSION_ID
				// Only for an agent's: an automation runs in a shell of its own, which gives no variable its name back, and here it
				// can't be told from a command that the user runs.
				if (want) found.env = kept(found.env)
				for (const name of Object.keys(event.env)) if (!(name in found.env)) delete event.env[name]
				Object.assign(event.env, found.env)
				event.shell = shell()
			}

			// The project's own commands

			let commands: ProjectCommand[] = []
			let commandProblem: string | undefined
			const readCommands = async () => {
				try {
					commands = await commandsOf(directory, file.of(home).all, process.env)
					commandProblem = undefined
				} catch (problem) {
					commands = []
					commandProblem = problem instanceof Problem ? problem.message : `The project's commands can't be read: ${problem}`
				}
			}
			await readCommands()
			keep(await ctx.command.transform((editor) => {
				for (const command of commands)
					editor.add({
						name: command.name,
						description: command.about,
						execute: async ({ sessionID, prompt }) => {
							const words = wordsOf(prompt.text)
							const line = [`/${command.name}`, ...words].join(" ")
							const ran = await inShell(command.run, directory, words)
							const how = ran.exit === 0 ? "It worked." : ran.exit === undefined ? "It was stopped." : `It failed with ${ran.exit}.`
							const said = [ran.out, ran.errors].map((text) => text.trim()).filter(Boolean).join("\n").slice(-SHOWN)
							await ctx.session.synthetic({ sessionID, text: `The user ran \`${line}\`. ${how}${said && `\n\n\`\`\`\n${said}\n\`\`\``}`, description: `${line}: ${how}` } as Parameters<typeof ctx.session.synthetic>[0])
						},
					})
			}))

			// Worktrees

			keep(await ctx.worktree.transform((editor) =>
				editor.add(
					worktrees({
						commands: (when) => file.of(home).all[when === "made" ? "worktree_made" : "worktree_removed"] ?? [],
						run: (command, cwd, signal) => inShell(command, cwd, [], signal),
					}),
				),
			))

			// MCP servers and skills

			/** What the setup switches, or nothing while it can't be read: that is said elsewhere. */
			const switches = (kind: "servers" | "skills") => {
				try {
					return file.of(home).all[kind]
				} catch {
					return {}
				}
			}
			/** OpenCode adds the servers and skills of its settings after the plugins, so these come in with the first question
			 * or message, when all are there. */
			let switched: Promise<unknown> | undefined
			const switching = () =>
				(switched ??= Promise.all([ctx.mcp.transform(switchServers), ctx.skill.transform(switchSkills), ctx.mcp.transform(placeToken)]).then(async (registrations) => {
					registrations.forEach(keep)
					// OpenCode goes through them a moment later.
					for (let tries = 0; !through && tries < 100; tries++) await Bun.sleep(20)
				}))
			let through = false
			/** The servers of OpenCode's settings, and whether they are on there. */
			const servers = new Map<string, boolean>()
			const switchServers: Parameters<typeof ctx.mcp.transform>[0] = (editor) => {
				through = true
				servers.clear()
				for (const [name, { disabled }] of editor.list()) servers.set(name, !disabled)
				for (const [name, on] of Object.entries(switches("servers"))) editor.update(name, (server) => void (server.disabled = !on))
			}
			/** A server whose settings name the token for GitHub gets it here when that came after the start. */
			const placeToken: Parameters<typeof ctx.mcp.transform>[0] = (editor) => {
				for (const [name] of editor.list()) editor.update(name, (server) => void Object.assign(server, inPlace({ ...server })))
			}
			/** The same without a message. Before OpenCode has added the servers it would come too early and find none. */
			const placing = async () => {
				for (let tries = 0; tries < 50; tries++) {
					if ((await ctx.mcp.list()).data.length > 0) return keep(await ctx.mcp.transform(placeToken))
					await Bun.sleep(200)
				}
			}
			const switchSkills: Parameters<typeof ctx.skill.transform>[0] = (editor) => {
				for (const [id, on] of Object.entries(switches("skills"))) if (!on) editor.remove(id)
			}

			// What agents are told

			let looked: { at: number; tools: Promise<Tool[]> } | undefined
			const lookAtTools = async (withhold = false): Promise<Tool[]> => {
				const { env } = await environment(directory, process.env, withhold)
				// Without the programs that say no in place of a tool: they aren't the tool.
				const path = (env.PATH ?? "").split(":").filter((folder) => !folder.includes("/never-")).join(":")
				return Promise.all([...reaches(file.of(home).all.tools).keys()].map((name) => look(name, directory, { ...env, PATH: path }, hiding())))
			}
			const toolsForAgents = () => {
				if (!looked || Date.now() - looked.at > TOOLS_MS) {
					looked = { at: Date.now(), tools: lookAtTools() }
					looked.tools.catch(() => (looked = undefined))
				}
				return looked.tools
			}
			/** `withhold`: without the secrets, whose sign-in is still on its way. */
			const describe = async (withhold: boolean) => {
				const { all } = file.of(home)
				const [tools, { envrc }] = await Promise.all([withhold ? lookAtTools(true) : toolsForAgents(), environment(directory, process.env, withhold)])
				return brief({ setup: all, reaches: reaches(all.tools), tools, envrc, commands, github: gitHub() ? "there" : tokens().stands("github"), secretsCome: withhold })
			}
			const setupText = async () => {
				try {
					return await describe(false).catch((problem) => (problem instanceof Problem && tokens().expected("pass") ? describe(true) : Promise.reject(problem)))
				} catch (problem) {
					if (!(problem instanceof Problem)) throw problem
					return `Your commands don't run now. ${problem.message} Tell the user.`
				}
			}
			const rulesText = async (session: string) => {
				try {
					return rules((await tracker.rules(session, home)) ?? [])
				} catch (problem) {
					return `The user's rules for this project can't be read now, so say that to the user. ${problem instanceof Error ? problem.message : problem}`
				}
			}
			/** What each session was told last. */
			const told = new Map<string, Record<string, string>>()
			const tell = async (sessionID: string) => {
				const now = { "projectile-committing.setup": await setupText(), "projectile-committing.rules": await rulesText(sessionID) }
				const before = told.get(sessionID)
				for (const [key, value] of Object.entries(now)) {
					if ((before?.[key] ?? "") === value) continue
					const entry = { sessionID, key } as Parameters<typeof ctx.session.instructions.entry.remove>[0]
					if (value === "") await ctx.session.instructions.entry.remove(entry)
					else await ctx.session.instructions.entry.put({ ...entry, value })
				}
				told.set(sessionID, now)
			}
			/** Tells the user in the timeline, once for each token, that it ends soon. */
			let toldOf: string | undefined
			const pauses = new Pauses()
			const endsSoon = async (sessionID: string) => {
				const ends = secrets.endsSoon()
				if (ends === undefined || ends === toldOf || Object.keys(file.of(home).all.secrets).length === 0) return
				if (pauses.waits(ends)) return
				const project = await tracker.project(sessionID, home)
				if (!project) return
				const text = `The agents' sign-in at Proton Pass ends on ${ends}. Renew it on the page "Environment"`
				try {
					await tracker.asked(sessionID, ["pass", ends], { project, text, why: "After that, no command of an agent runs in a project that has secrets.", at: Date.now() })
				} catch (problem) {
					pauses.tries(ends)
					throw problem
				}
				toldOf = ends
			}
			/** A token came: what was found out without it doesn't hold any more, and an MCP server that wants it starts with it. */
			let placed: Promise<void> | undefined
			const came = tokens().onChange((which) => {
				looked = undefined
				if (which === "github" && gitHub())
					void (placed ? ctx.mcp.reload() : (placed = placing()))
						.catch((problem) => console.error("setups: the MCP servers don't have the token for GitHub yet:", problem instanceof Error ? problem.message : problem))
			})
			keep({ dispose: async () => came() })
			keep(await ctx.session.hook("prompt", async ({ sessionID }) => {
				// A thread begins, or goes on after the server was started again: its secrets are read now.
				if (!told.has(sessionID)) secrets.forget()
				void endsSoon(sessionID).catch((problem) => console.error("setups: the user isn't told that the agents' token ends:", problem instanceof Error ? problem.message : problem))
				// While the rule from outside holds, OpenCode leaves out tools that the agent has.
				await Promise.all([floor.holds(), switching(), tell(sessionID)]).catch((problem) => console.error("setups: a thread wasn't told of its setup:", problem))
			}))

			keep(await ctx.tool.transform((tools) => {
				tools.add({
					name: "suggest_rule",
					description:
						"Suggests a rule to the user, out of a correction they just made that should hold later too. It stands as a small note below their message, and the user accepts it, changes it or waves it away. It holds for nobody until they accept it. Suggest one only when the user corrected how you work, not for a detail of this task, and don't ask about it in your answer.",
					options: { codemode: false },
					input: {
						type: "object",
						properties: {
							text: { type: "string", minLength: 1, maxLength: 1000, description: "The rule, in one or two sentences that are clear without this conversation" },
							everywhere: { type: "boolean", description: "It is about all projects and not only this one" },
							against: { type: "string", description: "The id of the rule that holds now and that this one contradicts, if there is one. The user then picks one of the two" },
						},
						required: ["text"],
						additionalProperties: false,
					},
					execute: async (input, context) => {
						const { text, everywhere, against } = input as { text: string; everywhere?: boolean; against?: string }
						const session = context.sessionID
						const messages = (await ctx.session.context({ sessionID: session } as Parameters<typeof ctx.session.context>[0])) as unknown as { id: string; type: string }[]
						const message = messages.findLast(({ type }) => type === "user")
						if (!message) throw new Problem("There is no message of the user that this could come from.")
						const project = everywhere ? undefined : await tracker.project(session, home)
						if (!everywhere && !project) throw new Problem("The tracker doesn't know this project, so a rule can only be suggested for all projects.")
						await tracker.suggest(session, { ...(project && { project }), text, ...(against && { against }), from: { session, message: message.id } })
						return { content: "The user sees the suggestion below their message. It holds once they accept it." }
					},
				})
			}))

			// What the page shows

			const lookAround = async () => {
				await switching()
				const held = await floor.holds()
				const problems = [...(held ? [`Agents may do nothing in this folder but what their own rules allow: ${hidden(held, hiding())}. This tries again by itself.`] : []), ...(await settings.problems()), ...(commandProblem ? [commandProblem] : [])]
				let envrc: Envrc | undefined
				try {
					envrc = (await environment(directory, process.env)).envrc
				} catch (problem) {
					if (!(problem instanceof Problem)) throw problem
					problems.push(problem.message)
				}
				// The user decides by why each is held back, so that is what holds right now.
				await automations.look().catch((problem) => problems.push(`Automations of ended tasks can't be looked for: ${problem instanceof Error ? problem.message : problem}`))
				const { all } = file.of(home)
				// Before the tools: `pass-cli` is one of them, and shows this sign-in.
				const pass = await secrets.signIn()
				// The tools are shown also when a secret can't be read: maybe that is why.
				const env: Env = { ...process.env, ...forCommands(), ...ownPass(), ...all.variables }
				for (const name of serverOnly()) delete env[name]
				const tools = envrc ? await lookAtTools() : await Promise.all([...reaches(all.tools).keys()].map((name) => look(name, directory, env, hiding())))
				// One that is off isn't in OpenCode's list any more, so its name is its id.
				const skills = new Map(Object.keys(all.skills).map((id) => [id, id]))
				for (const { id, name } of listed(await ctx.skill.list()) as { id: string; name: string }[]) skills.set(id, name)
				return {
					home,
					tools,
					envrc: envrc ? { state: envrc.state, ...("file" in envrc && { file: envrc.file }), ...(envrc.state === "blocked" && shown(envrc.file)) } : null,
					commands: commands.map(({ name, about, run, from }) => ({ name, about, run: run.replace(/ "\$@"$/, ""), from })),
					servers: [...servers].map(([name, on]) => ({ name, on: all.servers[name] ?? on })),
					skills: [...skills].map(([id, name]) => ({ id, name, on: all.skills[id] ?? true })),
					held: (await automations.held(home)).map(({ id, name, kind, runs, to, when, why, mark, goal }) => ({ id, name, kind, runs, to: to ?? null, when, why, mark: mark ?? null, goal: goal ?? null })),
					pass: { state: pass.state, ends: pass.ends ?? null, soon: secrets.endsSoon() !== undefined, why: pass.why === undefined ? null : hidden(pass.why, hiding()), opens: secrets.told.opens },
					problems,
				}
			}

			// Changes of the setup hold at once

			const stamp = () => [String(file.version), ...["justfile", "Justfile", ".justfile"].map((name) => join(directory, name)).map((path) => (existsSync(path) ? statSync(path).mtimeMs : 0))].join(" ")
			let last = stamp()
			let working = false
			still()
			before = beginning
			decide = deciding
			answers = { look: lookAround }
			const timer = setInterval(async () => {
				await settings.remember().catch((problem) => console.error("setups: what the settings deny isn't remembered:", problem))
				await file.look(ctx.storage).catch((problem) => console.error("setups: a change of setups.json from outside can't be put back:", problem))
				const now = stamp()
				if (now === last || working) return
				last = now
				working = true
				try {
					looked = undefined
					await readCommands()
					await Promise.all([ctx.command.reload(), ctx.mcp.reload(), ctx.skill.reload()])
				} catch (problem) {
					console.error("setups: a change of the setup isn't used everywhere yet:", problem)
				} finally {
					working = false
				}
			}, CHANGED_MS)
			return () => {
				clearInterval(timer)
			}
		}

		let stop: (() => void) | undefined
		const attempt = () => {
			tried = Date.now()
			trying = true
			starting = (async () => {
				const registrations: Registration[] = []
				let over = false
				const still = () => {
					if (over) throw new Error("it took too long")
				}
				const keep = (registration: Registration) => {
					if (over) void registration.dispose()
					still()
					registrations.push(registration)
				}
				try {
					const starts = start(keep, still)
					// What goes wrong after that is nobody's any more.
					starts.catch(() => {})
					stop = await Promise.race([starts, Bun.sleep(patience.start_ms).then(() => Promise.reject(new Error(`it took longer than ${patience.start_ms / 1000} seconds`)))])
					failed = undefined
				} catch (problem) {
					over = true
					failed = `the plugin for the setup didn't start (${hidden(problem instanceof Error ? problem.message : String(problem), hiding())})`
					console.error("setups: the plugin didn't start:", failed)
					prepare = undefined
					// What this start did would be there twice after the next one.
					for (const registration of registrations) await registration.dispose()
				} finally {
					trying = false
				}
			})()
			return starting
		}
		await attempt()
		return async () => {
			stop?.()
			// The last chance to put back what something else wrote.
			await file.look(ctx.storage).catch(() => {})
			await letAll()
		}
	},
}

export default plugin
