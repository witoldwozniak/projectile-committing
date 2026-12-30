// An outage of the network ends no work: the run waits, and goes on when the provider answers again.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { answers, Network } from "./network.ts"
import { until, World } from "./stand-ins.ts"

const LIMIT = 90_000
let world: World
let door: ReturnType<typeof Bun.serve> | undefined
let port = 0
let knocks = 0
/** What the stand-in for Claude Code's program goes by. */
let claude = ""

/** Everything the server says to the model goes through here, so that it can be shut. */
function open() {
	door = Bun.serve({
		hostname: "127.0.0.1",
		port,
		idleTimeout: 60,
		async fetch(request) {
			if (request.method === "HEAD") {
				knocks++
				return new Response(null, { status: 404 })
			}
			return fetch(new URL(new URL(request.url).pathname, world.model), { method: request.method, headers: request.headers, body: await request.text() })
		},
	})
	port = door.port!
}
const shut = () => door!.stop(true)

beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.5, knock_after_seconds: [0.5, 1] })
	world.quiet()
	claude = join(world.home, "claude")
	open()
	world.door = `http://127.0.0.1:${port}/v1`
	world.variables.ANTHROPIC_BASE_URL = `http://127.0.0.1:${port}`
	mkdirSync(claude)
	mkdirSync(join(world.home, "bin"), { recursive: true })
	writeFileSync(join(claude, "is.json"), JSON.stringify({ version: "2.1.300", models: { lamp: "claude-lamp-5-1" } }))
	writeFileSync(join(claude, "go"), "")
	writeFileSync(join(world.home, "bin/claude"), `#!/bin/sh\nCLAUDE_STANDIN="${claude}" exec "${process.execPath}" "${join(import.meta.dir, "../claude-names/stand-in.ts")}" "$@"\n`, { mode: 0o755 })
	await world.kill()
	await world.serve()
}, 90_000)
afterAll(async () => {
	await door?.stop(true)
	await world?.stop()
})

const state = async (id: string) => (await world.task(id)).fields.state
const runs = async (session: string) => (await world.active()).includes(session)
const step = { tools: [{ name: "shell", input: { command: "sleep 3", description: "Work" } }] }
const done = { tools: [{ name: "task_end", input: { state: "done", summary: "It is there.", check: "I checked." } }] }

async function begins(name: string) {
	const { folder } = await world.project(name)
	const coordinator = await world.session(folder)
	const goal = `Work on ${name}`
	world.work(goal, step, done, { text: "Bye." })
	await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
	const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
	await until("the command", async () => (await world.steps(fields.session)).length > 0)
	return { id, coordinator, worker: fields.session as string }
}

test("a Worker and a Coordinator wait while the provider can't be reached, and go on when it can", async () => {
	const { id, coordinator, worker } = await begins("outage")
	shut()
	const calls = world.calls.length
	await world.say(coordinator, { text: "I am here." })
	// Longer than the first tries of OpenCode.
	await Bun.sleep(25_000)
	expect([await state(id), await runs(worker), await runs(coordinator), world.calls.length]).toEqual(["working", true, true, calls])
	open()
	await until("the task to be done", async () => (await state(id)) === "done", 10_000)
	await until("the Coordinator's answer", async () => JSON.stringify(await world.messages(coordinator)).includes("I am here."), 10_000)
	expect(knocks).toBeGreaterThan(0)
	expect((await world.events(id)).map(({ what }) => what)).toEqual(["started", "finished"])
}, LIMIT)

test("the user can stop one that waits for the network", async () => {
	const { id, worker } = await begins("stopped")
	shut()
	await Bun.sleep(12_000)
	expect(await runs(worker)).toBe(true)
	const { fields, revision } = await world.task(id)
	await world.save(id, { ...fields, state: "failed" }, revision)
	await until("it to stop", async () => !(await runs(worker)), 5_000)
	const before = (await world.messages(worker)).length
	open()
	await Bun.sleep(3_000)
	expect([await state(id), await runs(worker), (await world.messages(worker)).length]).toEqual(["failed", false, before])
}, LIMIT)

test("a conversation with Claude Code's program waits too, which OpenCode itself never tries again", async () => {
	const { folder } = await world.project("subscription")
	const at = `location%5Bdirectory%5D=${encodeURIComponent(folder)}`
	await until("the sign-in", async () => (await world.call("POST", `integration/claude-agent/connect/external?${at}`, { methodID: "claude-login" })).status === 204)
	await until("its model", async () => (await world.call("GET", `model?${at}`)).data.some((model: any) => model.providerID === "claude-agent"))
	const { id } = (await world.call("POST", "session", { location: { directory: folder }, model: { providerID: "claude-agent", id: "lamp" } })).data
	writeFileSync(join(claude, "away"), "")
	shut()
	await world.call("POST", `session/${id}/prompt`, { text: "Light it" })
	await Bun.sleep(8_000)
	expect(await runs(id)).toBe(true)
	rmSync(join(claude, "away"))
	open()
	await until("the answer", async () => JSON.stringify(await world.messages(id)).includes("The lamp is lit."), 10_000)
	await until("the end", async () => !(await runs(id)))
	expect((await world.info(id)).outcome).toBe("succeeded")
}, LIMIT)

test("only what can't be reached is waited for", async () => {
	const there = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("no", { status: 500 }) })
	expect(await answers(`${there.url}v1/chat`)).toBe(true)
	await there.stop(true)
	expect(await answers(`${there.url}v1/chat`)).toBe(false)
	expect(await answers("http://no-such-host.invalid/v1")).toBe(false)

	const heard: string[] = []
	const network = new Network([0.001], async () => true, async (address) => (heard.push(address), heard.length % 3 === 0))
	network.asks("ses_a", "one", "http://a/v1")
	const gone = { type: "provider.transport", message: "Unable to connect" }
	expect(await network.back("ses_a", "one", gone, 2)).toBe(false)
	expect(await network.back("ses_a", "one", { type: "provider.auth" }, 3)).toBe(false)
	expect(await network.back("ses_b", "one", gone, 3)).toBe(false)
	// Behind the AI SDK nobody knows the address, so OpenCode decides there.
	network.asks("ses_b", "one", "https://ai-sdk.local")
	expect(await network.back("ses_b", "one", gone, 3)).toBe(false)
	network.asks("ses_c", "claude-agent", "https://ai-sdk.local")
	// What the real program said, version 2.1.358.
	for (const [message, is] of [
		["API Error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)", true],
		["API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)", true],
		["API Error: Connection dropped (ECONNRESET)", true],
		["Authentication error · This may be a temporary network issue, please try again", false],
		["Anthropic is overloaded (529). Claude Code exhausted its retries. Try again shortly.", false],
	] as const) expect([message, await network.back("ses_c", "claude-agent", { type: "provider.unknown", message }, 2)]).toEqual([message, is])
	expect(heard).toEqual([])
	expect(await network.back("ses_a", "one", gone, 3)).toBe(true)
	expect(heard).toEqual(["http://a/v1", "http://a/v1", "http://a/v1"])
})
