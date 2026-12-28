// A stand-in for a model: an OpenAI-compatible chat endpoint. A script says what it answers, so a test decides each
// reply and each tool call and costs nothing. Without a script, words in the last message decide (`byWords`).
//
//   bun dev/model.ts [--port 4555] [--script script.json]
//
// How a script looks is in `Script` below, and how it is used in dev/README.md. A test in TypeScript imports `standIn`
// instead of starting this file.

/** What the model answers to one call. The parts come in this order. */
export interface Turn {
	/** Thoughts before the answer. */
	think?: string
	text?: string
	/** The tools to call. OpenCode runs them, then calls the model again. */
	tools?: { name: string; input: unknown }[]
	/** Refuses the call, with this HTTP status, in place of all of the above. */
	fail?: { status: number; message: string }
	/** Milliseconds before the first piece. */
	wait?: number
	/** Milliseconds between two pieces of text. */
	pace?: number
}

/** Answers calls. A call takes the first rule that fits it. */
export interface Rule {
	/** The name of the model that is called. */
	model?: string
	/** Words that have to be in what the user said last, whatever the tools answered since. */
	said?: string
	/** Words that have to be anywhere in the instructions of the agent, such as the name of its role. */
	system?: string
	/** One for each call in a row that this rule answers. After the last one the rule doesn't fit any more. */
	turns: Turn[]
	/** Starts again with the first turn for each new message of the user. */
	again?: boolean
}

export interface Script {
	rules: Rule[]
	/** What a call gets that no rule fits: it fails, which is the default, or what the words in it ask for. */
	otherwise?: "fail" | "words"
	/** The title that every conversation gets. OpenCode asks for one with a call of its own, which no rule sees. */
	title?: string
}

/** A call as it came, for a test to look at. */
export interface Call {
	model: string
	effort?: string
	/** The names of the tools on offer. */
	tools: string[]
	messages: { role: string; text: string }[]
}

interface Said {
	role: string
	content?: string | { text?: string }[] | null
}

const text = ({ content }: Said) => (typeof content === "string" ? content : (content ?? []).map((part) => part.text ?? "").join("\n"))

/** The turn for a call that no script decides. What the last message says decides it:
 *   "show FILE [right|left|above|below|instead|whole [of PANE]] [line A-B]", "close [PANE]"   changes the canvas
 *   "run"       asks for the shell tool              "ask"   asks the person a question
 *   "subagent"  starts a thread that runs a shell command
 *   "slow"      a long reply, to stop                anything else: a fixed reply */
export function byWords({ messages, tools }: Call): Turn {
	const last = messages.at(-1)
	const said = last?.text ?? ""
	const words = said.toLowerCase()
	if (last?.role === "tool") return { text: `The tool answered:\n\n> ${said.slice(0, 300).replaceAll("\n", "\n> ")}\n` }
	const call = (name: string, input: unknown): Turn => ({ tools: [{ name, input }] })
	if (tools.length > 0) {
		const shown = said.match(/show (\S+)(?: (right|left|above|below|instead|whole)(?: of (\d+))?)?(?: line (\d+)-(\d+))?/)
		if (shown && tools.includes("canvas_show")) {
			const [, file, place, pane, line, end] = shown
			return call("canvas_show", { file, ...(place && { place }), ...(pane && { pane }), ...(line && { line: Number(line), end_line: Number(end) }) })
		}
		const pane = words.split(" ")[1]
		if (words.startsWith("close")) return call("canvas_close", pane ? { pane } : {})
		if (words.includes("subagent") && !words.includes("please run it"))
			return call("subagent", { agent: "general", description: "Run a command", prompt: "please run it" })
		if (words.includes("run")) return call("shell", { command: "echo hello > made-by-agent.txt && cat made-by-agent.txt", description: "Write a file" })
		if (words.includes("ask"))
			return call("question", {
				questions: [
					{ header: "Color", question: "Which color should the button have?", options: [{ label: "Blue", description: "Like the rest" }, { label: "Red", description: "It stands out" }] },
					{ header: "Places", question: "Where should it go?", multiple: true, options: [{ label: "Top", description: "In the header" }, { label: "Bottom", description: "Above the footer" }] },
				],
			})
	}
	if (words.includes("slow")) return { text: "One more line of a long reply.\n\n".repeat(60) }
	return {
		text: 'Hello from the stand-in model.\n\nThis reply came **live** through OpenCode server:\n\n- streamed in small pieces\n- drawn by our own Rune app\n\n```rust\nfn main() { println!("it works"); }\n```\n\nMore at [the Rune repository](https://github.com/anomalyco/rune).\n',
	}
}

/** Takes the turns of a script in their order. */
class Player {
	/** The next turn of each rule, and the message of the user that it answers. */
	readonly #at = new Map<Rule, { turn: number; about: string }>()

	constructor(readonly script: Script) {}

	next(call: Call): Turn {
		const users = call.messages.filter((message) => message.role === "user")
		const said = users.at(-1)?.text ?? ""
		const system = call.messages.filter((message) => message.role === "system" || message.role === "developer")
		// Which message of the user it is about. The same words can come twice.
		const about = `${users.length} ${said}`
		for (const rule of this.script.rules) {
			if (rule.model !== undefined && rule.model !== call.model) continue
			if (rule.said !== undefined && !said.includes(rule.said)) continue
			if (rule.system !== undefined && !system.some((message) => message.text.includes(rule.system!))) continue
			const before = this.#at.get(rule)
			const at = before && !(rule.again && before.about !== about) ? before.turn : 0
			const turn = rule.turns[at]
			if (!turn) continue
			this.#at.set(rule, { turn: at + 1, about })
			return turn
		}
		if (this.script.otherwise === "words") return byWords(call)
		const message = `No rule of the script fits this call: ${JSON.stringify({ model: call.model, said })}`
		console.error(message)
		return { fail: { status: 400, message } }
	}
}

/** Checks what a file says, so that a slip in it is said at the start and not met as an odd answer. */
export function check(script: unknown): Script {
	const wrong = (what: string) => new Error(`The script is wrong: ${what}`)
	const only = (thing: object, allowed: string[], where: string) => {
		for (const key of Object.keys(thing)) if (!allowed.includes(key)) throw wrong(`${where} has an unknown key "${key}"`)
	}
	if (typeof script !== "object" || script === null || !("rules" in script) || !Array.isArray(script.rules)) throw wrong('it needs a list "rules"')
	only(script, ["rules", "otherwise", "title"], "it")
	if ("otherwise" in script && !["fail", "words"].includes(script.otherwise as string)) throw wrong('"otherwise" is "fail" or "words"')
	for (const [at, rule] of script.rules.entries()) {
		only(rule, ["model", "said", "system", "turns", "again"], `rule ${at}`)
		if (!Array.isArray(rule.turns) || rule.turns.length === 0) throw wrong(`rule ${at} needs "turns"`)
		for (const turn of rule.turns) {
			only(turn, ["think", "text", "tools", "fail", "wait", "pace"], `a turn of rule ${at}`)
			for (const tool of turn.tools ?? []) if (typeof tool.name !== "string" || !("input" in tool)) throw wrong(`a tool of rule ${at} needs "name" and "input"`)
		}
	}
	return script as Script
}

export interface StandIn {
	/** What `baseURL` is in OpenCode's settings. */
	url: string
	/** Every call so far. */
	calls: Call[]
	stop(): Promise<void>
}

/** Starts the stand-in. Without a port it takes a free one. */
export function standIn(script: Script = { rules: [], otherwise: "words" }, port = 0): StandIn {
	const player = new Player(check(script))
	const name = script.title ?? "Stand-in chat"
	const calls: Call[] = []
	let steps = 0
	const server = Bun.serve({
		hostname: "127.0.0.1",
		port,
		idleTimeout: 60,
		async fetch(request) {
			if (!new URL(request.url).pathname.endsWith("/chat/completions")) return Response.json({ object: "list", data: [] })
			const body = (await request.json()) as {
				model: string
				stream?: boolean
				reasoning_effort?: string
				tools?: { function: { name: string } }[]
				messages: Said[]
			}
			const base = { id: "standin", object: "chat.completion.chunk", created: 1, model: body.model }
			if (!body.stream) {
				const message = { role: "assistant", content: name }
				const usage = { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 }
				return Response.json({ ...base, object: "chat.completion", choices: [{ index: 0, message, finish_reason: "stop" }], usage })
			}
			const call: Call = {
				model: body.model,
				...(body.reasoning_effort !== undefined && { effort: body.reasoning_effort }),
				tools: (body.tools ?? []).map((tool) => tool.function.name),
				messages: body.messages.map((message) => ({ role: message.role, text: text(message) })),
			}
			const title = call.messages[0]?.text.includes("Reply with a title for it") ?? false
			if (!title) calls.push(call)
			const turn: Turn = title ? { text: name } : player.next(call)
			if (turn.fail) return Response.json({ error: { message: turn.fail.message } }, { status: turn.fail.status })
			const pace = turn.pace ?? 60
			const encoder = new TextEncoder()
			const pieces = async function* () {
				const chunk = (delta: object, finish_reason: string | null = null) =>
					encoder.encode(`data: ${JSON.stringify({ ...base, choices: [{ index: 0, delta, finish_reason }] })}\n\n`)
				if (turn.wait) await Bun.sleep(turn.wait)
				yield chunk({ role: "assistant", content: "" })
				for (const [key, words] of [["reasoning_content", turn.think], ["content", turn.text]] as const)
					for (const piece of words?.match(/[\s\S]{1,12}/g) ?? []) {
						yield chunk({ [key]: piece })
						await Bun.sleep(pace)
					}
				const tools = turn.tools ?? []
				for (const [index, { name, input }] of tools.entries())
					yield chunk({ tool_calls: [{ index, id: `call_${++steps}`, type: "function", function: { name, arguments: JSON.stringify(input) } }] })
				const usage = { prompt_tokens: 10, completion_tokens: 40, total_tokens: 50 }
				const end = { ...base, choices: [{ index: 0, delta: {}, finish_reason: tools.length > 0 ? "tool_calls" : "stop" }], usage }
				yield encoder.encode(`data: ${JSON.stringify(end)}\n\ndata: [DONE]\n\n`)
			}
			const all = pieces()
			const stream = new ReadableStream<Uint8Array>({
				async pull(controller) {
					const { done, value } = await all.next()
					if (done) controller.close()
					else controller.enqueue(value)
				},
			})
			return new Response(stream, { headers: { "content-type": "text/event-stream" } })
		},
	})
	return { url: `http://127.0.0.1:${server.port}/v1`, calls, stop: () => server.stop(true) }
}

if (import.meta.main) {
	const args = process.argv.slice(2)
	const given: Record<string, string> = {}
	while (args.length > 0) {
		const [name, value] = args.splice(0, 2)
		if (!["--port", "--script"].includes(name!) || value === undefined) {
			console.error("Usage: bun dev/model.ts [--port 4555] [--script script.json]")
			process.exit(1)
		}
		given[name!] = value
	}
	const script = given["--script"] === undefined ? undefined : check(await Bun.file(given["--script"]).json())
	const model = standIn(script, Number(given["--port"] ?? 4555))
	console.log(`stand-in model on ${model.url}`)
}
