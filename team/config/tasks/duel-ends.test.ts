// What becomes of attempts that are stopped, wait or run into a limit, and of the worktrees of those that didn't win.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, rmSync } from "node:fs"
import { join } from "node:path"
import { until, World } from "./stand-ins.ts"

const LIMIT = 90_000
let world: World
beforeAll(async () => {
	// Their week is over after some seconds.
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.3, duel: { most: 6, keep_days: 3 / 86_400, quiet_minutes: 30 } })
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const HERON = { provider: "first", id: "heron-2" }
const WAGTAIL = { provider: "first", id: "wagtail-3" }
const REED = { provider: "second", id: "reed-4" }
const end = (summary: string) => ({ tools: [{ name: "task_end", input: { state: "done", summary, check: "I checked." } }] })
const shell = (command: string) => ({ tools: [{ name: "shell", input: { command } }] })
const state = async (id: string) => (await world.task(id)).fields.state
const sessionOf = async (id: string) => (await world.task(id)).fields.session!
const attempt = (model: string, goal: string, ...turns: any[]) => world.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns: [...turns, { text: "(quiet)" }] })
const tree = async (id: string) => (await world.info(await sessionOf(id))).location.directory as string

test("the worktrees of the others go after their time, their commits stay, and what isn't committed keeps one", async () => {
	const { id: project, folder } = await world.project("kept")
	await world.session(folder)
	const goal = "Keep it"
	attempt("heron-2", goal, shell("echo a > a && git add a && git commit -qm a"), end("A."))
	attempt("wagtail-3", goal, shell("echo b > b && git add b && git commit -qm b && git commit -q --amend -m better"), end("B."))
	attempt("reed-4", goal, shell("echo c > c"), end("C."))
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL, REED])
	await until("the choice to be due", async () => (await state(task)) === "needs_user", 30_000)
	const trees = await Promise.all(attempts.map(tree))
	const commit = world.git(trees[1]!, "rev-parse", "HEAD")
	world.answer("chose yours", end("Open."))
	await world.choose(duel, { winner: attempts[0]! })
	const decided = async (id: string) => (await world.events(id)).filter(({ text }) => text.startsWith("The separate copy"))
	await until("the worktree of the second to go", async () => !existsSync(trees[1]!) && (await decided(attempts[1]!)).length > 0, 30_000).catch(async (problem) => {
		throw new Error(`${problem.message}: ${JSON.stringify([await decided(attempts[1]!), await decided(attempts[2]!), await state(task), existsSync(trees[1]!), await world.sessions(trees[1]!)])}`)
	})
	const branch = `duel/${duel.replace("duel_", "").slice(0, 12)}-b`
	expect((await decided(attempts[1]!)).map(({ text }) => text)).toEqual([`The separate copy of attempt B is gone, and its commits are on the branch ${branch}`])
	expect(world.git(folder, "rev-parse", branch)).toBe(commit)
	// The one that was amended isn't lost either.
	expect(world.git(folder, "log", "-1", "--format=%s", `${branch}-2`)).toBe("b")
	await until("the reason for the third", async () => (await decided(attempts[2]!)).length > 0)
	await Bun.sleep(2500)
	expect((await decided(attempts[2]!)).map(({ text }) => text)).toEqual(["The separate copy of attempt C stays for now"])
	expect((await decided(attempts[2]!))[0].why).toContain("isn't committed")
	expect([existsSync(trees[0]!), existsSync(trees[2]!)]).toEqual([true, true])
	expect(world.git(folder, "branch", "--list", "duel/*")).not.toMatch(/heron|wagtail|reed/i)
}, LIMIT)

test("a worktree that somebody else is in stays", async () => {
	const { id: project, folder } = await world.project("guest")
	await world.session(folder)
	const goal = "Have a guest"
	attempt("heron-2", goal, end("A."))
	attempt("wagtail-3", goal, end("B."))
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the choice to be due", async () => (await state(task)) === "needs_user", 30_000)
	const theirs = await tree(attempts[1]!)
	await world.session(theirs, "builder")
	await world.choose(duel, "tie")
	await until("the reason", async () => (await world.events(attempts[1]!)).some(({ text }) => text.includes("stays for now")), 30_000)
	expect((await world.events(attempts[1]!)).at(-1)?.why).toStartWith("Another conversation is in it")
	expect(existsSync(theirs)).toBe(true)
}, LIMIT)

test("one that the user stops, one that runs into a limit and one that waits for an approval don't hold up the choice", async () => {
	const { id: project, folder } = await world.project("stopped")
	const coordinator = await world.session(folder)
	const goal = "Take your time"
	attempt("heron-2", goal, { text: "Working", wait: 60_000 })
	world.answers.unshift({ model: "wagtail-3", said: `What to do:\n> ${goal}`, turns: [{ fail: { status: 429, message: "Usage limit reached for wagtail-3" } } as any] })
	attempt("reed-4", goal, shell("echo reed-4 > lamp"), end("It is lit."))
	const { task, attempts, duel } = await world.duel(project, folder, goal, [HERON, WAGTAIL, REED], { permissions: "ask_first" })
	await until("the approval and the limit", async () => (await Promise.all(attempts.slice(1).map(state))).every((one) => one === "needs_user"), 40_000)
	await until("the duel to say so", async () => (await state(task)) === "needs_user")
	// Every one has the rights that were given, and none more.
	for (const id of attempts) expect((await world.info(await sessionOf(id))).metadata["projectile-committing-mode"]).toBe("ask_first")
	// The one at a limit is told, for a user who isn't looking, but not which limit it is.
	await until("the limit to be told", async () => (await world.events(attempts[1]!)).length > 0)
	expect((await Promise.all(attempts.map((id) => world.events(id)))).flat().map(({ what, text }) => [what, text])).toEqual([["asked", "A limit is used up, so it can't go on now. Try again later, or stop it and compare the others."]])
	const stop = async (id: string, letter: string) => {
		const { fields, revision } = await world.task(id)
		await world.save(`event_stop${letter}${id.slice(5, 15)}`, { project, task: id, who: "user", what: "failed", text: `Stopped attempt ${letter}`, at: Date.now() })
		await world.save(id, { ...fields, state: "failed" }, revision)
	}
	await stop(attempts[0]!, "A")
	await stop(attempts[1]!, "B")
	const session = await sessionOf(attempts[2]!)
	const { data } = await world.call("GET", `session/${session}/permission`)
	expect(data).toHaveLength(1)
	await world.call("POST", `session/${session}/permission/${data[0].id}/reply`, { decision: "once" })
	await until("the approval of what comes next", async () => {
		const { data } = await world.call("GET", `session/${session}/permission`)
		for (const { id } of data) await world.call("POST", `session/${session}/permission/${id}/reply`, { decision: "once" })
		return (await world.events(task)).length > 0
	}, 40_000)
	const results = (await Promise.all(attempts.map(async (id) => (await world.events(id)).filter(({ who, what }) => who !== "user" && what !== "asked")))).flat()
	expect(results.map(({ what, text }) => [what, text])).toEqual([["failed", "It was stopped."], ["failed", "It was stopped."], ["finished", "It is lit."]])
	expect(JSON.stringify(results)).not.toMatch(/limit|heron|wagtail|reed/i)
	const stopped = await sessionOf(attempts[0]!)
	await until("the first to be stopped", async () => !(await world.active()).includes(stopped))
	await world.choose(duel, "none")
	await until("the duel to be over", async () => (await state(task)) === "failed")
	await world.say(coordinator)
	rmSync(join(folder, "lamp"), { force: true })
}, LIMIT)

test("one from which nothing comes any more ends by itself, and one that works on or waits for the user doesn't", async () => {
	const other = await World.start({ check_every_seconds: 1, look_every_seconds: 0.3, duel: { most: 6, keep_days: 7, quiet_minutes: 6 / 60 } })
	try {
		other.quiet()
		const { id: project, folder } = await other.project("hangs")
		await other.session(folder)
		const goal = "Say something"
		const does = (model: string, ...turns: any[]) => other.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns })
		does("heron-2", { text: "Never", wait: 600_000 })
		// One command that says nothing for longer than that.
		does("wagtail-3", shell("sleep 10; echo lit"), end("It is lit."), { text: "(quiet)" })
		does("reed-4", { tools: [{ name: "task_end", input: { state: "needs_user", summary: "Red or blue?" } }] }, { text: "(quiet)" })
		const { task, attempts } = await other.duel(project, folder, goal, [HERON, WAGTAIL, REED])
		const states = async () => Promise.all(attempts.map(async (id) => (await other.task(id)).fields.state))
		await until("the first to be ended and the second to be done", async () => (await states()).slice(0, 2).join() === "failed,done", 40_000).catch(async (problem) => {
			throw new Error(`${problem.message}: ${JSON.stringify(await states())}`)
		})
		const session = (await other.task(attempts[0]!)).fields.session!
		await until("its run to end", async () => !(await other.active()).includes(session))
		// The one that asks has waited longer than that, and goes on doing so. Nobody is told yet who it was that stopped.
		await Bun.sleep(2000)
		expect((await states())[2]).toBe("needs_user")
		expect(await other.events(attempts[0]!)).toEqual([])
		other.answers.unshift({ said: "Red.", turns: [end("Red it is."), { text: "(quiet)" }] })
		await other.call("POST", `session/${(await other.task(attempts[2]!)).fields.session}/prompt`, { text: "Red.", metadata: { "projectile-committing-by": "user" } })
		// That comes last, after the results.
		await until("the choice to be due", async () => (await other.task(task)).fields.state === "needs_user" && (await other.events(task)).length > 0)
		expect((await other.events(attempts[0]!)).map(({ what, text, why }) => [what, text, why])).toEqual([["failed", "It stopped answering.", expect.stringContaining("Nothing came from it for")]])
	} finally {
		await other.stop()
	}
}, LIMIT)
