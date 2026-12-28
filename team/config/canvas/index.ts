// The OpenCode plugin behind the canvas: the space beside the chat in the window. An agent changes the
// canvas of its own conversation or thread with the tools below. The window reads it, and changes it for the person, over
// the RPC. How a canvas is laid out is in layout.ts, and which files it shows in files.ts.

import type { Plugin } from "@opencode/plugin"
import { inside } from "./files.ts"
import { type Canvas, close, describe, PLACES, type Place, Refusal, resize, show } from "./layout.ts"
import { Store } from "./store.ts"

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
		show: { input: object({ session: text, file: text }), output: layout, errors: refused },
		close: { input: object({ session: text, pane: text }), output: layout, errors: refused },
		resize: {
			input: object({ session: text, split: text, ratio: { type: "number", minimum: 0.05, maximum: 0.95 } }),
			output: layout,
			errors: refused,
		},
	},
	events: { changed: { schema: object({ session: text, canvas: layout }) } },
} as const

function object<P extends Record<string, unknown>>(properties: P) {
	return { type: "object", properties, required: Object.keys(properties), additionalProperties: false } as const
}

const PANE = { type: "string", description: "Number of a pane" } as const

interface ShowInput {
	file: string
	line?: number
	end_line?: number
	place?: Place
	pane?: string
}

const plugin: Plugin.Plugin = {
	id: ID,
	async setup(ctx) {
		const limit = ctx.options.panes
		if (typeof limit !== "number" || !Number.isInteger(limit) || limit < 1)
			throw new Error('canvas: the option "panes" is required, the number of panes that fit on a canvas')
		const directory = ctx.location.directory

		// A caller hears why it was refused. Anything else is a defect here, and OpenCode logs it.
		type Failures = { error: (type: "refused", message: string, data: object) => unknown }
		const told = async (work: Promise<Canvas>, { error }: Failures): Promise<any> => {
			try {
				return await work
			} catch (problem) {
				if (problem instanceof Refusal) throw error("refused", problem.message, {})
				throw problem
			}
		}
		const rpc = await ctx.rpc.register(RPC, {
			read: async (input) => store.read((input as { session: string }).session),
			show: (input, failures) => {
				const { session, file } = input as { session: string; file: string }
				return told(add(session, { file, place: "right" }), failures)
			},
			close: (input, failures) => {
				const { session, pane } = input as { session: string; pane: string }
				return told(store.change(session, (canvas) => close(canvas, pane)), failures)
			},
			resize: (input, failures) => {
				const { session, split, ratio } = input as { session: string; split: string; ratio: number }
				return told(store.change(session, (canvas) => resize(canvas, split, ratio)), failures)
			},
		})
		const store: Store = new Store(ctx.storage, (session, canvas) => rpc.events.emit("changed", { session, canvas }))

		const add = async (session: string, input: ShowInput) => {
			const file = await inside(directory, input.file)
			const { line, end_line: last } = input
			if (last !== undefined && (line === undefined || last < line)) throw new Refusal("`end_line` needs a `line` before it.")
			const lines: [number, number] | undefined = line === undefined ? undefined : [line, last ?? line]
			return store.change(session, (canvas) => show(canvas, { file, ...(lines && { lines }) }, input.place, input.pane, limit))
		}

		await ctx.tool.transform((tools) => {
			tools.add({
				name: "canvas_show",
				description:
					"Shows the person a file of the project on your canvas, the space beside this conversation in their window: a document, code, a picture or a table. The canvas follows the file, so changes to it appear by themselves. Without a place the file fills the canvas, or stays where it is when it's already there.",
				options: { codemode: false },
				input: {
					type: "object",
					properties: {
						file: { ...text, description: "Path of the file" },
						line: { type: "integer", minimum: 1, description: "First line to look at" },
						end_line: { type: "integer", minimum: 1, description: "Last line to look at" },
						place: {
							enum: [...PLACES],
							description:
								"whole: replaces everything on the canvas. instead: replaces one pane. The others put it beside a pane, or beside all of them when you name none.",
						},
						pane: { ...PANE, description: "Number of the pane that `place` is about" },
					},
					required: ["file"],
					additionalProperties: false,
				},
				execute: async (input, context) => ({ content: describe(await add(context.sessionID, input as ShowInput)) }),
			})
			tools.add({
				name: "canvas_close",
				description: "Takes a pane off your canvas, or all of them when you name none. The file stays.",
				options: { codemode: false },
				input: { type: "object", properties: { pane: PANE }, additionalProperties: false },
				execute: async (input, context) => {
					const { pane } = input as { pane?: string }
					return { content: describe(await store.change(context.sessionID, (canvas) => close(canvas, pane))) }
				},
			})
			tools.add({
				name: "canvas_look",
				description: "Says what is on your canvas now. The person can close panes too.",
				options: { codemode: false },
				input: { type: "object", properties: {}, additionalProperties: false },
				execute: async (_, context) => ({ content: describe(await store.read(context.sessionID)) }),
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
