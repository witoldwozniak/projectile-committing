// The server is killed at the moments that matter, and the tracker goes away: everything is done once, and nothing is lost.
// They need the stand-in for the tracker, because the kill has to come at an exact change.

import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { until, World } from "./stand-ins.ts"

const LIMIT = 60_000
let world: World
beforeAll(async () => {
	world = await World.start()
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const done = { tools: [{ name: "task_end", input: { state: "done", summary: "It is there.", check: "I checked." } }] }
const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const found = async (goal: string) => (await world.records("task")).filter(({ fields }) => fields.goal === goal)

/** Everything that a task leaves behind is there once. */
async function once(folder: string, coordinator: string, goal: string) {
	await until("the task to be done", async () => (await found(goal))[0]?.fields.state === "done", 30_000)
	await until("its result", async () => (await heard(coordinator)).some((text) => text.includes("> It is there.")))
	await Bun.sleep(1000)
	const [task, ...others] = await found(goal)
	expect(others).toEqual([])
	expect((await world.events(task!.id)).map(({ what }) => what)).toEqual(["started", "finished"])
	expect((await heard(coordinator)).filter((text) => text.includes("> It is there."))).toHaveLength(1)
	const { projectID } = await world.info(coordinator)
	const workers = (await world.sessions()).filter((one) => one.projectID === projectID && one.agent === "builder")
	expect(workers.map(({ id }) => id)).toEqual([task!.fields.session])
	expect((await heard(task!.fields.session)).filter((text) => text.includes("You have a task"))).toHaveLength(1)
	const trees = world.git(folder, "worktree", "list", "--porcelain").split("\n").filter((line) => line.startsWith("worktree "))
	expect(trees).toHaveLength(2)
}

describe("a kill while a task starts", () => {
	test.each([
		["before its record arrives", false, (id: string) => id.startsWith("task_")],
		["right after its record is saved", true, (id: string) => id.startsWith("task_")],
		["before its first message", true, (id: string, fields: any) => id.startsWith("event_") && fields.what === "started"],
	] as const)("%s", async (name, saved, when) => {
		const goal = `Start ${name}`
		const { folder } = await world.project(name.replaceAll(" ", "-"))
		const coordinator = await world.session(folder)
		world.work(goal, done)
		const again = await world.killAt(saved, when)
		await world.say(coordinator, { tools: [{ name: "task_start", input: { goal, why: "x" } }] })
		await again()
		await once(folder, coordinator, goal)
	}, LIMIT)

	test("while its worktree is prepared", async () => {
		const goal = "Start in a worktree"
		const { folder } = await world.project("prepared")
		const [begun, go] = [join(world.home, "begun"), join(world.home, "go")]
		writeFileSync(join(world.home, ".config/projectile-committing/setups.json"), JSON.stringify({ projects: { [folder]: { worktree_made: [`touch ${begun}; until [ -e ${go} ]; do sleep 0.1; done; touch ready`] } } }))
		const coordinator = await world.session(folder)
		world.work(goal, done)
		await world.say(coordinator, { tools: [{ name: "task_start", input: { goal, why: "x" } }] })
		await until("the commands to run", () => existsSync(begun))
		await world.kill()
		writeFileSync(go, "")
		await world.serve()
		await once(folder, coordinator, goal)
		const [task] = await found(goal)
		expect(existsSync(join((await world.info(task!.fields.session)).location.directory, "ready"))).toBe(true)
		rmSync(join(world.home, ".config/projectile-committing/setups.json"))
	}, LIMIT)
})

describe("a kill while a task ends", () => {
	test.each([
		["before that is written down", false, (id: string, fields: any) => id.startsWith("task_") && fields.state === "done"],
		["right after that is written down", true, (id: string, fields: any) => id.startsWith("task_") && fields.state === "done"],
		["between that and the timeline", false, (id: string, fields: any) => id.startsWith("event_") && fields.what === "finished"],
		["before the Coordinator is told", false, (id: string) => id.startsWith("post_")],
		["after the last step", true, (id: string) => id.startsWith("post_")],
	] as const)("%s", async (name, saved, when) => {
		const goal = `End ${name}`
		const { folder } = await world.project(name.replaceAll(" ", "-"))
		const coordinator = await world.session(folder)
		world.work(goal, done)
		const again = await world.killAt(saved, when)
		await world.say(coordinator, { tools: [{ name: "task_start", input: { goal, why: "x" } }] })
		await again()
		await once(folder, coordinator, goal)
	}, LIMIT)
})

test("a change that waited while the tracker was away undoes nothing that the user did meanwhile", async () => {
	const goal = "End too late"
	const { folder } = await world.project("late")
	const coordinator = await world.session(folder)
	world.work(goal, done)
	const again = await world.killAt(false, (id, fields) => id.startsWith("task_") && fields.state === "done")
	await world.say(coordinator, { tools: [{ name: "task_start", input: { goal, why: "x" } }] })
	const [task] = await (async () => {
		await until("the task", async () => (await found(goal)).length === 1)
		return found(goal)
	})()
	const back = again()
	await until("the kill", () => world.tracker!.before === undefined)
	const { revision } = await world.task(task!.id)
	await world.save(task!.id, { ...task!.fields, state: "failed" }, revision)
	await back
	await Bun.sleep(5000)
	expect((await world.task(task!.id)).fields.state).toBe("failed")
	// The second is the user's stop.
	expect((await world.events(task!.id)).map(({ what, text }) => [what, text.includes("stopped by the user")])).toEqual([["started", false], ["failed", true]])
	expect((await heard(coordinator)).some((text) => text.includes("> It is there."))).toBe(false)
}, LIMIT)

test("while the tracker is away nothing is lost, and the agent reads what to do", async () => {
	const goal = "Wait for the tracker"
	const { folder } = await world.project("away")
	const coordinator = await world.session(folder)
	world.tracker!.away = true
	expect(await world.use(coordinator, "task_start", { goal, why: "x" })).toContain("The tracker can't be reached")
	world.tracker!.away = false
	expect(await found(goal)).toEqual([])
	// It goes away in the middle: what was begun is done later by itself, and not twice.
	world.work(goal, done)
	world.tracker!.before = (id) => {
		if (!id.startsWith("event_")) return
		world.tracker!.away = true
		world.tracker!.before = undefined
		return false
	}
	const said = world.use(coordinator, "task_start", { goal, why: "x" })
	await until("the tracker to be away", () => world.tracker!.away)
	expect(await said).toContain("Don't call this again")
	world.tracker!.away = false
	await once(folder, coordinator, goal)
}, LIMIT)

test("what the user changes while a task starts is looked at again, and not failed", async () => {
	const { id: project, folder } = await world.project("edited")
	await world.session(folder)
	world.work("Edit it twice", done)
	const fields = { project, goal: "Edit it", place: { folder }, agent: "builder", check: "", state: "working", position: 1 }
	world.tracker!.before = (id, changed) => {
		if (id !== "task_edited" || !changed.session) return
		world.tracker!.before = undefined
		world.tracker!.save("user", id, world.tracker!.records.get(id)!.revision, { ...fields, goal: "Edit it twice" })
	}
	await world.save("task_edited", fields)
	await until("it to be done", async () => (await world.task("task_edited")).fields.state === "done")
	await until("its events", async () => (await world.events("task_edited")).length === 2)
	expect((await world.events("task_edited")).map(({ what }) => what)).toEqual(["started", "finished"])
}, LIMIT)

test("a task that is stopped while its worktree is prepared starts nobody", async () => {
	const { id: project, folder } = await world.project("halted")
	const [begun, go] = [join(world.home, "begun2"), join(world.home, "go2")]
	writeFileSync(join(world.home, ".config/projectile-committing/setups.json"), JSON.stringify({ projects: { [folder]: { worktree_made: [`touch ${begun}; until [ -e ${go} ]; do sleep 0.1; done`] } } }))
	const coordinator = await world.session(folder)
	await world.save("task_halted", { project, goal: "Halt", place: { new_worktree: { of: folder } }, agent: "builder", check: "", state: "working", position: 1 })
	await until("the commands to run", () => existsSync(begun))
	const { revision, fields } = await world.task("task_halted")
	await world.save("task_halted", { ...fields, state: "failed" }, revision)
	writeFileSync(go, "")
	await Bun.sleep(4000)
	await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes("task_halted") && text.includes("was stopped by the user")))
	const { status } = await world.call("GET", `session/${fields.session}`)
	expect([status, (await world.task("task_halted")).fields.state]).toEqual([404, "failed"])
	rmSync(join(world.home, ".config/projectile-committing/setups.json"))
}, LIMIT)

test("after a backup took the place of the records, an old revision is nobody's word", async () => {
	const { id: project, folder } = await world.project("backup")
	const coordinator = await world.session(folder)
	const fields = { project, goal: "Go back", place: { folder }, agent: "builder", check: "", state: "next", position: 1, permissions: "full_access" }
	const { revision } = await world.save("task_backup", fields)
	await until("the plugin to see it", async () => (await heard(coordinator)).some((text) => text.includes("task_backup")))
	world.tracker!.history = "history_2"
	await world.start("task_backup", { ...fields }, revision)
	await until("it to be shown", async () => (await world.task("task_backup")).fields.state === "needs_user")
}, LIMIT)

test("a result isn't lost with the tracker's answer", async () => {
	const { folder } = await world.project("answerless")
	const coordinator = await world.session(folder)
	world.work("Say it once", done)
	world.tracker!.before = (id, fields) => {
		if (!id.startsWith("task_") || fields.state !== "done") return
		world.tracker!.before = undefined
		// It is saved, but every answer after it is lost for a while.
		world.tracker!.mute(1500)
	}
	await world.say(coordinator, { tools: [{ name: "task_start", input: { goal: "Say it once", why: "x" } }] })
	await until("the tracker to go", () => world.tracker!.away)
	await until("it to come back", () => !world.tracker!.away)
	await once(folder, coordinator, "Say it once")
}, LIMIT)

test("a stranger where the tracker was gets no token", async () => {
	const { folder } = await world.project("strange")
	const coordinator = await world.session(folder)
	const heads: string[] = []
	const stranger = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: (request) => (heads.push(JSON.stringify([...request.headers])), Response.json({ proof: "0".repeat(64) })) })
	const path = world.data("tracker.json")
	const before = readFileSync(path, "utf8")
	writeFileSync(path, JSON.stringify({ ...JSON.parse(before), url: `http://127.0.0.1:${stranger.port}` }))
	try {
		expect(await world.use(coordinator, "task_list", {})).toContain("Another program answers")
		expect(heads.length).toBeGreaterThan(0)
		expect(heads.join()).not.toContain("agents-token")
	} finally {
		writeFileSync(path, before)
		await stranger.stop(true)
	}
}, LIMIT)

test("a server whose port somebody took while it was gone starts on another one", async () => {
	const { folder } = await world.project("moved")
	const session = await world.session(folder)
	await world.kill()
	const thief = Bun.serve({ hostname: "127.0.0.1", port: world.port, fetch: () => new Response("no") })
	try {
		const start = Date.now()
		await world.serve()
		expect(Date.now() - start).toBeLessThan(20_000)
		expect(world.port).not.toBe(thief.port)
		expect((await world.sessions()).map(({ id }) => id)).toContain(session)
	} finally {
		await thief.stop(true)
	}
}, LIMIT)
