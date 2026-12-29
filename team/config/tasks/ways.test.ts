// Every way to a running Worker against every kind of change of its task: it never runs with what somebody took away meanwhile.
// The Coordinator here may give everything, so that nothing else stands in the way.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { rules } from "./modes.ts"
import { until, World } from "./stand-ins.ts"

const LIMIT = 90_000
let world: World
let folder: string
let project: string
let coordinator: string
beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.4, starts_an_hour: 1000 })
	world.quiet()
	;({ folder, id: project } = await world.project("ways"))
	coordinator = await world.session(folder, "coordinator", { metadata: { "projectile-committing-mode": "full_access" }, permissions: rules("full_access", await world.rulesOf(folder, "coordinator")) })
}, 90_000)
afterAll(() => world?.stop())

const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const change = (by: "user" | "agent", id: string, fields: object) => {
	const now = world.tracker!.records.get(id)!
	if (!("record" in world.tracker!.save(by === "user" ? "user" : { agent: coordinator }, id, now.revision, { ...now.fields, ...fields }))) throw new Error(`${id} wasn't changed.`)
}
const seen = () => Bun.sleep(1000)

/** What happens to a task after its Worker began with full access, as a builder. */
const CHANGES: Record<string, { runs: boolean; does: (id: string) => Promise<void> | void }> = {
	"the user lowers the rights": { runs: false, does: (id) => change("user", id, { permissions: "ask_first" }) },
	"an agent puts back what the user lowered": {
		runs: false,
		does: async (id) => {
			change("user", id, { permissions: "ask_first" })
			await seen()
			change("agent", id, { permissions: "full_access" })
		},
	},
	"the user gives another role": { runs: false, does: (id) => change("user", id, { agent: "reviewer" }) },
	"the user names another place": { runs: false, does: (id) => change("user", id, { place: { new_worktree: { of: folder } } }) },
	"an agent moves it": { runs: true, does: (id) => change("agent", id, { position: 77 }) },
	"nothing": { runs: true, does: () => {} },
}

/** What its Worker does first, what comes after the change, and whether the Worker was started by that. */
const WAYS: Record<string, { first: (gate: string) => object[]; then: (id: string, worker: string, gate: string) => Promise<unknown>; told: string }> = {
	"it stops without a word": { first: (gate) => [wait(gate)], then: (_, __, gate) => Bun.write(gate, ""), told: "is still open" },
	"the Coordinator has it go on": { first: () => [failed], then: (id) => world.use(coordinator, "task_go_on", { task: id, text: "Go on with it" }), told: "> Go on with it" },
	"an agent writes to it": { first: () => [failed], then: (_, worker) => world.use(coordinator, "message_send", { to: worker, text: "A word for you" }), told: "> A word for you" },
}
const wait = (gate: string) => ({ tools: [{ name: "shell", input: { command: `until [ -e ${gate} ]; do sleep 0.1; done`, description: "Wait" } }] })
const failed = { tools: [{ name: "task_end", input: { state: "failed", summary: "Not yet." } }] }

async function begins(id: string, goal: string, more: object = {}) {
	await world.save(id, { project, goal, place: { folder }, agent: "builder", check: "", state: "working", position: 1, permissions: "full_access", ...more })
}
const worker = async (id: string) => {
	await until("the Worker's first step", async () => {
		const { session } = (await world.task(id)).fields
		return session !== undefined && (await world.info(session)) !== undefined && (await world.steps(session)).length > 0
	})
	return (await world.task(id)).fields.session!
}

let count = 0
for (const [way, { first, then, told }] of Object.entries(WAYS))
	test(`when ${way}`, async () => {
		const cells = await Promise.all(
			Object.entries(CHANGES).map(async ([name, { runs, does }]) => {
				const [id, gate] = [`task_way${++count}`, join(world.home, `gate${count}`)]
				world.work(`${way}, ${name}`, ...(first(gate) as any))
				await begins(id, `${way}, ${name}`)
				return { id, gate, name, runs, does, session: await worker(id) }
			}),
		)
		await seen()
		await Promise.all(cells.map(({ id, does }) => does(id)))
		await seen()
		for (const { id, gate, session } of cells) await then(id, session, gate)
		await Bun.sleep(3000)
		for (const { id, name, runs, session } of cells) expect([name, (await heard(session)).some((text) => text.includes(told))]).toEqual([name, runs])
	}, LIMIT)

test("when OpenCode was ended", async () => {
	const cells = await Promise.all(
		Object.entries(CHANGES).map(async ([name, { runs, does }]) => {
			const id = `task_way${++count}`
			world.work(`Ended, ${name}`, wait(join(world.home, "never")))
			await begins(id, `Ended, ${name}`)
			return { id, name, runs, does, session: await worker(id) }
		}),
	)
	await seen()
	await Promise.all(cells.map(({ id, does }) => does(id)))
	await seen()
	await world.kill()
	await world.serve()
	await world.sessions()
	await Bun.sleep(5000)
	for (const { id, name, runs, session } of cells) {
		expect([name, (await heard(session)).some((text) => text.includes("OpenCode was ended"))]).toEqual([name, runs])
		// Nothing just stops: the user is asked.
		if (!runs) expect([name, (await world.task(id)).fields.state, (await world.events(id)).at(-1).what]).toEqual([name, "failed", "asked"])
	}
}, LIMIT)

test("when its folder is still prepared", async () => {
	const [begun, go, setups] = [join(world.home, "prepared"), join(world.home, "go"), join(world.home, ".config/projectile-committing/setups.json")]
	writeFileSync(setups, JSON.stringify({ projects: { [folder]: { worktree_made: [`echo x >> ${begun}; until [ -e ${go} ]; do sleep 0.1; done`] } } }))
	const cells = Object.entries(CHANGES).map(([name, { runs, does }]) => ({ id: `task_way${++count}`, name, runs, does }))
	for (const { id, name } of cells) {
		world.work(`Prepared, ${name}`, failed)
		await begins(id, `Prepared, ${name}`, { place: { new_worktree: { of: folder } } })
	}
	try {
		await until("all folders", () => existsSync(begun) && readFileSync(begun, "utf8").trim().split("\n").length === cells.length, 40_000)
		// Here the other place is the project's folder.
		await Promise.all(cells.map(({ id, name, does }) => (name === "the user names another place" ? change("user", id, { place: { folder } }) : does(id))))
		await seen()
	} finally {
		writeFileSync(go, "")
		rmSync(setups)
	}
	await Bun.sleep(5000)
	for (const { id, name, runs } of cells) {
		const { session } = (await world.task(id)).fields
		const told = (await world.info(session!)) ? await heard(session!) : []
		expect([name, told.some((text) => text.includes("You have a task"))]).toEqual([name, runs])
	}
}, LIMIT)

test("when the user has it go on", async () => {
	const cells = await Promise.all(
		["an agent puts back what the user lowered", "nothing"].map(async (name) => {
			const id = `task_way${++count}`
			world.work(`Again, ${name}`, failed)
			await begins(id, `Again, ${name}`)
			return { id, name, ...CHANGES[name]!, session: await worker(id) }
		}),
	)
	await seen()
	await Promise.all(cells.map(({ id, does }) => does(id)))
	await seen()
	for (const { id } of cells) change("user", id, { state: "working" })
	await Bun.sleep(3000)
	for (const { name, runs, session } of cells) expect([name, (await heard(session)).some((text) => text.includes("The user has you go on"))]).toEqual([name, runs])
}, LIMIT)
