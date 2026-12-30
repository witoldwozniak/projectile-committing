// The OpenCode plugin of the team: the tools `review_pull` and `merge_pull`. Who may use them is in ../opencode.json and
// ../agents: OpenCode hides a tool that a role is denied, and refuses it when it's called anyway. What each checks is in
// rules.ts.

import type { Plugin } from "@opencode/plugin"
import { gitHub, serverOnly, WITHOUT_GITHUB } from "../setups/ours.ts"
import { GitHub, repositoryOf } from "./github.ts"
import { Manager } from "../tasks/manager.ts"
import { isUnreachable } from "../tasks/tracker.ts"
import { type Book, merge, type MergeInput, patience, type Policy, review, signedBy, type Standing, type Ledger, type ReviewInput } from "./rules.ts"

const pull = { type: "integer", minimum: 1, description: "Number of the pull request" } as const

/** What holds for a repository: the options, and those that it has under its own name in `repositories`. */
function policy(options: { readonly [name: string]: unknown }, repository = ""): Policy {
	const { repositories = {}, ...general } = options
	const { base, check, rounds } = { ...general, ...(repositories as Record<string, object>)[repository] } as Record<string, unknown>
	if (typeof base !== "string" || typeof check !== "string" || typeof rounds !== "number")
		throw new Error('pull-requests: the options "base", "check" and "rounds" are required')
	return { base, check, rounds }
}

const plugin: Plugin.Plugin = {
	// OpenCode keeps the reviews that were counted under it, so it has the program's old name.
	id: "command-center.pull-requests",
	async setup(ctx) {
		policy(ctx.options)
		const rules = ({ repository }: GitHub) => policy(ctx.options, repository)

		const github = async () => {
			// Asked for each time: it can come while the team runs.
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
		/** The timeline and the tasks. What goes wrong there never stands in the way of a review, and a merge can't be undone by it. */
		const book: Book = {
			makers: (commits, pull) => manager.makers(commits.map(({ sha, commit }) => ({ sha, sessions: signedBy(commit.message).map(({ session }) => session) })), pull.html_url),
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
		}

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
					const at = await github()
					return { content: await review(at, rules(at), ledger, asked, caller, book) }
				},
			})
			tools.add({
				name: "merge_pull",
				description:
					"Merges a pull request that the reviewer approved, once the tests have passed on its newest commit. Waits for tests that still run, which can take many minutes. Refuses, and says why, when something is missing.",
				options: { codemode: false },
				input: {
					type: "object",
					properties: { pull, why: { type: "string", minLength: 1, description: "What the user gets out of it, in a sentence for the timeline" } },
					required: ["pull"],
					additionalProperties: false,
				},
				execute: async (input, context) => {
					const asked = input as MergeInput
					await allowed("merge_pull", asked.pull, context)
					const caller = { agent: context.agent, session: context.sessionID, signal: context.signal }
					const at = await github()
					return { content: await merge(at, rules(at), ledger, asked, caller, patience, book) }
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
	},
}

export default plugin
