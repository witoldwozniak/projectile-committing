// With a kill at every write until the choice, each attempt runs once, and nobody hears whose one is. There are about 200 of them,
// so duel-kills-until-odd.test.ts and duel-kills-until-even.test.ts do half each.

import { expect, test } from "bun:test"
import { everywhere, heard, LIMIT, MODELS, type Moments, servers, states } from "./duel-kills.ts"
import { until } from "./stand-ins.ts"

export function untilTheChoice(which: Moments) {
	servers()

	test(`a duel from its start until the choice is due, ${which} moments`, async () => {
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
		}, which)
		expect(moments).toBeGreaterThan(40)
	}, LIMIT)
}
