// The tool with a stand-in for the program that delivers, which says what the real one says (crates/delivery/format). Nothing here asks
// a program of Claude or ChatGPT.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs"
import { createServer, type Server, type Socket } from "node:net"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { rules } from "../tasks/modes.ts"
import { World } from "../tasks/stand-ins.ts"
import { ask, type Looked } from "./ask.ts"
import { words } from "./words.ts"

const format = (file: string) => JSON.parse(readFileSync(join(import.meta.dir, "../../../crates/delivery/format", file), "utf8")) as any[]
const LINES = format("told.json")
const EXAMPLE = LINES.find((line) => line.looked).looked as Looked
const MINUTE = 60_000
const HOUR = 60 * MINUTE
/** Two hours before the first limit of the example resets. */
const NOW = EXAMPLE.plans![0]!.limits[0]!.renews! - 2 * HOUR
const PERSONAL = /@|example\.com|sk-|\/home\/|lamp/

test("each limit has the name that the app shows, what is used, when it resets and how old that is", () => {
	const said = words({ ...EXAMPLE, missing: undefined }, NOW)
	expect(said).toContain("Stand-in Pro, read 3 minutes ago:\n- 5 hours: used up, nothing is left. Resets at ")
	expect(said).toMatch(/Resets at \d{4}-\d\d-\d\d \d\d:\d\d, in 2 hours\.\n- Week: 42% used\. Resets at [-\d]+ [:\d]+, in 5 days\.\n/)
	expect(said).not.toContain("OLD")
	expect(said).not.toContain("unknown")
})

test("a limit that isn't used up is never said to be, and one without a number has none", () => {
	const all = { limits: [{ name: "Week", percent: 99.7, used_up: false }, { name: "Month", used_up: false }], name: "Pond" }
	const said = words({ plans: [all, { name: "Reed", limits: [] }], age: 0 }, NOW)
	expect(said).toContain("Pond, read less than a minute ago:\n- Week: 99% used. The provider doesn't say when it resets.\n- Month: unknown, the provider gives no number.")
	expect(said).toContain("Reed, read less than a minute ago:\n- The provider doesn't tell its limits, so they are unknown.")
	expect(said).not.toMatch(/\b0%/)
})

test("a plan that can't be read is said, with the reason in plain words", () => {
	const said = words(EXAMPLE, NOW)
	expect(said).toContain("- Week: 42% used.")
	expect(said).toContain("Couldn't be read, which doesn't mean that nothing is used:\n- ChatGPT: unknown, because its program gave an error instead.\n- Claude: unknown, because its program didn't answer in time.")
	expect(words({ refused: "The agents aren't there yet." }, NOW)).toStartWith("Nothing is known of the limits. That doesn't mean that nothing is used.\n- All plans: unknown, because the app is still starting.")
	expect(words({ plans: [], age: 0 }, NOW)).toContain("No subscription is known")
})

test("an old answer is said to be old, and a number from before a reset isn't given at all", () => {
	const late = words({ ...EXAMPLE, missing: undefined, age: 3 * HOUR }, NOW + 3 * HOUR)
	expect(late).toStartWith("These are OLD numbers, from 3 hours ago.")
	expect(late).toMatch(/- 5 hours: unknown\. It was reset at [-\d]+ [:\d]+, and what was used since hasn't been read yet\./)
	expect(late).toContain("Stand-in Pro, read 3 hours ago:")
	const failed = words({ ...EXAMPLE, missing: undefined, age: 6 * MINUTE, refused: "claude ended without an answer." }, NOW)
	expect(failed).toStartWith("These are OLD numbers, from 6 minutes ago. What was used since isn't in them. They couldn't be read again:\n- Claude: unknown, because its program ended without an answer.")
})

test("nothing personal comes out of a reason or a name", () => {
	const secret = "lamp@example.com with sk-ant-0123456789abcdef0123456789 in /home/lamp"
	const lines = [
		`The limits of OpenCode Go couldn't be read: ${secret}`, `Claude Code didn't say its limits: 401 ${secret}`, `Codex didn't say its limits: ECONNREFUSED ${secret}`, `codex didn't start: ${secret}.`, `claude didn't listen: ${secret}.`,
		"Codex said its limits in a way this app doesn't understand. Another version of it may be needed.", `/home/lamp/.local/state can't be made: ${secret}.`, secret,
	]
	for (const text of [...lines, lines.join("\n"), lines.join("\n\n")])
		for (const looked of [{ refused: text }, { ...EXAMPLE, missing: text }, { ...EXAMPLE, refused: text, missing: text }]) expect(words(looked, NOW)).not.toMatch(PERSONAL)
	expect(words({ ...EXAMPLE, missing: lines.join("\n") }, NOW)).toContain("- Claude: unknown, because its program gave an error instead. It sounds like a sign-in that doesn't hold any more.\n- ChatGPT: unknown, because its program gave an error instead. It sounds like its service can't be reached.")
	const named = (name: string) => words({ plans: [{ name, limits: [{ name, percent: 1, used_up: false }] }], age: 0 }, NOW)
	for (const name of ["lamp@example.com", "sk-ant-0123456789abcdef0123456789", "lamp\nlamp", "lamp ".repeat(20)]) expect(named(name)).not.toMatch(PERSONAL)
	expect(named("Week (Small model)")).toContain("- Week (Small model): 1% used.")
})

/** Says what every window hears first, and answers all who asked with `looked`, once as many as `together` did. */
class Delivery {
	readonly asked: string[] = []
	looked: unknown = EXAMPLE
	together = 1
	readonly #server: Server
	#wait: Socket[] = []

	constructor(readonly path: string) {
		this.#server = createServer((socket) => {
			for (const line of ["alive", ...LINES.filter((line) => !line.looked)]) socket.write(`${JSON.stringify(line)}\n`)
			socket.on("error", () => {})
			socket.on("data", (data) => {
				this.asked.push(data.toString())
				this.#wait.push(socket)
				if (this.#wait.length < this.together) return
				const line = Buffer.from(`${typeof this.looked === "string" ? this.looked : JSON.stringify({ looked: this.looked })}\n`)
				for (const one of this.#wait.splice(0)) {
					one.write(line.subarray(0, 20))
					setTimeout(() => one.write(line.subarray(20)), 20)
				}
			})
		}).listen(path)
	}

	stop() {
		this.#server.close()
	}
}

test("without that program, or without its answer, an error says so", async () => {
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-usage-"))
	const never = new AbortController().signal
	const path = join(folder, "delivery.sock")
	try {
		await expect(ask(path, never)).rejects.toThrow("isn't running")
		await expect(ask(join(folder, "long".repeat(40), "delivery.sock"), never)).rejects.toThrow("isn't running")
		const delivery = new Delivery(path)
		delivery.together = 2
		await expect(ask(path, never, 300)).rejects.toThrow("didn't answer in time")
		await expect(ask(path, AbortSignal.abort())).rejects.toThrow("was stopped")
		delivery.together = 1
		delivery.looked = "lamp@example.com"
		const why = await ask(path, never).catch((problem) => problem.message)
		expect(why).toContain("can't be understood")
		expect(why).not.toMatch(PERSONAL)
		delivery.stop()
	} finally {
		rmSync(folder, { recursive: true, force: true })
	}
})

test("the program is reached in a folder with a long path", async () => {
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-usage-"))
	const long = join(folder, "long".repeat(40))
	mkdirSync(long)
	const cwd = process.cwd()
	try {
		// The stand-in gets there by its short name.
		process.chdir(long)
		const delivery = new Delivery("delivery.sock")
		process.chdir(cwd)
		expect(await ask(join(long, "delivery.sock"), new AbortController().signal)).toEqual(EXAMPLE)
		delivery.stop()
	} finally {
		process.chdir(cwd)
		rmSync(folder, { recursive: true, force: true })
	}
})

let world: World
let delivery: Delivery
beforeAll(async () => {
	world = await World.start()
	delivery = new Delivery(world.data("delivery.sock"))
}, 60_000)
afterAll(async () => {
	delivery?.stop()
	await world?.stop()
})

test("the Coordinator calls it twice at once and gets both answers, without a question to the user", async () => {
	const { folder } = await world.project("looks")
	const session = await world.session(folder)
	// Neither is answered before both have asked.
	delivery.together = 2
	const twice = { name: "usage_look", input: {} }
	await world.say(session, { tools: [twice, twice] })
	const all = async () => (await world.steps(session)).filter(({ state }) => state.status === "completed")
	for (let tries = 0; tries < 200 && (await all()).length < 2; tries++) await Bun.sleep(100)
	const said = (await all()).map(({ state }) => JSON.stringify(state))
	expect(said).toHaveLength(2)
	for (const one of said) {
		expect(one).toContain("Stand-in Pro, read 3 minutes ago:")
		expect(one).not.toMatch(/@|example\.com/)
	}
	// What goes out is the same whatever the agent writes.
	expect(delivery.asked.splice(0)).toEqual(['"limits"\n', '"limits"\n'])
	delivery.together = 1
	await world.idle(session)
}, 60_000)

test("only the Coordinator has it, also where a Worker may do everything", async () => {
	const { folder } = await world.project("roles")
	for (const [role, has] of [["coordinator", true], ["builder", false], ["reviewer", false], ["build", false]] as const) {
		const session = await world.session(folder, role, { permissions: rules("full_access", await world.rulesOf(folder, role)) })
		const before = world.calls.length
		const answer = await world.use(session, "usage_look", {})
		expect([role, world.calls.slice(before).some(({ tools }) => tools.includes("usage_look"))]).toEqual([role, has])
		expect([role, answer.includes("Stand-in Pro")]).toEqual([role, has])
		expect([role, delivery.asked.splice(0).length]).toEqual([role, has ? 1 : 0])
	}
}, 120_000)
