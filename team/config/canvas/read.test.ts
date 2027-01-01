// An agent reads a terminal that the user shares: OpenCode's server with a real terminal, and a stand-in for the model. What the
// window does is in crates/display/src/share.rs.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { type Rule, type StandIn, standIn } from "../../../dev/model.ts"
import { TestServer } from "../test-server.ts"

const LIMIT = 40_000
const rules: Rule[] = []
let model: StandIn
let server: TestServer

beforeAll(async () => {
	model = standIn({ rules, title: "Lamps" })
	const provider = { name: "Stand-in", package: "@opencode/ai/providers/openai-compatible", settings: { baseURL: model.url, apiKey: "none" }, models: { standin: { name: "Stand-in" } } }
	server = await TestServer.start({ model: "standin/standin", providers: { standin: provider } })
}, LIMIT)
afterAll(async () => {
	await server?.stop()
	await model?.stop()
})

async function until<T>(what: string, look: () => Promise<T | undefined | false> | T | undefined | false): Promise<T> {
	for (const end = Date.now() + 15_000; Date.now() < end; await Bun.sleep(50)) {
		const found = await look()
		if (found) return found
	}
	throw new Error(`Waited too long for ${what}`)
}

const post = async (path: string, body: object) => ((await (await server.call("POST", path, body)).json()) as { data: any }).data
async function rpc(method: string, input: object) {
	const answer = await server.call("POST", `rpc/command-center.canvas/${method}?location%5Bdirectory%5D=${encodeURIComponent(server.home)}`, { input })
	return ((await answer.json()) as { output: any }).output
}

/** A conversation whose agent may do everything. */
const conversation = async (): Promise<string> =>
	(await post("session", { location: { directory: server.home }, agent: "build", permissions: [{ action: "*", resource: "*", effect: "allow" }] })).id

let asks = 0
/** What the agent of `session` hears when it uses a tool. */
async function uses(session: string, name: string, input: object): Promise<string> {
	const said = `Try number ${++asks}.`
	rules.push({ said, turns: [{ tools: [{ name, input }] }, { text: "Done." }] })
	await post(`session/${session}/prompt`, { text: said })
	const answered = await until("the answer of the tool", () => model.calls.find(({ messages }) => messages.at(-1)?.role === "tool" && messages.some(({ text }) => text.includes(said))))
	return answered.messages.at(-1)!.text
}

/** A terminal of `session`, on its display, with a window that is attached to it. */
async function terminal(session: string, name: string, line: string) {
	const { id } = await post(`experimental/session/${session}/terminal`, { title: name, command: "sh", args: ["-c", `${line}; exec cat`], cwd: server.home, env: {} })
	const canvas = await rpc("show", { session, item: { kind: "terminal", name }, beside: false })
	await rpc("terminal", { session, tab: canvas.sides[0].open, id })
	const window = server.socket(`experimental/persistent-pty/${id}/connect?input_protocol=1&attachment_id=${name.replace(" ", "-")}`)
	window.binaryType = "arraybuffer"
	let shown = ""
	window.onmessage = ({ data }) => void (shown += typeof data === "string" ? "" : new TextDecoder().decode(data))
	await until(`${name} to be attached`, () => shown.includes("ready"))
	return {
		id: id as string,
		/** As a click into it: this is the one that is used now. */
		use: () => window.send(new Uint8Array([0, 0, 80, 0, 24])),
		close: () => window.close(),
	}
}

test("the agent reads the terminal that the user shares, and no other one", async () => {
	const [session, other] = [await conversation(), await conversation()]
	const first = await terminal(session, "Terminal 1", "seq -f 'number %g.' 300; printf '\\033[31mred\\033[0m lamp\\nready\\n'")
	const second = await terminal(session, "Terminal 2", "echo password: harbor; echo ready")
	second.use()

	const no = await uses(session, "canvas_read", { tab: "1" })
	expect(no).toContain("isn't shared with you")
	expect(no).not.toContain("lamp")

	expect((await rpc("share", { session, terminal: first.id, how: "start" })).shared).toEqual([{ terminal: first.id, wanted: 0 }])
	// The second one was used last, so the window has to use the shared one first.
	const reading = uses(session, "canvas_read", {})
	await until("the window to be asked", async () => (await rpc("read", { session })).shared[0].wanted === 1)
	first.use()
	const got = await reading
	expect(got).toContain("\nred lamp\nready\n---")
	expect([got.includes("number 300."), got.includes("number 200."), got.includes("\u001b"), got.includes("harbor")]).toEqual([true, false, false, false])
	expect(got).toContain("Older lines were left out")
	expect(await uses(session, "canvas_read", { lines: 400 })).toContain("\nnumber 1.\n")

	// Another conversation has nothing of it, also with the terminal's name on its own display.
	await rpc("show", { session: other, item: { kind: "terminal", name: "Terminal 1", id: first.id }, beside: false })
	expect(await uses(other, "canvas_read", {})).toContain("isn't shared with you")

	expect((await rpc("share", { session, terminal: first.id, how: "stop" })).shared).toBeUndefined()
	const ended = await uses(session, "canvas_read", {})
	expect(ended).toContain("shared with you, so you can't read")
	expect(ended).not.toContain("lamp")
	first.close()
	second.close()
}, LIMIT)

test("an agent that may do everything can't share a terminal by itself", async () => {
	const session = await conversation()
	const { id, close } = await terminal(session, "Terminal 1", "echo ready")
	const tools = model.calls.at(-1)?.tools ?? []
	expect(tools).toContain("canvas_read")
	expect(tools.filter((name) => /share/.test(name))).toEqual([])
	const input = JSON.stringify({ input: { session, terminal: id, how: "start" } })
	// Code Mode has an address for the server's own calls, which a released OpenCode refuses, and the server's port wants a password.
	const path = `/api/rpc/command-center.canvas/share?location%5Bdirectory%5D=${encodeURIComponent(server.home)}`
	for (const address of [`opencode://${path}`, `${server.url}${path}`]) {
		const code = `const answer = await fetch(${JSON.stringify(address)}, { method: "POST", headers: { "content-type": "application/json" }, body: ${JSON.stringify(input)} }); return "status " + answer.status`
		expect(await uses(session, "execute", { code })).not.toContain("status 200")
		expect((await rpc("read", { session })).shared).toBeUndefined()
	}
	close()
}, LIMIT)
