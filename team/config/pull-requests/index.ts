// The OpenCode plugin of the team: the tools `review_pull` and `merge_pull`. Who may use them is in ../opencode.json and
// ../agents: OpenCode hides a tool that a role is denied, and refuses it when it's called anyway. What each checks is in
// rules.ts.

import type { Plugin } from "@opencode/plugin"
import { GitHub, repositoryOf } from "./github.ts"
import { merge, review, type MergeInput, type Policy, type Standing, type Ledger, type ReviewInput } from "./rules.ts"

/** What the server knows and a command of an agent doesn't need. */
const SERVER_ONLY = ["OPENCODE_PASSWORD", "OPENCODE_SERVER_PASSWORD"]

const pull = { type: "integer", minimum: 1, description: "Number of the pull request" } as const

function policy(options: { readonly [name: string]: unknown }): Policy {
	const { base, check, rounds } = options
	if (typeof base !== "string" || typeof check !== "string" || typeof rounds !== "number")
		throw new Error('pull-requests: the options "base", "check" and "rounds" are required')
	return { base, check, rounds }
}

const plugin: Plugin.Plugin = {
	// OpenCode keeps the reviews that were counted under it, so it has the program's old name.
	id: "command-center.pull-requests",
	async setup(ctx) {
		const rules = policy(ctx.options)
		const token = process.env.GH_TOKEN
		if (!token) throw new Error("pull-requests: GH_TOKEN is missing. Start the server with team/start.ts")

		const github = async () => {
			const git = Bun.spawn(["git", "remote", "get-url", "origin"], { cwd: ctx.location.directory, stdout: "pipe", stderr: "pipe" })
			return new GitHub(repositoryOf(await new Response(git.stdout).text()), token, process.env.PROJECTILE_COMMITTING_GITHUB_API)
		}
		const ledger: Ledger = {
			get: async (key) => (await ctx.storage.get(key)) as Standing | undefined,
			set: (key, record) => ctx.storage.set(key, { ...record }),
		}

		await ctx.shell.hook("create.before", (event) => {
			for (const name of SERVER_ONLY) delete event.env[name]
		})

		await ctx.tool.transform((tools) => {
			tools.add({
				name: "review_pull",
				description:
					"Puts your review on a pull request and ledger your verdict. Refuses when the commit you read isn't the newest one.",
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
					return { content: await review(await github(), rules, ledger, asked, caller) }
				},
			})
			tools.add({
				name: "merge_pull",
				description:
					"Merges a pull request that the reviewer approved, once the tests have passed on its newest commit. Waits for tests that still run, which can take many minutes. Refuses, and says why, when something is missing.",
				options: { codemode: false },
				input: { type: "object", properties: { pull }, required: ["pull"], additionalProperties: false },
				execute: async (input, context) => {
					const asked = input as MergeInput
					await allowed("merge_pull", asked.pull, context)
					const caller = { agent: context.agent, session: context.sessionID, signal: context.signal }
					return { content: await merge(await github(), rules, ledger, asked, caller) }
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
