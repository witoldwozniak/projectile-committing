// The time-out of requests for permission, with a clock that the test moves. With a real server it is in late.test.ts.

import { afterAll, beforeEach, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Asked, type Lapsed, Lapses, Refusal, TICK_MS } from "./lapses.ts"

const LIMIT = 60_000
const folder = mkdtempSync(join(tmpdir(), "projectile-committing-lapses-"))
afterAll(() => rmSync(folder, { recursive: true, force: true }))

let clock: { running: number; day: number }
let stored: Map<string, Lapsed>
let denied: { session: string; request: string; words: string }[]
let heard: { root: string; about: string; allowed: boolean; same: boolean }[]
/** Requests that the user answered before the program could. */
let faster: Set<string>
let alone: Set<string>
let trouble: unknown[]
let meanwhile: (() => Promise<void>) | undefined
let refuses: string | undefined

const make = () =>
	new Lapses({
		limit: () => LIMIT,
		running: () => clock.running,
		now: () => clock.day,
		root: async (session) => session.split("/")[0]!,
		folder: async () => folder,
		deny: async (session, request, words) => {
			await meanwhile?.()
			if (faster.has(request)) return false
			denied.push({ session, request, words })
			return true
		},
		decided: async (root, one, allowed, same) => {
			if (refuses) throw new Error(refuses)
			heard.push({ root, about: one.about, allowed, same })
		},
		isThere: async (root) => !alone.has(root),
		keep: async (id, one) => void (one ? stored.set(id, one) : stored.delete(id)),
		kept: async () => [...stored.values()],
		changed: () => {},
		words: (all) => `nobody answered ${all.length}`,
		problem: (problem) => trouble.push(problem),
	})
let lapses: Lapses

beforeEach(async () => {
	clock = { running: 0, day: 1_800_000_000_000 }
	;[stored, denied, heard, faster, alone, trouble, meanwhile, refuses] = [new Map(), [], [], new Set(), new Set(), [], undefined, undefined]
	lapses = make()
	await lapses.tick()
})

/** Time passes. No window asks for anything meanwhile. */
async function pass(ms: number) {
	for (let left = ms; left > 0; left -= TICK_MS) {
		clock.running += TICK_MS
		clock.day += TICK_MS
		await lapses.tick()
	}
}

let calls = 0
/** An agent wants to run a command: the call begins, and it is asked about. */
function step(command: string, more: { session?: string; message?: string; tool?: string; input?: object; action?: string; resources?: string[] } = {}): Asked {
	const { session = "one", message = `msg_${++calls}`, tool = "shell", input = { command }, resources = [command] } = more
	const action = more.action ?? tool
	const call = { sessionID: session, messageID: message, id: `call_${++calls}` }
	lapses.begins(call, tool, input)
	return { id: `per_${calls}`, sessionID: session, action, resources, source: { messageID: message, id: call.id } }
}
const asks = async (...all: Parameters<typeof step>) => {
	const asked = step(...all)
	await lapses.asked(asked)
	return asked
}
const open = () => lapses.told().denied.map(({ id }) => id)
const callOf = ({ sessionID, source }: Asked) => ({ sessionID, messageID: source!.messageID, id: source!.id })

test("a request that nobody answers is denied after the time, and stands there", async () => {
	const { id } = await asks("git push", { session: "one/helper" })
	expect(lapses.told().waits).toEqual([{ id, until: clock.day + LIMIT }])
	await pass(LIMIT - TICK_MS)
	expect(denied).toEqual([])
	await pass(TICK_MS)
	expect(denied).toEqual([{ session: "one/helper", request: id, words: "nobody answered 1" }])
	expect(lapses.told()).toEqual({ waits: [], denied: [{ id, session: "one/helper", root: "one", action: "shell", about: "git push", why: "", at: clock.day, same: true }] })
	expect(trouble).toEqual([])
})

test("the window is told what the example says", async () => {
	const { told } = await Bun.file(join(import.meta.dir, "../../../format/tasks/requests.json")).json()
	const { session, root, about, at, until } = { ...told.denied[0], ...told.waits[0] }
	const before = lapses.around
	lapses = new Lapses({ ...before, root: async (id) => (id === session ? root : id) })
	await lapses.tick()
	await lapses.asked({ ...step(about, { session }), id: told.denied[0].id })
	await pass(LIMIT)
	await lapses.asked({ ...step("bun publish", { session: "other" }), id: told.waits[0].id })
	const is = lapses.told()
	expect({ waits: is.waits.map((one) => ({ ...one, until })), denied: is.denied.map((one) => ({ ...one, at })) }).toEqual(told)
})

test("the time counts the same whether or not a window is open", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT / 2)
	// One opens, and closes again.
	expect((await lapses.all()).waits).toEqual([{ id, until: clock.day + LIMIT / 2 }])
	await pass(LIMIT / 2 - TICK_MS)
	expect(denied).toEqual([])
	await pass(TICK_MS)
	expect(denied).toHaveLength(1)
	// The next one that opens shows it.
	expect((await lapses.all()).denied.map((one) => one.id)).toEqual([id])
})

test("a clock that jumps and a computer that slept deny nothing early", async () => {
	await asks("git push")
	clock.day += 24 * 3_600_000
	await pass(TICK_MS)
	expect(denied).toEqual([])
	clock.running += 24 * 3_600_000
	await lapses.tick()
	expect(denied).toEqual([])
	clock.day -= 48 * 3_600_000
	await pass(LIMIT - 10 * TICK_MS)
	expect(denied).toEqual([])
	await pass(10 * TICK_MS)
	expect(denied).toHaveLength(1)
})

test("an answer just before counts, and leaves nothing behind", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT - TICK_MS)
	await lapses.answered(id, true)
	await pass(LIMIT)
	expect([denied, open()]).toEqual([[], []])
})

test("an answer in the same moment counts once, and the user's wins", async () => {
	const { id } = await asks("git push")
	faster.add(id)
	// The event of their answer comes while it is being denied, or after it.
	meanwhile = () => lapses.answered(id, true)
	await pass(LIMIT)
	expect([denied, open(), stored.size]).toEqual([[], [], 0])
	meanwhile = undefined
	const late = await asks("git pull")
	faster.add(late.id)
	await pass(LIMIT)
	await lapses.answered(late.id, true)
	expect([denied, open(), stored.size]).toEqual([[], [], 0])
})

test("requests of one message are denied together, when the youngest waited long enough", async () => {
	const first = await asks("git push", { message: "msg_same" })
	await pass(LIMIT / 2)
	const second = await asks("git fetch", { message: "msg_same" })
	const other = await asks("ls", { session: "two" })
	await pass(LIMIT / 2)
	expect(denied).toEqual([])
	expect(new Set(lapses.told().waits.map(({ until }) => until)).size).toBe(1)
	await pass(LIMIT / 2)
	expect(denied.map(({ request }) => request).sort()).toEqual([first.id, other.id].sort())
	expect(open().sort()).toEqual([first.id, second.id, other.id].sort())
})

test("one of them that the user allowed isn't said to be denied", async () => {
	const first = await asks("git push", { message: "msg_same" })
	const second = await asks("git fetch", { message: "msg_same" })
	await pass(LIMIT - TICK_MS)
	await lapses.answered(first.id, true)
	await pass(TICK_MS)
	expect(denied.map(({ request }) => request)).toEqual([second.id])
	expect(open()).toEqual([second.id])
})

test("a yes afterwards counts once, in that conversation and for that step", async () => {
	const { id } = await asks("git push", { session: "one/helper" })
	await pass(LIMIT)
	await lapses.answer(id, true)
	expect(heard).toEqual([{ root: "one", about: "git push", allowed: true, same: true }])
	expect(open()).toEqual([])
	for (const other of [step("git push --force"), step("git push", { session: "two" }), step("git push", { input: { command: "git push", background: true } }), step("git push", { action: "external_directory", resources: ["/"] })]) expect(await lapses.judge(other)).toBeUndefined()
	const again = step("git push", { input: { command: "git push", description: "In other words" } })
	expect(await lapses.judge(again)).toBe("allow")
	// It is asked about in parts, and another call doesn't get it too.
	expect(await lapses.judge(again)).toBe("allow")
	expect(await lapses.judge(step("git push"))).toBeUndefined()
	lapses.ends(callOf(again))
	expect(await lapses.judge(step("git push"))).toBeUndefined()
	expect(lapses.answer(id, true)).rejects.toThrow(Refusal)
})

test("a yes that nobody used in time is over", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	await lapses.answer(id, true)
	await pass(LIMIT + TICK_MS)
	expect(await lapses.judge(step("git push"))).toBeUndefined()
})

test("a file that the command names and that changed since is asked about anew", async () => {
	mkdirSync(join(folder, "tools"), { recursive: true })
	for (const [script, command] of [["run.sh", "bash run.sh"], ["tools/go.sh", "cd tools && ./go.sh"]] as const) {
		const write = (text: string) => writeFileSync(join(folder, script), text)
		const late = async () => {
			write("echo one")
			const { id } = await asks(command)
			await pass(LIMIT)
			return id
		}
		// Before the yes,
		let id = await late()
		write("rm -r .")
		await lapses.answer(id, true)
		expect(heard.at(-1)).toMatchObject({ allowed: true, same: false })
		expect(await lapses.judge(step(command))).toBeUndefined()
		// and after it.
		id = await late()
		await lapses.answer(id, true)
		expect(heard.at(-1)).toMatchObject({ allowed: true, same: true })
		write("rm -r .")
		expect(await lapses.judge(step(command))).toBeUndefined()
		write("echo one")
		expect(await lapses.judge(step(command))).toBeUndefined()
	}
})

test("what isn't shown as a whole is asked about once more", async () => {
	const edit = { tool: "edit", resources: ["a.md"], input: { path: "a.md", oldString: "a", newString: "b" } }
	const all = [
		await asks("", edit),
		await asks(`echo ${"x".repeat(5000)}`),
		await asks("", { tool: "execute", action: "shell", resources: ["ls"], input: { code: "whatever()" } }),
		await asks("", { tool: "automation_create", action: "shell", resources: ["ls"], input: { name: "Each hour" } }),
	]
	await pass(LIMIT)
	for (const { id } of all) expect(lapses.told().denied.find((one) => one.id === id)?.same).toBe(false)
	await lapses.answer(all[0]!.id, true)
	expect(heard).toEqual([{ root: "one", about: expect.stringContaining("a.md"), allowed: true, same: false }])
	expect(await lapses.judge(step("", edit))).toBeUndefined()
})

test("everything about a step is shown, also what stands beside the command", async () => {
	await asks("npm publish", { input: { command: "npm publish", workdir: "/elsewhere", background: true, timeout: 5 } })
	await pass(LIMIT)
	expect(lapses.told().denied[0]!.about).toBe('npm publish\n{"workdir":"/elsewhere","background":true}')
})

test("the same again is refused at once while the user is away, and asked about when they are back", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	expect(await lapses.judge(step("git push"))).toEqual({ deny: "nobody answered 1" })
	expect(await lapses.judge(step("git fetch"))).toBeUndefined()
	await pass(TICK_MS)
	lapses.back()
	expect(await lapses.judge(step("git push"))).toBeUndefined()
	// Then it stands there as a request, and not twice.
	await asks("git push")
	expect(open()).toEqual([])
	expect(stored.has(id)).toBe(false)
})

test("no puts it away, and nothing is allowed", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	await lapses.answer(id, false)
	expect(heard).toEqual([{ root: "one", about: "git push", allowed: false, same: false }])
	expect([open(), stored.size]).toEqual([[], 0])
	expect(await lapses.judge(step("git push"))).toBeUndefined()
})

test("an agent that can't go on leaves the line where it was, and has no yes", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	refuses = "Its task was ended."
	expect(lapses.answer(id, true)).rejects.toThrow("Its task was ended.")
	await Bun.sleep(20)
	expect([open(), stored.size]).toEqual([[id], 1])
	expect(await lapses.judge(step("git push"))).toBeUndefined()
})

test("after a restart the line is there, and a yes has the agent ask once more", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	lapses = make()
	expect((await lapses.all()).denied).toMatchObject([{ id, about: "git push", same: false }])
	await lapses.answer(id, true)
	expect(heard).toMatchObject([{ allowed: true, same: false }])
	expect(await lapses.judge(step("git push"))).toBeUndefined()
})

test("what nobody can answer any more goes", async () => {
	const waits = await asks("git push")
	lapses.ended("one")
	expect(lapses.told().waits).toEqual([])
	await pass(LIMIT)
	expect([denied, open()]).toEqual([[], []])
	void waits
	const { id } = await asks("git push", { session: "two" })
	await pass(LIMIT)
	expect(open()).toEqual([id])
	alone.add("two")
	await lapses.look()
	expect([open(), stored.size]).toEqual([[], 0])
})
