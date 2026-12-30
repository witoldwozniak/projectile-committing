// The server is killed at every single write of a task's life, one kill for each run: everything is done once, and nothing is
// lost. kills.test.ts has the moments with a meaning of their own.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { until, World } from "./stand-ins.ts"

/** That many servers share the moments, because each run takes some seconds. */
const SERVERS = 4
const LIMIT = 600_000
/** The writes before and around the count of starts, and one that another look may put in between. */
const BEFORE_THE_PLAN = 5
let worlds: World[] = []
beforeAll(async () => {
	worlds = await Promise.all(Array.from({ length: SERVERS }, () => World.start({ check_every_seconds: 1, look_every_seconds: 0.3, starts_an_hour: 1000 })))
}, 90_000)
afterAll(() => Promise.all(worlds.map((world) => world.stop())))

const end = (state: string, summary: string) => ({ tools: [{ name: "task_end", input: { state, summary, check: "I checked." } }] })
const heard = async (world: World, session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))

/** Does `run` with a kill at each moment, until there are no more. */
async function everywhere(run: (world: World, nth: number) => Promise<boolean>) {
	const reached = await Promise.all(
		worlds.map(async (world, at) => {
			world.answers.length = 0
			// What a Worker says when it is asked about its task after a kill.
			world.answers.push({ said: "`task_end`", turns: [end("done", "It is there."), { text: "(quiet)" }], again: true })
			world.quiet()
			for (let nth = at + 1; ; nth += SERVERS)
				try {
					if (!(await run(world, nth))) return nth
				} catch (problem) {
					throw new Error(`With a kill at moment ${nth}: ${problem instanceof Error ? (problem.stack ?? problem.message) : problem}`)
				}
		}),
	)
	console.log(`${Math.max(...reached)} moments`)
	return Math.max(...reached)
}

/** The user has the Coordinator call a tool, and from then on the server ends at the moment `nth`. That can come before it has
 * answered, because it wrote something of its own just then. Gives whether that was so, and whether the message arrived: without it
 * nothing has begun, and there is nothing to look at. */
async function says(world: World, nth: number, coordinator: string, turn: Parameters<World["say"]>[1]) {
	const all = async () => (await world.messages(coordinator)).filter(({ type }) => type === "user").length
	const before = await all()
	world.killAtWrite(nth)
	try {
		await world.say(coordinator, turn)
		return { killed: false, arrived: true }
	} catch (problem) {
		if (!(await world.wasKilled())) throw problem
		return { killed: true, arrived: (await all()) > before }
	}
}

const taskOf = async (world: World, goal: string) => {
	const [task, ...others] = (await world.records("task")).filter(({ fields }) => fields.goal === goal)
	expect(others).toEqual([])
	return task
}

test("a task that starts, writes a message and ends", async () => {
	const moments = await everywhere(async (world, nth) => {
		const goal = `Moment ${nth} of a task`
		const { folder } = await world.project(`whole-${nth}`)
		const coordinator = await world.session(folder)
		world.work(goal, { tools: [{ name: "message_send", input: { to: "coordinator", text: "On my way." } }] }, end("done", "It is there."))
		const said = await says(world, nth, coordinator, { tools: [{ name: "task_start", input: { goal, why: "x" } }] })
		if (!said.arrived) return true
		const done = async () => (await taskOf(world, goal))?.fields.state === "done" && (await heard(world, coordinator).catch(() => [])).some((text) => text.includes("> It is there."))
		await until("the task to end, or a kill", async () => said.killed || world.gone || (await done()), 30_000)
		await Bun.sleep(300)
		const killed = (await world.wasKilled()) || said.killed
		// Until its plan is written down, nothing has begun, and the Coordinator's call has failed. The count of starts comes first.
		if (killed && nth <= BEFORE_THE_PLAN) {
			await Bun.sleep(1500)
			if (!(await taskOf(world, goal))) return true
		}
		await until("the task to be done and told", done, 40_000).catch(async (problem) => {
			const task = await taskOf(world, goal)
			throw new Error(`${problem.message}, but it is ${JSON.stringify(task?.fields)}. Its Worker heard ${JSON.stringify(task ? await heard(world, task.fields.session).catch(String) : [])} and the Coordinator ${JSON.stringify(await heard(world, coordinator))}`)
		})
		await Bun.sleep(700)
		const task = await taskOf(world, goal)
		const events = (await world.events(task!.id)).map(({ what }) => what)
		expect(events.filter((what) => what !== "wrote")).toEqual(["started", "finished"])
		const letters = await heard(world, coordinator)
		expect(letters.filter((text) => text.includes("> It is there."))).toHaveLength(1)
		expect(letters.filter((text) => text.includes("> On my way.")).length).toBe(events.filter((what) => what === "wrote").length)
		expect((await heard(world, task!.fields.session)).filter((text) => text.includes("You have a task"))).toHaveLength(1)
		expect((await world.sessions()).filter(({ agent, projectID, title }) => agent === "builder" && title === goal && projectID)).toHaveLength(1)
		expect(world.git(folder, "worktree", "list", "--porcelain").match(/^worktree /gm)).toHaveLength(2)
		return killed
	})
	expect(moments).toBeGreaterThan(40)
}, LIMIT)

test("a question that the Coordinator answers, until the task ends", async () => {
	const moments = await everywhere(async (world, nth) => {
		const goal = `Moment ${nth} of an answer`
		const { folder } = await world.project(`answer-${nth}`)
		const coordinator = await world.session(folder)
		world.work(goal, end("needs_user", "Red or blue?"))
		await world.use(coordinator, "task_start", { goal, why: "x", where: "folder" })
		await until("the question", async () => (await taskOf(world, goal))?.fields.state === "needs_user" && (await heard(world, coordinator)).some((text) => text.includes("> Red or blue?")))
		await Bun.sleep(300)
		const { id, fields } = (await taskOf(world, goal))!
		world.answer("> Blue.", end("done", "It is blue."))
		const goOn = { tools: [{ name: "task_go_on", input: { task: id, text: "Blue." } }] }
		const said = await says(world, nth, coordinator, goOn)
		if (!said.arrived) return true
		const done = async () => (await taskOf(world, goal))?.fields.state === "done" && (await heard(world, coordinator).catch(() => [])).some((text) => text.includes("> It is"))
		await until("the task to end, or a kill", async () => said.killed || world.gone || (await done()), 30_000)
		await Bun.sleep(300)
		const killed = (await world.wasKilled()) || said.killed
		if (killed && nth <= BEFORE_THE_PLAN) {
			await Bun.sleep(1500)
			// The Coordinator's call has failed before anything was written down, so the question is still there for another one.
			if ((await taskOf(world, goal))!.fields.state === "needs_user") return true
		}
		await until("the task to be done and told", done, 40_000).catch(async (problem) => {
			throw new Error(`${problem.message}, but it is ${JSON.stringify((await taskOf(world, goal))?.fields.state)}. Its Worker heard ${JSON.stringify(await heard(world, fields.session))}`)
		})
		await Bun.sleep(700)
		expect((await world.events(id)).map(({ what }) => what)).toEqual(["started", "asked", "wrote", "finished"])
		expect((await heard(world, fields.session)).filter((text) => text.includes("> Blue."))).toHaveLength(1)
		expect((await heard(world, coordinator)).filter((text) => text.includes("> It is"))).toHaveLength(1)
		return killed
	})
	expect(moments).toBeGreaterThan(20)
}, LIMIT)
