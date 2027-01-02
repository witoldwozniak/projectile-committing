// A Worker that needs a token which Proton Pass hasn't given yet (../setups/tokens.ts): it costs the Worker nothing, and it goes on
// by itself when that comes.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync } from "node:fs"
import { join } from "node:path"
import { COMES, LATER } from "../setups/ours.ts"
import { until, World } from "./stand-ins.ts"

const LIMIT = 60_000
const TOKEN = "ghp_theLampOil0123456789"
let world: World
beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.5, last_words_seconds: 2 })
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const shell = (command: string) => ({ tools: [{ name: "shell", input: { command, description: "Work" } }] })
const done = { tools: [{ name: "task_end", input: { state: "done", summary: "It is pushed.", check: "I checked." } }] }
const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const state = async (id: string) => (await world.task(id)).fields.state
const tells = async (method: string, input: object) => expect((await world.call("POST", `rpc/projectile-committing.setups/${method}`, { input })).type).toBeUndefined()

/** The server starts as team/start.ts starts it: both tokens are still to come. */
async function early() {
	await world.kill()
	Object.assign(world.variables, { GH_TOKEN: LATER, [COMES]: "github" })
	await world.serve()
}
async function task(name: string, ...turns: object[]) {
	const { folder } = await world.project(name)
	const goal = `Push ${name}`
	world.work(goal, ...(turns as any))
	await world.use(await world.session(folder), "task_start", { goal, why: "x", where: "folder" })
	const { id, fields } = (await world.records<any>("task")).find(({ fields }) => fields.goal === goal)!
	return { id, folder, worker: fields.session as string }
}
const PUSH = "touch tried && git push --dry-run /nowhere; touch pushed"

test("a push that comes before the token waits, and runs once it is there", async () => {
	await early()
	const { id, folder, worker } = await task("lamps", shell(PUSH), done)
	await until("the push", async () => (await world.steps(worker)).at(-1)?.state.status === "running")
	await Bun.sleep(2500)
	expect([existsSync(join(folder, "tried")), await state(id)]).toEqual([false, "working"])
	await tells("take_github_token", { token: TOKEN })
	await until("the task to be done", async () => (await state(id)) === "done")
	expect(existsSync(join(folder, "pushed"))).toBe(true)
	expect((await heard(worker)).filter((text) => /still open|is there now/.test(text))).toEqual([])
}, LIMIT)

test("a Worker that was sent away isn't asked why it stopped, also across a restart, and goes on when the token comes", async () => {
	await early()
	const { id, folder, worker } = await task("lanterns", shell(PUSH), { text: "The push waits for the token." })
	await until("the push", async () => (await world.steps(worker)).at(-1)?.state.status === "running")
	await tells("expect_token", { which: "github", stands: "silent" })
	await until("its end", async () => !(await world.active()).includes(worker))
	expect(JSON.stringify((await world.steps(worker)).at(-1)?.state)).toContain("hasn't given the token for GitHub yet")
	// Many looks long. It would have been asked twice by now, and then its task would have failed.
	await Bun.sleep(6000)
	expect([existsSync(join(folder, "tried")), await state(id)]).toEqual([false, "working"])
	await early()
	await Bun.sleep(3000)
	const told = (await heard(worker)).length
	expect([await state(id), (await heard(worker)).filter((text) => text.includes("still open"))]).toEqual(["working", []])
	world.answer("The token for GitHub is there now", shell(PUSH), done)
	await tells("take_github_token", { token: TOKEN })
	await until("the task to be done", async () => (await state(id)) === "done")
	expect(existsSync(join(folder, "pushed"))).toBe(true)
	expect((await heard(worker)).slice(told).filter((text) => text.includes("is there now"))).toHaveLength(1)
}, LIMIT)
