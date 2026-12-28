// The plugin on a real OpenCode server with the team's own roles, the stand-in model, and stand-ins for GitHub, the tracker
// and Delivery.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { join } from "node:path"
import { TALK_BETWEEN_TWO, until, World } from "./stand-ins.ts"

const LIMIT = 90_000
let world: World
beforeAll(async () => {
	world = await World.start()
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

function idIn(said: string) {
	const [id] = /task_[0-9a-f]+/.exec(said) ?? []
	if (!id || said.startsWith("Error")) throw new Error(`No started task in: ${said}`)
	return id
}
const LAMP = { provider: "second", id: "standin", effort: "high" }

test("a task starts a session with exactly what it names, shows how it goes, and ends", async () => {
	const { id: project, folder } = await world.project("rooms")
	const coordinator = await world.session(folder, "coordinator", { metadata: { "projectile-committing-mode": "accept_edits" } })
	world.answer("Light the first room", { tools: [{ name: "task_end", input: { state: "done", summary: "The first room is lit.", check: "I looked, and it is." } }], wait: 1500 })
	const said = await world.use(coordinator, "task_start", { goal: "Light the first room", models: [LAMP], permissions: "ask_first", where: "worktree", check: "It is lit", why: "It was dark" })
	const id = idIn(said)
	const task = await world.task(id)
	const session = task.fields.session!
	expect(task.fields).toMatchObject({ project, goal: "Light the first room", agent: "builder", model: LAMP, permissions: "ask_first", place: { new_worktree: { of: folder } }, check: "It is lit", state: "working" })
	const info = await world.info(session)
	expect(info).toMatchObject({ agent: "builder", model: { providerID: "second", id: "standin", variant: "high" }, metadata: { "projectile-committing-mode": "ask_first", "projectile-committing-parent": coordinator } })
	expect(info.permissions[0]).toEqual({ action: "*", resource: "*", effect: "ask" })
	expect(info.location.directory).not.toBe(folder)
	expect(world.git(info.location.directory, "rev-parse", "HEAD")).toBe(world.git(folder, "rev-parse", "HEAD"))
	await until("the task to be done", async () => (await world.task(id)).fields.state === "done")
	const call = world.calls.find(({ messages }) => messages.at(-1)?.text.includes("Light the first room"))!
	expect([call.model, call.effort]).toEqual(["standin", "high"])
	expect(call.messages.at(-1)!.text).toContain(`The Coordinator of this project, ${coordinator}, gives it to you`)
	expect(await world.events(id)).toMatchObject([
		{ what: "started", why: "It was dark", who: { agent: coordinator }, leads_to: { session } },
		{ what: "finished", why: "I looked, and it is.", who: { agent: session } },
	])
	// The Coordinator gets the result, once, and it says from whom it is.
	await until("the result", async () => JSON.stringify(await world.messages(coordinator)).includes("The first room is lit."))
	await Bun.sleep(1000)
	const heard = (await world.messages(coordinator)).filter((message) => message.type !== "assistant" && JSON.stringify(message).includes("The first room is lit."))
	expect(heard).toHaveLength(1)
	expect(heard[0].text).toStartWith(`From: the agent ${session}, not the user\n`)
}, LIMIT)
