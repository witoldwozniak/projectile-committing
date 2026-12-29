// The OpenCode plugin behind the display: the space beside the chat in the window, which agents know as their canvas. An
// agent changes that of its own conversation or thread with the tools below. The window reads it, and changes it for the
// user, over the RPC. How it is laid out is in layout.ts, which files it shows in files.ts, and which ones the user types in
// in typing.ts.

import type { Plugin } from "@opencode/plugin"
import type { Rule } from "../setups/denied.ts"
import { beside } from "./beside.ts"
import { inside } from "./files.ts"
import kinds from "./kinds.json"
import { type Canvas, close, describe, type Item, open, Refusal, resize, show, tabs } from "./layout.ts"
import { Store } from "./store.ts"
import { Typing } from "./typing.ts"

const text = { type: "string", minLength: 1 } as const
const layout = { type: "object" } as const
const refused = { refused: { type: "object" } } as const

/** OpenCode keeps the canvases under it, so it has the program's old name: with another one, all would be empty. */
const ID = "command-center.canvas"

/** What the window and the plugin say to each other: format/README.md. The window's side is in crates/display. */
const RPC = {
	id: ID,
	methods: {
		read: { input: object({ session: text }), output: layout },
		show: { input: object({ session: text, item: layout, beside: { type: "boolean" } }), output: layout, errors: refused },
		open: { input: object({ session: text, tab: text }), output: layout, errors: refused },
		close: { input: object({ session: text, tab: text }), output: layout, errors: refused },
		resize: {
			input: object({ session: text, ratio: { type: "number", minimum: 0.05, maximum: 0.95 } }),
			output: layout,
			errors: refused,
		},
		beside: { input: object({ path: text }), output: object({ data: { type: "string" } }), errors: refused },
		typing: { input: object({ session: text, path: text, until: { type: "integer" } }), output: layout, errors: refused },
	},
	events: { changed: { schema: object({ session: text, canvas: layout }) } },
} as const

function object<P extends Record<string, unknown>>(properties: P) {
	return { type: "object", properties, required: Object.keys(properties), additionalProperties: false } as const
}

const TAB = { type: "string", description: "Number of a tab" } as const

/** The kinds of files that the user can change on the display. A test of `crates/editors` keeps kinds.json as the editors are. */
const NAMES = kinds.map(({ name }) => name)

/** What an agent can show, one at a time. */
interface ShowInput {
	file?: string
	line?: number
	end_line?: number
	folder?: string
	changes?: "last_commit" | "main_branch"
	web?: string
	terminal?: string
	thread?: string
	beside?: boolean
}

/** The items by the name of the field that asks for them. */
const KINDS = ["file", "folder", "changes", "web", "terminal", "thread"] as const

/** How to write a file that the user can change on the display too. */
function howTo(kind: string) {
	const known = kinds.find(({ name }) => name === kind)
	if (!known) throw new Refusal(`The canvas knows no ${JSON.stringify(kind)}. It knows ${NAMES.join(", ")}.`)
	const start = known.start === null ? "" : `\n\nA new one holds this:\n${known.start}`
	return `A ${kind}: ${known.endings.join(", ")}\n\n${known.about}${start}`
}

const plugin: Plugin.Plugin = {
	id: ID,
	async setup(ctx) {
		const limit = ctx.options.panes
		if (typeof limit !== "number" || !Number.isInteger(limit) || limit < 1)
			throw new Error('canvas: the option "panes" is required, the number of tabs that agents may open on a canvas')
		const directory = ctx.location.directory
		const typing = new Typing()

		// A caller hears why it was refused. Anything else is a defect here, and OpenCode logs it.
		type Failures = { error: (type: "refused", message: string, data: object) => unknown }
		const told = async (work: Promise<object>, { error }: Failures): Promise<any> => {
			try {
				return await work
			} catch (problem) {
				if (problem instanceof Refusal) throw error("refused", problem.message, {})
				throw problem
			}
		}
		const user = { by: "user" } as const
		const rpc = await ctx.rpc.register(RPC, {
			read: async (input) => store.read((input as { session: string }).session),
			show: (input, failures) => {
				const { session, item, beside } = input as unknown as { session: string; item: Item; beside: boolean }
				return told(
					checked(item).then((item) => store.change(session, (canvas) => show(canvas, item, beside, user))),
					failures,
				)
			},
			open: (input, failures) => {
				const { session, tab } = input as { session: string; tab: string }
				return told(store.change(session, (canvas) => open(canvas, tab)), failures)
			},
			close: (input, failures) => {
				const { session, tab } = input as { session: string; tab: string }
				return told(store.change(session, (canvas) => close(canvas, tab, user)), failures)
			},
			resize: (input, failures) => {
				const { session, ratio } = input as { session: string; ratio: number }
				return told(store.change(session, (canvas) => resize(canvas, ratio)), failures)
			},
			beside: (input, failures) => {
				const { path } = input as { path: string }
				const rules = async () => {
					const agents = (await ctx.agent.list()) as unknown as { data: { permissions: Rule[] }[] }
					return agents.data.map((agent) => agent.permissions)
				}
				return told(
					beside(directory, path, rules).then((content) => ({ data: Buffer.from(content).toString("base64") })),
					failures,
				)
			},
			typing: (input, failures) => {
				const { session, path, until } = input as { session: string; path: string; until: number }
				return told(
					typing.set(directory, path, until).then(() => store.read(session)),
					failures,
				)
			},
		})
		const store: Store = new Store(ctx.storage, (session, canvas) => rpc.events.emit("changed", { session, canvas }))

		/** The item with nothing in it that isn't so, or the reason why it can't be shown. */
		const checked = async (item: Item): Promise<Item> => {
			switch (item.kind) {
				case "file": {
					const { path, lines } = item
					return { kind: "file", path: await inside(directory, path), ...(lines && { lines }) }
				}
				case "folder":
					return { kind: "folder", path: await inside(directory, item.path, "folder") }
				case "web": {
					// The window keeps the addresses of the user's own pages to itself, and sends a name that means nothing.
					if (item.profile === "user") {
						if (!/^page-[\w-]+$/.test(item.address)) throw new Refusal("The address of a page with the user's sign-ins stays in the window.")
						return { kind: "web", address: item.address, profile: "user" }
					}
					const address = URL.canParse(item.address) ? new URL(item.address) : undefined
					if (!address || !["http:", "https:"].includes(address.protocol) || address.username || address.password)
						throw new Refusal(`${JSON.stringify(item.address)} is no address of a web page. It starts with http:// or https:// and has no password in it.`)
					return { kind: "web", address: address.href }
				}
				case "chat":
					if (!(await exists(item.session))) throw new Refusal(`There is no session ${JSON.stringify(item.session)}.`)
					return { kind: "chat", session: item.session }
				case "duel":
					if (!/^duel_\w+$/.test(item.duel)) throw new Refusal(`${JSON.stringify(item.duel)} is no duel.`)
					return { kind: "duel", duel: item.duel }
				case "asked": {
					const { request, path } = item
					if (typeof request !== "string" || typeof path !== "string" || !request || !path) throw new Refusal("A change that was asked for needs its request and its path.")
					return { kind: "asked", request, path }
				}
				case "changes":
				case "terminal":
					return item
				default:
					throw new Refusal(`The canvas doesn't know ${JSON.stringify((item as { kind: unknown }).kind)}.`)
			}
		}

		/** What an agent asks for. A web page is always in the agents' own profile, never in the user's. */
		const asked = (input: ShowInput): Item => {
			const kinds = KINDS.filter((kind) => input[kind] !== undefined)
			if (kinds.length !== 1) throw new Refusal(`Name one thing to show: ${KINDS.map((kind) => `\`${kind}\``).join(", ")}.`)
			const { line, end_line: last } = input
			if (line !== undefined && kinds[0] !== "file") throw new Refusal("`line` needs a `file`.")
			if (last !== undefined && (line === undefined || last < line)) throw new Refusal("`end_line` needs a `line` before it.")
			if (input.file !== undefined) return { kind: "file", path: input.file, ...(line !== undefined && { lines: [line, last ?? line] }) }
			if (input.folder !== undefined) return { kind: "folder", path: input.folder }
			if (input.changes !== undefined) return { kind: "changes", since: input.changes }
			if (input.web !== undefined) return { kind: "web", address: input.web }
			if (input.terminal !== undefined) return { kind: "terminal", name: input.terminal }
			return { kind: "chat", session: input.thread! }
		}

		/** Changes the canvas for an agent, which leaves alone what the user types in. */
		const change = async (session: string, how: (canvas: Canvas, agent: { by: "agent"; typed: ReadonlySet<string>; limit: number }) => Canvas) => {
			const typed = new Set<string>()
			for (const { id, item } of tabs(await store.read(session)))
				if (item.kind === "file" && (await typing.has(directory, item.path))) typed.add(id)
			const canvas = await store.change(session, (canvas) => how(canvas, { by: "agent", typed, limit }))
			const waits = typed.size > 0 ? ` The user types in tab ${[...typed].join(" and ")}, which stays in front until they're done.` : ""
			return describe(canvas) + waits
		}

		await ctx.tool.hook("execute.before", ({ tool, input }) => typing.check(directory, tool, input))

		await ctx.tool.transform((tools) => {
			tools.add({
				name: "canvas_show",
				description:
					"Shows the person something on your canvas, the space beside this conversation in their window. Name one thing: a file of the project (a document, code, a picture, a table or a web page), a folder, the changes in the code, a web page on the internet, a terminal, or the chat of another thread, where the person can talk to it. It opens as a tab, and comes forward when it's already there. The canvas follows files, so changes to them appear by themselves. A file that the person types in stays in front, and you can't change it until they're done. " +
					`The person can also change these files there, and you with your tools for files: ${kinds.map(({ name, endings }) => `${name} (${endings.join(", ")})`).join(", ")}. ` +
					"Before you write one that isn't a document, have `canvas_look` say how with its `kind`.",
				options: { codemode: false },
				input: {
					type: "object",
					properties: {
						file: { ...text, description: "Path of a file" },
						line: { type: "integer", minimum: 1, description: "First line of the file to look at" },
						end_line: { type: "integer", minimum: 1, description: "Last line to look at" },
						folder: { type: "string", description: "Path of a folder, `.` for the whole project" },
						changes: { enum: ["last_commit", "main_branch"], description: "What changed in the code since then" },
						web: { ...text, description: "Address of a web page. It opens without the person's sign-ins" },
						terminal: { ...text, description: 'Name of a terminal that the person started, such as "Terminal 1"' },
						thread: { ...text, description: "ID of another session, such as that of a subagent" },
						beside: { type: "boolean", description: "Puts it beside what is in front, in a window with room for both" },
					},
					additionalProperties: false,
				},
				execute: async (input, context) => {
					const item = await checked(asked(input as ShowInput))
					const beside = (input as ShowInput).beside ?? false
					return { content: await change(context.sessionID, (canvas, agent) => show(canvas, item, beside, agent)) }
				},
			})
			tools.add({
				name: "canvas_close",
				description: "Closes a tab of your canvas, or all of them when you name none. What it showed stays.",
				options: { codemode: false },
				input: { type: "object", properties: { tab: TAB }, additionalProperties: false },
				execute: async (input, context) => {
					const { tab } = input as { tab?: string }
					return { content: await change(context.sessionID, (canvas, agent) => close(canvas, tab, agent)) }
				},
			})
			tools.add({
				name: "canvas_look",
				description:
					"Says what is on your canvas now. The person can open and close tabs too. With `kind`, it says how to write a file of that kind instead.",
				options: { codemode: false },
				input: {
					type: "object",
					properties: { kind: { enum: NAMES, description: "A kind of file that the person can change on the canvas" } },
					additionalProperties: false,
				},
				execute: async (input, context) => {
					const { kind } = input as { kind?: string }
					return { content: kind === undefined ? describe(await store.read(context.sessionID)) : howTo(kind) }
				},
			})
		})

		const closing = new AbortController()
		const forgetting = (async () => {
			for await (const event of ctx.event.subscribe({ types: ["session.deleted"], signal: closing.signal }))
				if (event.type === "session.deleted") await store.forget(event.data.sessionID)
		})()
		forgetting.catch((problem) => {
			if (!closing.signal.aborted) console.error("canvas: the canvases of deleted conversations stay:", problem)
		})
		const exists = async (sessionID: string) => {
			try {
				await ctx.session.get({ sessionID } as Parameters<typeof ctx.session.get>[0])
				return true
			} catch (problem) {
				if ((problem as { _tag?: string })._tag === "SessionNotFoundError") return false
				throw problem
			}
		}
		store.forgetUnless(exists).catch((problem) => {
			if (!closing.signal.aborted) console.error("canvas: canvases of conversations deleted earlier may stay:", problem)
		})
		return () => closing.abort()
	},
}

export default plugin
