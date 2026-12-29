// With a kill at every write after the choice, what follows it happens once.

import { expect, test } from "bun:test"
import { everywhere, heard, LIMIT, MODELS, servers, states } from "./duel-kills.ts"
import { until } from "./stand-ins.ts"

servers()

test("the choice, until the winner is through once more", async () => {
	const moments = await everywhere(async (world, nth) => {
		const { id: project, folder } = await world.project(`chosen-${nth}`)
		const coordinator = await world.session(folder)
		const { duel, task, attempts } = await world.duel(project, folder, `Moment ${nth} of a choice`, MODELS)
		await until("the choice to be due", async () => (await world.task(task)).fields.state === "needs_user", 30_000)
		// Otherwise something went wrong before the kill.
		expect(await states(world, attempts)).toEqual(["done", "done"])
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
