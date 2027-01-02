// The OpenCode plugin of the team: the tools `review_pull` and `merge_pull`. Who may use them is in ../opencode.json and
// ../agents: OpenCode hides a tool that a role is denied, and refuses it when it's called anyway. What each checks is in
// rules.ts.

import type { Plugin } from "@opencode/plugin"
import { gitHub, serverOnly, WITHOUT_GITHUB } from "../setups/ours.ts"
import { notYet, tokens } from "../setups/tokens.ts"
import { GitHub, repositoryOf, Unanswered } from "./github.ts"
import { Manager, type Tried } from "../tasks/manager.ts"
import { isUnreachable } from "../tasks/tracker.ts"
import { type Asked, type Book, merge, type MergeInput, patience, Pending, type Policy, review, signedBy, type Standing, type Ledger, type ReviewInput, type Waiting } from "./rules.ts"

const pull = { type: "integer", minimum: 1, description: "Number of the pull request" } as const

/** What holds for a repository: the options, and those that it has under its own name in `repositories`. */
function policy(options: { readonly [name: string]: unknown }, repository = ""): Policy {
	const { repositories = {}, ...general } = options
	const { base, check, rounds } = { ...general, ...(repositories as Record<string, object>)[repository] } as Record<string, unknown>
	if (typeof base !== "string" || typeof check !== "string" || typeof rounds !== "number")
		throw new Error('pull-requests: the options "base", "check" and "rounds" are required')
	return { base, check, rounds }
}

/** How long a merge waits for its checks: `patience_seconds` in the options, for a test that can't take minutes, or what rules.ts says. */
function patienceOf({ patience_seconds: given }: { readonly [name: string]: unknown }): Waiting {
	if (given === undefined) return patience
	const seconds = given as Record<keyof Waiting, unknown>
	const names = Object.keys(patience) as (keyof Waiting)[]
	if (typeof seconds !== "object" || seconds === null || !names.every((name) => typeof seconds[name] === "number" && seconds[name] > 0))
		throw new Error(`pull-requests: the option "patience_seconds" needs the numbers ${names.map((name) => `"${name}"`).join(", ")}`)
	return Object.fromEntries(names.map((name) => [name, (seconds[name] as number) * 1000])) as unknown as Waiting
}

const words = (problem: unknown) => (problem instanceof Error ? problem.message : String(problem))

const plugin: Plugin.Plugin = {
	// OpenCode keeps the reviews that were counted under it, so it has the program's old name.
	id: "command-center.pull-requests",
	async setup(ctx) {
		policy(ctx.options)
		const waiting = patienceOf(ctx.options)
		const rules = ({ repository }: GitHub) => policy(ctx.options, repository)

		const github = async ({ sessionID, signal }: { sessionID: string; signal: AbortSignal }) => {
			// Asked for each time: it can come while the team runs.
			const stands = gitHub() ? "there" : await tokens().settled("github", signal)
			signal.throwIfAborted()
			if (stands === "comes" || stands === "silent") {
				await tokens().sentAway(sessionID, "github").catch((problem) => console.error("pull-requests: an agent won't hear by itself that a token came:", words(problem)))
				throw new Error(notYet("github"))
			}
			const token = gitHub()
			if (!token) throw new Error(`${WITHOUT_GITHUB} Tell the user, and don't try again before they say that it is there. Go on with what doesn't need it.`)
			const git = Bun.spawn(["git", "remote", "get-url", "origin"], { cwd: ctx.location.directory, env: process.env, stdout: "pipe", stderr: "pipe" })
			return new GitHub(repositoryOf(await new Response(git.stdout).text()), token, process.env.PROJECTILE_COMMITTING_GITHUB_API)
		}
		const ledger: Ledger = {
			get: async (key) => (await ctx.storage.get(key)) as Standing | undefined,
			set: (key, record) => ctx.storage.set(key, { ...record }),
		}

		const home = ctx.location.project.canonical === "/" ? ctx.location.directory : ctx.location.project.canonical
		const manager = Manager.of()
		/** The timeline and the tasks of the project in `home`. What goes wrong there never stands in the way of a review, and a merge
		 * can't be undone by it. For a merge that has waited since it was `asked` for, the user's stop of a task counts too. */
		const book = (home: string, asked?: Asked): Book => ({
			makers: async (commits, pull) => {
				const by = await manager.makers(commits.map(({ sha, commit }) => ({ sha, sessions: signedBy(commit.message).map(({ session }) => session) })), pull.html_url)
				// Looked at here too, so that the user's word ends the waiting while the checks still run.
				if (asked) await manager.stillWanted(by, asked.at)
				return by
			},
			...(asked && { wanted: (by: string[]) => manager.stillWanted(by, asked.at) }),
			before: (one) => manager.landing({ ...one, home }),
			after: async (one, outcome) => {
				try {
					if (outcome === "unsure") manager.unsure(one)
					else await manager.landed({ ...one, home }, outcome === "refused" ? undefined : outcome.commit)
					return ""
				} catch (problem) {
					const why = problem instanceof Error ? problem.message : problem
					return isUnreachable(problem) ? `It isn't in the timeline yet, and comes there by itself: ${why}` : `It doesn't stand in the timeline or with its task: ${why} Tell the user.`
				}
			},
			judged: async ({ session }, pull, approved, summary) => {
				const text = `${approved ? "Approved" : "Asked for changes in"} pull request ${pull.number}: ${pull.title}`
				await manager.decided(home, session, text, summary, undefined, pull.html_url).catch((problem) => console.error("pull-requests: a review isn't in the timeline:", problem))
			},
		})

		// A merge that waits for its checks is tried again by ../tasks/manager.ts, which survives a restart. Every rule is looked at
		// each time, in the name of the Coordinator that asked, so all of them hold at the moment of the merge.
		const forget = manager.mergesWith({
			every: waiting.every,
			silent: waiting.silent,
			attempt: async (wait): Promise<Tried> => {
				const token = gitHub()
				if (!token) return { later: WITHOUT_GITHUB }
				const at = new GitHub(wait.repository, token, process.env.PROJECTILE_COMMITTING_GITHUB_API)
				const signal = AbortSignal.timeout(waiting.answer)
				const asked = { at: wait.at, head: wait.head }
				try {
					return { merged: await merge(at, rules(at), ledger, { pull: wait.pull, ...(wait.why && { why: wait.why }) }, { agent: wait.agent, session: wait.coordinator, signal }, waiting, book(wait.home, asked), asked) }
				} catch (problem) {
					if (problem instanceof Pending) return { waits: problem.run }
					return problem instanceof Unanswered || isUnreachable(problem) || signal.aborted ? { later: words(problem) } : { refused: words(problem) }
				}
			},
		})

		await ctx.shell.hook("create.before", (event) => {
			for (const name of serverOnly()) delete event.env[name]
		})

		await ctx.tool.transform((tools) => {
			tools.add({
				name: "review_pull",
				description:
					"Puts your review on a pull request and records your verdict. Refuses when the commit you read isn't the newest one.",
				options: { codemode: false },
				input: {
					type: "object",
					properties: {
						pull,
						commit: { type: "string", pattern: "^[0-9a-f]{40,64}$", description: "Full hash of the newest commit you read" },
						verdict: { enum: ["approved", "changes"], description: "changes: something has to be fixed before the merge" },
						summary: { type: "string", minLength: 1, description: "Your review in a few sentences" },
						comments: {
							type: "array",
							description: "Points on single lines. The line has to be part of the pull request's diff.",
							items: {
								type: "object",
								properties: {
									path: { type: "string" },
									line: { type: "integer", minimum: 1, description: "Line number in the new version of the file" },
									body: { type: "string", minLength: 1 },
								},
								required: ["path", "line", "body"],
								additionalProperties: false,
							},
						},
					},
					required: ["pull", "commit", "verdict", "summary"],
					additionalProperties: false,
				},
				execute: async (input, context) => {
					const asked = input as ReviewInput
					await allowed("review_pull", asked.pull, context)
					const caller = { agent: context.agent, session: context.sessionID, signal: context.signal }
					const at = await github(context)
					return { content: await review(at, rules(at), ledger, asked, caller, book(home)) }
				},
			})
			tools.add({
				name: "merge_pull",
				description:
					"Merges a pull request that the reviewer approved, once the tests have passed on its newest commit. Refuses, and says why, when something is missing. It never waits: while the tests still run, it says so, and the pull request is merged by itself when they have passed. You get a message then, or when something stands in the way after all, so end your turn. `task_list` shows the merges that wait.",
				options: { codemode: false },
				input: {
					type: "object",
					properties: {
						pull,
						why: { type: "string", minLength: 1, description: "What the user gets out of it, in a sentence for the timeline" },
						call_off: { type: "boolean", description: "true: merges nothing, and takes back a merge that waits for its tests" },
					},
					required: ["pull"],
					additionalProperties: false,
				},
				execute: async (input, context) => {
					const { call_off, ...asked } = input as MergeInput & { call_off?: boolean }
					await allowed("merge_pull", asked.pull, context)
					const caller = { agent: context.agent, session: context.sessionID, signal: context.signal }
					const at = await github(context)
					if (call_off) return { content: await manager.callOff(at.repository, asked.pull) }
					const content = await manager.merging(at.repository, asked.pull, async () => {
						const since = Date.now()
						try {
							const said = await merge(at, rules(at), ledger, asked, caller, waiting, book(home))
							await manager.waitsNoMore(at.repository, asked.pull)
							return said
						} catch (problem) {
							if (!(problem instanceof Pending)) {
								// With a clear no, an earlier call doesn't wait any more either: this one has said why.
								if (!(problem instanceof Unanswered || isUnreachable(problem) || context.signal.aborted)) await manager.waitsNoMore(at.repository, asked.pull)
								// Not a no: it may be merged. The timeline says it once GitHub does.
								else if (problem instanceof Unanswered && (await manager.unanswered(at.repository, asked.pull).catch(() => false)))
									throw new Error(`GitHub was asked to merge pull request ${asked.pull} and didn't say what became of it, so it may be merged or not. Look with \`gh pr view ${asked.pull} --json state,mergeCommit\` before you call this again. ${words(problem)}`)
								throw problem
							}
							const { pull, run } = problem
							// A call that was stopped leaves nothing behind that happens later.
							context.signal.throwIfAborted()
							await manager.wait({ repository: at.repository, pull: pull.number, url: pull.html_url, title: pull.title, head: pull.head.sha, home, coordinator: caller.session, agent: caller.agent, ...(asked.why && { why: asked.why }), at: since, ...(run && { run }) })
							return `Not merged yet: the reviewer approved ${pull.head.sha.slice(0, 7)}, and ${rules(at).check} ${run ? `still runs on it (${run})` : "hasn't begun on it yet"}. It is merged by itself once that has passed, if everything else still holds then. A new commit, a review that asks for changes, or a stop by the user ends the waiting.\nEnd your turn: a message says when it is merged, or what stands in the way. To take it back, call this with \`call_off\`.`
						}
					})
					return { content }
				},
			})
		})

		const allowed = (
			action: string,
			number: number,
			context: { sessionID: string; agent: string; messageID: string; id: string },
		) =>
			ctx.permission.assert({
				sessionID: context.sessionID,
				agent: context.agent,
				source: { type: "tool", messageID: context.messageID, id: context.id },
				action,
				resources: [String(number)],
			} as Parameters<typeof ctx.permission.assert>[0])

		return forget
	},
}

export default plugin
