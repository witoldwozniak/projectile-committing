// A Worker that ends its turn while a command of its own still runs in the background, as the shell tool tells it to.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { until, World } from "./stand-ins.ts"

const LIMIT = 90_000
let world: World
beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.3 })
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const done = { tools: [{ name: "task_end", input: { state: "done", summary: "It is lit.", check: "I looked." } }] }
const behind = (command: string) => ({ tools: [{ name: "shell", input: { command, background: true } }] })
const waits = { text: "I wait for the command." }
const state = async (id: string) => (await world.task(id)).fields.state
const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const asked = async (session: string) => (await heard(session)).filter((text) => text.includes("is still open")).length

async function begins(name: string, ...all: (object | "worktree" | "folder")[]) {
	const where = typeof all[0] === "string" ? all.shift() : "folder"
	const turns = all as object[]
	const { folder } = await world.project(name.replaceAll(" ", "-"))
	const coordinator = await world.session(folder)
	world.work(name, ...turns)
	const id = /task_[0-9a-f]+/.exec(await world.use(coordinator, "task_start", { goal: name, where, why: "x" }))![0]
	const worker = (await world.task(id)).fields.session!
	return { id, worker, coordinator, folder }
}

test("a Worker that waits for its command isn't asked, and goes on with the result", async () => {
	const { id, worker } = await begins("Wait for it", behind("sleep 8; echo lit"), waits)
	world.answer("<background-result", done)
	await until("the end", async () => (await state(id)) !== "working", 40_000)
	expect([await state(id), await asked(worker)]).toEqual(["done", 0])
}, LIMIT)

test("once nothing runs any more, a Worker that stops without a word is asked as always", async () => {
	const { id, worker } = await begins("Forget it", behind("sleep 3; echo lit"), waits)
	await until("the end", async () => (await state(id)) !== "working", 40_000)
	expect([await state(id), await asked(worker)]).toEqual(["failed", 2])
	expect((await heard(worker)).findIndex((text) => text.startsWith("<background-result"))).toBeLessThan((await heard(worker)).findIndex((text) => text.includes("is still open")))
}, LIMIT)

test("a Worker whose command ended with OpenCode hears that, and isn't given up for it", async () => {
	// It was asked as often as it may be, and then waits for a good reason.
	world.answer("is still open", waits, behind("sleep 600"), waits)
	const { id, worker } = await begins("Wait in vain", waits)
	await until("the command", async () => (await world.steps(worker)).length === 1)
	await world.idle(worker)
	await Bun.sleep(3000)
	expect([await state(id), await asked(worker)]).toEqual(["working", 2])
	world.answer("OpenCode was ended", done)
	await world.kill()
	await world.serve()
	// The plugin starts with the first folder that is used.
	await world.sessions()
	await until("the end", async () => (await state(id)) !== "working", 40_000)
	expect([await state(id), await asked(worker)]).toEqual(["done", 2])
	expect((await heard(worker)).filter((text) => text.includes("commands in the background have ended with it"))).toHaveLength(1)
}, LIMIT)

test.each([["worktree", 4], ["folder", 2]] as const)("a commit has the count begin anew only where nobody else works: in a %s", async (where, times) => {
	const goal = `Commit in a ${where}`
	world.answers.unshift({ said: "is still open", turns: [waits, { tools: [{ name: "shell", input: { command: "git commit -q --allow-empty -m Lit" } }] }, waits] })
	const { id, worker } = await begins(goal, where, waits)
	await until("the end", async () => (await state(id)) !== "working", 60_000)
	expect((await world.steps(worker)).map(({ state }) => state.status)).toEqual(["completed"])
	expect([await state(id), await asked(worker)]).toEqual(["failed", times])
}, LIMIT)

test("a command that never ends doesn't keep a task open, and the user hears of it", async () => {
	const other = await World.start({ check_every_seconds: 1, look_every_seconds: 0.3, command_minutes: 4 / 60 })
	try {
		other.quiet()
		const { folder } = await other.project("endless")
		const coordinator = await other.session(folder)
		const begin = async (goal: string) => {
			other.answers.unshift({ said: `What to do:\n> ${goal}`, turns: [behind("sleep 600"), waits] })
			const id = /task_[0-9a-f]+/.exec(await other.use(coordinator, "task_start", { goal, where: "folder", why: "x" }))![0]
			return { id, worker: (await other.task(id)).fields.session! }
		}
		const { id, worker } = await begin("Serve it")
		await until("the task to be given up", async () => (await other.task(id)).fields.state === "failed", 60_000)
		const questions = (await other.messages(worker)).filter(({ text }) => text?.includes("> sleep 600"))
		expect(questions).toHaveLength(2)
		const first = (await other.messages(worker)).find(({ type }) => type === "assistant")
		expect(questions[0].time.created - first.time.created).toBeGreaterThan(4000)
		await until("the last event", async () => (await other.events(id)).length === 4)
		expect((await other.events(id)).map(({ what, why }) => [what, why.includes("sleep 600")])).toEqual([["started", false], ["decided", true], ["decided", true], ["failed", true]])
		await until("the Coordinator to hear it", async () => (await other.messages(coordinator)).some(({ description }) => description?.startsWith("Waits: Serve it.")))
		// One that stops the command and says how it went is fine.
		other.answers.unshift({ said: "> sleep 600", turns: [done, { text: "(quiet)" }] })
		const again = await begin("Serve it once more")
		await until("it to be done", async () => (await other.task(again.id)).fields.state === "done", 30_000)
	} finally {
		await other.stop()
	}
}, LIMIT)

test("a Worker that starts one short command after another is asked too, unless it gets on", async () => {
	const other = await World.start({ check_every_seconds: 1, look_every_seconds: 0.3, command_minutes: 4 / 60 })
	try {
		other.quiet()
		const { folder } = await other.project("polls")
		const coordinator = await other.session(folder)
		const begin = async (goal: string, where: string, ...turns: object[]) => {
			// Each result has it look once more.
			other.answers.unshift({ model: "standin", said: `<background-result`, turns: [...turns, behind("sleep 1"), waits] as any, again: true }, { said: "is still open", turns: [behind("sleep 1"), waits], again: true }, { said: `What to do:\n> ${goal}`, turns: [behind("sleep 1"), waits] })
			const id = /task_[0-9a-f]+/.exec(await other.use(coordinator, "task_start", { goal, where, why: "x" }))![0]
			return { id, worker: (await other.task(id)).fields.session! }
		}
		const questions = async (worker: string) => (await other.messages(worker)).filter(({ text }) => text?.includes("is still open")).length
		const { id, worker } = await begin("Poll it", "folder")
		await until("the task to be given up", async () => (await other.task(id)).fields.state === "failed", 50_000)
		expect(await questions(worker)).toBe(2)
		await until("the last event", async () => (await other.events(id)).length === 4)
		expect((await other.events(id)).map(({ what }) => what)).toEqual(["started", "decided", "decided", "failed"])
		await until("the Coordinator to hear it", async () => (await other.messages(coordinator)).some(({ description }) => description?.startsWith("Waits: Poll it.")))
		// One that makes a commit each time isn't held up.
		const busy = await begin("Commit it", "worktree", { tools: [{ name: "shell", input: { command: "git commit -q --allow-empty -m Lit" } }] })
		await Bun.sleep(12_000)
		expect([(await other.task(busy.id)).fields.state, await questions(busy.worker)]).toEqual(["working", 0])
	} finally {
		await other.stop()
	}
}, LIMIT)

test("a Worker that works for long after a question isn't taken for one that waited", async () => {
	// The regular check comes too seldom to ask, so it is asked at the end of a turn, and the same run goes on.
	const other = await World.start({ check_every_seconds: 60, look_every_seconds: 0.3, command_minutes: 4 / 60 })
	try {
		other.quiet()
		const { folder } = await other.project("works")
		const coordinator = await other.session(folder)
		const poll = [behind("sleep 1"), waits]
		const work = { tools: [{ name: "shell", input: { command: "sleep 7" } }] }
		other.answers.unshift({ model: "standin", said: "<background-result", turns: poll as any, again: true }, { said: "is still open", turns: [work, ...poll], again: true }, { said: "What to do:\n> Work on", turns: poll })
		const id = /task_[0-9a-f]+/.exec(await other.use(coordinator, "task_start", { goal: "Work on", where: "folder", why: "x" }))![0]
		const worker = (await other.task(id)).fields.session!
		await until("the task to be given up", async () => (await other.task(id)).fields.state === "failed", 70_000)
		const texts = (await other.messages(worker)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
		const questions = texts.flatMap((text, at) => (text.includes("is still open") ? [at] : []))
		expect(questions).toHaveLength(2)
		// Each wait is about a second long, so several of them lie between two questions, and after the last one.
		const results = (start: number, end?: number) => texts.slice(start, end).filter((text) => text.startsWith("<background-result")).length
		expect(Math.min(results(questions[0]!, questions[1]), results(questions[1]!))).toBeGreaterThan(1)
	} finally {
		await other.stop()
	}
}, LIMIT)

test("an attempt in a duel that waits for its command isn't ended as quiet", async () => {
	const other = await World.start({ check_every_seconds: 1, look_every_seconds: 0.3, duel: { most: 6, keep_days: 7, quiet_minutes: 3 / 60 } })
	try {
		other.quiet()
		const { id: project, folder } = await other.project("patient")
		await other.session(folder)
		const models = ["heron-2", "wagtail-3"]
		for (const model of models) other.answers.unshift({ model, said: "What to do:\n> Be patient", turns: [behind("sleep 10; echo lit"), waits] }, { model, said: "<background-result", turns: [done, { text: "(quiet)" }] })
		const { attempts } = await other.duel(project, folder, "Be patient", models.map((id) => ({ provider: "first", id })))
		const states = async () => Promise.all(attempts.map(async (id) => (await other.task(id)).fields.state))
		await until("both to end", async () => (await states()).every((one) => one !== "working"), 40_000)
		expect(await states()).toEqual(["done", "done"])
	} finally {
		await other.stop()
	}
}, LIMIT)
