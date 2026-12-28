// The server is killed at every single write of a duel's life: each attempt runs once, nobody hears whose one is before the
// choice, and what follows the choice happens once. every-kill.test.ts does the same for a task.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { until, World } from "./stand-ins.ts"

/** That many servers share the moments, because each run takes some seconds. */
const SERVERS = 4
const LIMIT = 600_000
let worlds: World[] = []
beforeAll(async () => {
	worlds = await Promise.all(Array.from({ length: SERVERS }, () => World.start({ check_every_seconds: 1, look_every_seconds: 0.3, starts_an_hour: 1000 })))
}, 90_000)
afterAll(() => Promise.all(worlds.map((world) => world.stop())), 90_000)

const MODELS = [{ provider: "first", id: "heron-2" }, { provider: "second", id: "reed-4" }]
const end = (summary: string) => ({ tools: [{ name: "task_end", input: { state: "done", summary, check: "I checked." } }] })
const heard = async (world: World, session: string) => (await world.messages(session).catch(() => [])).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))

/** Does `run` with a kill at each moment, until there are no more. */
async function everywhere(run: (world: World, nth: number) => Promise<boolean>) {
	const reached = await Promise.all(
		worlds.map(async (world, at) => {
			world.answers.length = 0
			// What an attempt says when it is asked about its task after a kill, too.
			world.answers.push({ said: "`task_end`", turns: [end("It is there."), { text: "(quiet)" }], again: true })
			world.quiet()
			for (let nth = at + 1; ; nth += SERVERS)
				try {
					if (!(await run(world, nth))) return nth
				} catch (problem) {
					throw new Error(`With a kill at moment ${nth}: ${problem instanceof Error ? problem.message : problem}`)
				}
		}),
	)
	console.log(`${Math.max(...reached)} moments`)
	return Math.max(...reached)
}

const states = async (world: World, ids: string[]) => Promise.all(ids.map(async (id) => (await world.task(id)).fields.state))

test("a duel from its start until the choice is due", async () => {
	const moments = await everywhere(async (world, nth) => {
		const { id: project, folder } = await world.project(`begins-${nth}`)
		await world.session(folder)
		world.killAtWrite(nth)
		const { duel, task, attempts } = await world.duel(project, folder, `Moment ${nth} of a duel`, MODELS)
		const due = async () => (await world.task(task)).fields.state === "needs_user" && (await world.events(task)).length > 0
		await until("the choice, or a kill", async () => world.gone || (await due()), 30_000)
		await Bun.sleep(300)
		const killed = await world.wasKilled()
		await until("the choice to be due", due, 40_000).catch(async (problem) => {
			throw new Error(`${problem.message}, but they are ${JSON.stringify(await states(world, [task, ...attempts]))}`)
		})
		await Bun.sleep(700)
		expect(await states(world, attempts)).toEqual(["done", "done"])
		for (const id of attempts) {
			const { fields } = await world.task(id)
			expect(fields.model).toBeUndefined()
			expect((await world.events(id)).map(({ what }) => what)).toEqual(["finished"])
			expect((await heard(world, fields.session!)).filter((text) => text.includes("You have a task"))).toHaveLength(1)
		}
		expect(await world.events(task)).toHaveLength(1)
		expect(JSON.stringify((await world.records()).filter(({ id, fields }) => id === duel || attempts.includes(id) || attempts.includes(fields.task)))).not.toMatch(/heron|reed/i)
		expect((await world.sessions()).filter(({ title }) => title?.endsWith(`Moment ${nth} of a duel`))).toHaveLength(2)
		expect(world.git(folder, "worktree", "list", "--porcelain").match(/^worktree /gm)).toHaveLength(3)
		return killed
	})
	expect(moments).toBeGreaterThan(40)
}, LIMIT)

test("the choice, until the winner is through once more", async () => {
	const moments = await everywhere(async (world, nth) => {
		const { id: project, folder } = await world.project(`chosen-${nth}`)
		const coordinator = await world.session(folder)
		const { duel, task, attempts } = await world.duel(project, folder, `Moment ${nth} of a choice`, MODELS)
		await until("the choice to be due", async () => (await world.task(task)).fields.state === "needs_user", 30_000)
		await Bun.sleep(400)
		world.killAtWrite(nth)
		await world.choose(duel, { winner: attempts[1]! })
		const through = async () => {
			const winner = (await world.task(attempts[1]!)).fields
			return winner.state === "done" && (await world.task(task)).fields.state === "done" && (await heard(world, coordinator)).some((text) => text.includes("> It is there."))
		}
		await until("the winner to end again, or a kill", async () => world.gone || (await through()), 30_000)
		await Bun.sleep(300)
		const killed = await world.wasKilled()
		await until("the winner to end again", through, 40_000).catch(async (problem) => {
			throw new Error(`${problem.message}, but they are ${JSON.stringify(await states(world, [task, ...attempts]))}`)
		})
		await Bun.sleep(1200)
		expect(await states(world, [task, ...attempts])).toEqual(["done", "done", "done"])
		const sessions = await Promise.all(attempts.map(async (id) => (await world.task(id)).fields.session!))
		expect((await heard(world, sessions[1]!)).filter((text) => text.includes("chose yours"))).toHaveLength(1)
		expect((await heard(world, sessions[0]!)).some((text) => text.includes("chose yours"))).toBe(false)
		expect((await Promise.all(attempts.map((id) => world.task(id)))).map(({ fields }) => fields.model)).toEqual(MODELS)
		for (const id of [task, ...attempts]) expect((await world.events(id)).filter(({ what }) => what === "decided")).toHaveLength(1)
		expect((await heard(world, coordinator)).filter((text) => text.includes("> It is there."))).toHaveLength(1)
		return killed
	})
	expect(moments).toBeGreaterThan(20)
}, LIMIT)
