// The OpenCode plugin behind reactions and replies by agents. It says the id of each message of the user to the agent, and
// gives it two tools that name a message by that id. What they do is kept by the tracker, like what the user does. It also
// tells each agent the rules that the user made out of corrections, and gives it the tracker's own tools. It needs nothing but OpenCode, so there is nothing to
// install for it.

import type { Plugin } from "@opencode/plugin"
import { readFile } from "node:fs/promises"
import { homedir } from "node:os"
import { join } from "node:path"

/** How long the tracker may take. */
const PATIENCE_MS = 10_000
/** How often it looks for the tracker. */
const LOOK_MS = 2000

/** `tracker.json` in the data folder: format/README.md, "Finding it and signing in". */
interface Access {
	url: string
	tokens: { agents: string }
}

/** An entry of `rules.json`, which the program that delivers writes into the data folder. */
interface Rule {
	/** The folder of the project that it is for, or null for all. */
	project: string | null
	text: string
}

const id = { type: "string", pattern: "^msg_", description: "The id of the message, such as msg_0123" } as const

const plugin: Plugin.Plugin = {
	id: "projectile-committing.messages",
	async setup(ctx) {
		const data = ctx.options.data ?? join(homedir(), ".local/share/projectile-committing")
		if (typeof data !== "string") throw new Error('messages: the option "data" is the path of the data folder')

		/** Read again each time, because the tracker's keeper may write it anew. */
		const find = async () => JSON.parse(await readFile(join(data, "tracker.json"), "utf8")) as Access

		// The tracker's own tools. OpenCode soon gives up on a server that it never reached, so it is told of the tracker once
		// that answers: at the start, later when the tracker comes later, and again when it got another address.
		let tracker: Access | undefined
		const look = async () => {
			try {
				const found = await find()
				if (found.url === tracker?.url && found.tokens.agents === tracker.tokens.agents) return false
				const answer = await fetch(`${found.url}/v1/health`, { signal: AbortSignal.timeout(LOOK_MS) })
				if (((await answer.json()) as { program?: string }).program !== "projectile-committing-tracker") return false
				tracker = found
				return true
			} catch {
				// It isn't there. The window says so, and why.
				return false
			}
		}
		await look()
		await ctx.mcp.transform((servers) => {
			if (!tracker) return
			servers.set("tracker", {
				type: "remote",
				url: `${tracker.url}/mcp`,
				headers: { authorization: `Bearer ${tracker.tokens.agents}` },
				oauth: false,
				codemode: false,
			})
		})
		let next: ReturnType<typeof setTimeout>
		const again = () => {
			next = setTimeout(async () => {
				if (await look()) await ctx.mcp.reload()
				if (!ended) again()
			}, LOOK_MS)
			next.unref()
		}
		let ended = false
		again()

		/** Saves a record as the agent of `session`, through the same call as the tracker's own tools. */
		const save = async (session: string, kind: string, fields: object) => {
			let access: Access
			try {
				access = await find()
			} catch (problem) {
				throw new Error("The tracker isn't running, so nothing was saved.", { cause: problem })
			}
			const response = await fetch(`${access.url}/mcp`, {
				method: "POST",
				signal: AbortSignal.timeout(PATIENCE_MS),
				headers: {
					authorization: `Bearer ${access.tokens.agents}`,
					accept: "application/json, text/event-stream",
					"content-type": "application/json",
				},
				body: JSON.stringify({
					jsonrpc: "2.0",
					id: 1,
					method: "tools/call",
					params: { name: "save", arguments: { kind, fields }, _meta: { "ai.opencode/sessionID": session } },
				}),
			})
			const text = await response.text()
			if (!response.ok) throw new Error(`The tracker answered ${response.status}: ${text}`)
			const { result, error } = JSON.parse(text) as {
				result?: { isError?: boolean; content: { text?: string }[] }
				error?: { message: string }
			}
			if (error || !result) throw new Error(`The tracker refused: ${error?.message ?? text}`)
			if (result.isError) throw new Error(result.content.map((part) => part.text ?? "").join("\n"))
		}

		await ctx.tool.transform((tools) => {
			tools.add({
				name: "message_react",
				description:
					"Puts an emoji on a message of this conversation, where the person sees it. Use it when an emoji says enough, such as 👀 for \"I look into it\" or 👍 for \"understood\". With nothing more to say, answer with exactly \"(quiet)\" afterwards, which the person isn't shown.",
				options: { codemode: false },
				input: {
					type: "object",
					properties: { message: id, emoji: { type: "string", minLength: 1, maxLength: 32, description: "One emoji" } },
					required: ["message", "emoji"],
					additionalProperties: false,
				},
				execute: async (input, { sessionID }) => {
					const { message, emoji } = input as { message: string; emoji: string }
					await save(sessionID, "reaction", { on: { session: sessionID, message }, emoji })
					return { content: `Your ${emoji} is on ${message}. With nothing more to say, answer with exactly "(quiet)".` }
				},
			})
			tools.add({
				name: "message_reply",
				description:
					"Says which earlier message of this conversation your answer is to, so that the person sees it in that message's reply thread. Call it together with the text of the answer. You don't need it to answer the last message.",
				options: { codemode: false },
				input: { type: "object", properties: { message: id }, required: ["message"], additionalProperties: false },
				execute: async (input, { sessionID, messageID }) => {
					const { message } = input as { message: string }
					await save(sessionID, "reply", { on: { session: sessionID, message }, message: messageID })
					return { content: `Your answer is a reply to ${message}. Don't write it again: with nothing to add, answer with exactly "(quiet)".` }
				},
			})
		})

		/** Those for the agents of this project, as they are now. */
		const rules = async () => {
			const text = await readFile(join(data, "rules.json"), "utf8").catch((problem: NodeJS.ErrnoException) => {
				if (problem.code === "ENOENT") return "[]"
				throw problem
			})
			const { canonical, directory } = ctx.location.project
			const ours = (JSON.parse(text) as Rule[]).filter(({ project }) => project === null || project === canonical || project === directory)
			return ours.map((rule) => `- ${rule.text.trim().split(/\r\n|[\n\r\v\f\u0085\u2028\u2029]/).join("\n  ")}`)
		}

		// Only what is sent to the model changes. The conversation stays as it was written.
		await ctx.session.hook("context", async (request) => {
			const kept = await rules()
			if (kept.length > 0)
				request.system.push({ type: "text", text: `The user made these rules out of earlier corrections. Keep to them:\n${kept.join("\n")}` })
			for (const message of request.messages) {
				if (message.role !== "user" || !message.id?.startsWith("msg_")) continue
				const mark = { type: "text", text: `\n\n<message-id>${message.id}</message-id>` } as const
				Object.assign(message, { content: [...message.content, mark] })
			}
		})

		return () => {
			ended = true
			clearTimeout(next)
		}
	},
}

export default plugin
