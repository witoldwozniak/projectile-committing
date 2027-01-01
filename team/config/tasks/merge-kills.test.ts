// A merge that waits for its checks, with the server killed at every single write on its way: the pull request is merged once,
// its task and the timeline know it once, and the Coordinator is told once. every-kill.test.ts does the same for a task.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { type Lamps, lamps, QUICK, told } from "./merge-waits.ts"
import { until, World } from "./stand-ins.ts"

/** That many servers share the moments, because each run takes some seconds. */
const SERVERS = 4
/** As many pull requests as each of them can try. */
const PULLS = 40
const LIMIT = 600_000
let worlds: { world: World; there: Lamps }[] = []
beforeAll(async () => {
	worlds = await Promise.all(
		Array.from({ length: SERVERS }, async () => {
			const world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.3, starts_an_hour: 1000 }, { patience_seconds: { ...QUICK, finish: 120, silent: 120 } })
			world.quiet()
			return { world, there: await lamps(world, PULLS) }
		}),
	)
}, 180_000)
afterAll(() => Promise.all(worlds.map(({ world }) => world.stop())))

const mergesOf = (world: World, pull: number) => world.github.merges.filter((merge) => merge.number === pull)
const mergedInTimeline = async (world: World, task: string, pull: number) => (await world.events(task)).filter(({ what, leads_to }) => what === "merged" && leads_to?.pull_request?.endsWith(`/${pull}`))

test("a kill between any two steps of a merge that waits for its checks merges once, and tells it once", async () => {
	const reached = await Promise.all(
		worlds.map(async ({ world, there }, at) => {
			for (let nth = at + 1; ; nth += SERVERS)
				try {
					const { pull } = await there.next()
					world.github.check = { status: "in_progress", conclusion: null }
					const before = (await world.steps(there.coordinator)).length
					world.killAtWrite(nth)
					let killed = false
					await world.say(there.coordinator, { tools: [{ name: "merge_pull", input: { pull, why: "It was dark." } }] }).catch(async (problem) => {
						if (!(await world.wasKilled())) throw problem
						killed = true
					})
					// The call may be killed before it has written down that it waits. Then nothing was promised, and nothing is merged.
					await until("the call to end, or a kill", async () => killed || world.gone || ["completed", "error"].includes((await world.steps(there.coordinator).catch(() => []))[before]?.state.status), 30_000)
					// Only a server that is gone is asked about: the question takes the kill back that is still to come.
					if (world.gone) killed = (await world.wasKilled()) || killed
					world.github.check = { status: "completed", conclusion: "success" }
					if (killed && !world.wrote("merge-wait:")) {
						await Bun.sleep(2500)
						expect(mergesOf(world, pull)).toEqual([])
						expect(await told(world, there.coordinator, pull)).toEqual([])
						continue
					}
					const done = async () => mergesOf(world, pull).length > 0 && (await told(world, there.coordinator, pull).catch(() => [])).length > 0 && (await mergedInTimeline(world, there.task, pull).catch(() => [])).length > 0
					await until("the merge and word of it, or a kill", async () => world.gone || (await done()), 40_000)
					await Bun.sleep(300)
					killed = (await world.wasKilled()) || killed
					await until("the merge and word of it", done, 40_000).catch(async (problem) => {
						throw new Error(`${problem.message}, but GitHub merged ${mergesOf(world, pull).length} times, the timeline has ${JSON.stringify(await mergedInTimeline(world, there.task, pull))}, and the Coordinator heard ${JSON.stringify(await told(world, there.coordinator, pull))}`)
					})
					await Bun.sleep(1500)
					expect(mergesOf(world, pull)).toHaveLength(1)
					expect(await mergedInTimeline(world, there.task, pull)).toHaveLength(1)
					const heard = await told(world, there.coordinator, pull)
					expect(heard).toHaveLength(1)
					expect(heard[0]).toContain(`Pull request ${pull} is merged`)
					expect((await world.task(there.task)).fields.pull_requests).toContain(`https://github.com/own/lamps/pull/${pull}`)
					await world.idle(there.coordinator)
					if (!killed) return nth
				} catch (problem) {
					throw new Error(`With a kill at moment ${nth}: ${problem instanceof Error ? (problem.stack ?? problem.message) : problem}`)
				}
		}),
	)
	console.log(`${Math.max(...reached)} moments`)
	expect(Math.max(...reached)).toBeGreaterThan(20)
}, LIMIT)

test("a merge that waits goes on after a restart, and a stop of the user while the server was gone still counts", async () => {
	const { world, there } = worlds[0]!
	world.github.check = { status: "in_progress", conclusion: null }
	const [first, second] = [await there.next(), await there.next()]
	for (const { pull } of [first, second]) expect(await world.use(there.coordinator, "merge_pull", { pull })).toContain("Not merged yet")
	await world.kill()
	world.github.pulls.get(second.pull)!.state = "closed"
	world.github.check = { status: "completed", conclusion: "success" }
	await world.serve()
	await until("the merge", () => mergesOf(world, first.pull).length === 1, 40_000)
	await until("word of both", async () => (await told(world, there.coordinator, first.pull)).length === 1 && (await told(world, there.coordinator, second.pull)).length === 1, 40_000)
	expect((await told(world, there.coordinator, second.pull))[0]).toContain(`> Pull request ${second.pull} is closed, not open.`)
	expect(mergesOf(world, second.pull)).toEqual([])
}, 120_000)
