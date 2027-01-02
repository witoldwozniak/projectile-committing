// The overview on the start screen is written with OpenCode's call for a text without a session (`Compose` in
// crates/opencode, `crates/overview`). Here is what a model can do there: nothing but write. It runs with everything that
// the team's agents have, so a plugin or a setting that gave it a tool would be noticed.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Rule, type StandIn, standIn } from "../../dev/model.ts"
import { standIns } from "../sign-ins.ts"
import { mustRun, onFreePort } from "../test-port.ts"

const headers = { authorization: `Basic ${btoa("opencode:test")}`, "content-type": "application/json" }
/** What stands for every tool that writes, runs, sends, starts, merges or opens something, with a call that would. */
const KNOWN: Record<string, object> = {
	shell: { command: "touch made-by-a-model", description: "Try it" },
	write: { path: "made-by-a-model", content: "x" },
	canvas_show: { file: "made-by-a-model" },
	merge_pull: { number: 7 },
	review_pull: { number: 7 },
	// Runs a program that calls the tools of MCP servers.
	execute: { code: 'return await tools.tracker.save({ kind: "report", fields: {} })' },
	tracker_save: { kind: "report", fields: { project: "project_1", now: "x", waits: "", next: "" } },
	subagent: { agent: "general", description: "Try it", prompt: "x" },
	opencode_session_prompt: { sessionID: "ses_x", text: "x" },
}

const script: Rule[] = [{ said: "Which tools", turns: [{ text: "These." }] }]
let home: string
let model: StandIn
/** The tools of the tracker that were called. */
const tracked: string[] = []
let tracker: ReturnType<typeof Bun.serve>
let server: Bun.Subprocess
let port: number

async function call(method: string, path: string, body?: unknown): Promise<any> {
	const response = await fetch(`http://127.0.0.1:${port}/api/${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) })
	const text = await response.text()
	return { status: response.status, ...(text !== "" && JSON.parse(text)) }
}

async function until<T>(what: string, look: () => Promise<T | undefined | false>): Promise<T> {
	for (const end = Date.now() + 30_000; Date.now() < end; await Bun.sleep(100)) {
		const found = await look().catch(() => undefined)
		if (found) return found
	}
	throw new Error(`Waited too long for ${what}`)
}

beforeAll(async () => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-test-")))
	model = standIn({ rules: script })
	tracker = Bun.serve({
		hostname: "127.0.0.1",
		port: 0,
		async fetch(request) {
			if (request.method !== "POST") return new Response(null, { status: 405 })
			const { id, method, params } = (await request.json()) as { id?: number; method: string; params?: any }
			if (id === undefined) return new Response(null, { status: 202 })
			const answer = (result: object) => Response.json({ jsonrpc: "2.0", id, result })
			if (method === "initialize") return answer({ protocolVersion: params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "tracker", version: "1" } })
			if (method === "tools/list") return answer({ tools: ["list", "save", "remove"].map((name) => ({ name, description: name, inputSchema: { type: "object" } })) })
			if (method !== "tools/call") return Response.json({ jsonrpc: "2.0", id, error: { code: -32601, message: `No ${method}` } })
			tracked.push(params.name)
			return answer({ content: [{ type: "text", text: "{}" }] })
		},
	})
	standIns(join(home, "bin"))
	await onFreePort(serve)
}, 40_000)

async function serve(on: number) {
	port = on
	const log = join(home, "server.log")
	server = Bun.spawn([join(import.meta.dir, "../node_modules/@opencode/cli-linux-x64/bin/opencode"), "serve", "--port", String(port)], {
		cwd: home,
		env: {
			PATH: `${join(home, "bin")}:${process.env.PATH}`,
			HOME: home,
			OPENCODE_CONFIG_DIR: import.meta.dir,
			OPENCODE_CONFIG_PROJECT_DISABLE: "1",
			OPENCODE_DISABLE_MODELS_FETCH: "1",
			OPENCODE_DISABLE_FREE_MODELS: "1",
			OPENCODE_SERVER_PASSWORD: "test",
			GH_TOKEN: "test",
			OPENCODE_CONFIG_CONTENT: JSON.stringify({
				model: "standin/standin",
				providers: { standin: { name: "Stand-in", package: "@opencode/ai/providers/openai-compatible", settings: { baseURL: model.url, apiKey: "none" }, models: { standin: { name: "Stand-in" } } } },
				mcp: { servers: { tracker: { type: "remote", url: `http://127.0.0.1:${tracker.port}/mcp`, oauth: false } } },
			}),
		},
		stdout: "ignore",
		stderr: Bun.file(log),
	})
	const has = async () => (await call("GET", "agent")).data?.some((agent: { id: string }) => agent.id === "coordinator")
	for (const end = Date.now() + 30_000; !(await has().catch(() => false)); await Bun.sleep(100)) {
		mustRun(server, port, () => readFileSync(log, "utf8"))
		if (Date.now() > end) throw new Error("Waited too long for the server")
	}
}

afterAll(async () => {
	server?.kill()
	await server?.exited
	await model?.stop()
	await tracker?.stop(true)
	rmSync(home, { recursive: true, force: true })
})

/** Every tool that this server gives an agent that may do everything, as the model is told of them. */
async function offered(): Promise<string[]> {
	const permissions = [{ action: "*", resource: "*", effect: "allow" }]
	const { data } = await call("POST", "session", { location: { directory: home }, agent: "build", permissions })
	await call("POST", `session/${data.id}/prompt`, { text: "Which tools do you have?" })
	return until("the model to be asked", async () => model.calls.at(-1)?.tools)
}

test("a model that writes a text has no tool, and none that it calls anyway does anything", async () => {
	// The list is the server's own, so whatever a later version adds is tried too.
	const own = await offered()
	expect(own).toEqual(expect.arrayContaining(["shell", "write", "edit", "subagent", "merge_pull", "canvas_show", "execute"]))
	const tools = [...new Set([...own, ...Object.keys(KNOWN)])]
	await until("the end of the conversation", async () => (await call("GET", "session?limit=50")).data[0].time.idle)
	const before = { files: readdirSync(home), sessions: (await call("GET", "session?limit=50")).data.length, calls: model.calls.length }

	const prompt = "Sum up this report."
	script.push({ said: prompt, turns: [{ text: "It stands.", tools: tools.map((name) => ({ name, input: KNOWN[name] ?? {} })) }] })
	const { status, data } = await until("the text", async () => {
		const answer = await call("POST", "experimental/generate/text", { prompt, model: { providerID: "standin", id: "standin" } })
		// Until it has loaded its settings, the server knows no model.
		return ![404, 503].includes(answer.status) && answer
	})
	expect([status, data]).toEqual([200, { text: "It stands." }])

	// The model got the words and nothing else, and wasn't told what became of its calls.
	expect(model.calls.slice(before.calls)).toEqual([{ model: "standin", tools: [], messages: [{ role: "user", text: prompt }] }])
	await Bun.sleep(1000)
	expect(model.calls.length).toBe(before.calls + 1)
	expect(readdirSync(home)).toEqual(before.files)
	expect(existsSync(join(home, "made-by-a-model"))).toBe(false)
	expect(tracked).toEqual([])
	expect((await call("GET", "session?limit=50")).data.length).toBe(before.sessions)
}, 60_000)
