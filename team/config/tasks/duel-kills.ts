// The server is killed at every single write of a duel's life, which every-kill.test.ts does for a task. duel-kills-until.test.ts
// goes until the choice and duel-kills-after.test.ts on from there: together they are too long for one job on GitHub.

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

/** Does `run` with a kill at each moment, until there are no more. */
export async function everywhere(run: (world: World, nth: number) => Promise<boolean>) {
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

export const states = async (world: World, ids: string[]) => Promise.all(ids.map(async (id) => (await world.task(id)).fields.state))
