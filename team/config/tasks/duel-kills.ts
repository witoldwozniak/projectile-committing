// The server is killed at every single write of a duel's life, which every-kill.test.ts does for a task. duel-kills-until.ts goes until
// the choice, in two halves, and duel-kills-after.test.ts on from there: together they are too long for one job on GitHub.

import { afterAll, beforeAll } from "bun:test"
import { World } from "./stand-ins.ts"

/** That many servers share the moments, because each run takes some seconds. */
const SERVERS = 4
export const LIMIT = 600_000
let worlds: World[] = []
/** Starts them for the tests of a file, which has to call this itself: the hooks of a module that two files import belong to one of
 * them alone. */
export function servers() {
	beforeAll(async () => {
		worlds = await Promise.all(Array.from({ length: SERVERS }, () => World.start({ check_every_seconds: 1, look_every_seconds: 0.3, starts_an_hour: 1000 })))
	}, 90_000)
	afterAll(() => Promise.all(worlds.map((world) => world.stop())), 90_000)
}

export const MODELS = [{ provider: "first", id: "heron-2" }, { provider: "second", id: "reed-4" }]
const end = (summary: string) => ({ tools: [{ name: "task_end", input: { state: "done", summary, check: "I checked." } }] })
export const heard = async (world: World, session: string) => (await world.messages(session).catch(() => [])).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))

/** What there is of the newest duel. A failure here is rare, and nobody sees it a second time. */
async function seen(world: World) {
	const all = await world.records()
	const duel = all.findLast(({ kind }) => kind === "duel")
	if (!duel) return "There is no duel."
	const ids = [duel.fields.task, ...duel.fields.attempts]
	const its = all.filter(({ id, fields }) => id === duel.id || ids.includes(id) || ids.includes(fields.task))
	const talks = await Promise.all(its.filter(({ fields }) => fields.session).map(async ({ id, fields }) => ({ task: id, ...(await world.info(fields.session).catch(String)), messages: await world.messages(fields.session).catch(String), inbox: await world.call("GET", `session/${fields.session}/inbox`).catch(String) })))
	const log = world.log().split("\n").filter((line) => !line.includes("mcp ")).slice(-60)
	return [...its, ...talks].map((one) => JSON.stringify(one)).concat("The server:", log).join("\n")
}

/** Which moments a file goes through: two files with half of them each miss none. */
export type Moments = "all" | "odd" | "even"

/** Does `run` with a kill at each of these moments, until there are no more. */
export async function everywhere(run: (world: World, nth: number) => Promise<boolean>, which: Moments = "all") {
	const [first, step] = { all: [1, 1], odd: [1, 2], even: [2, 2] }[which] as [number, number]
	const reached = await Promise.all(
		worlds.map(async (world, at) => {
			world.answers.length = 0
			// What an attempt says when it is asked about its task after a kill, too.
			world.answers.push({ said: "`task_end`", turns: [end("It is there."), { text: "(quiet)" }], again: true })
			world.quiet()
			for (let nth = first + at * step; ; nth += SERVERS * step)
				try {
					if (!(await run(world, nth))) return nth
				} catch (problem) {
					throw new Error(`With a kill at moment ${nth}: ${problem instanceof Error ? problem.message : problem}\n${await seen(world)}`)
				}
		}),
	)
	console.log(`${Math.max(...reached)} moments`)
	return Math.max(...reached)
}

export const states = async (world: World, ids: string[]) => Promise.all(ids.map(async (id) => (await world.task(id)).fields.state))
