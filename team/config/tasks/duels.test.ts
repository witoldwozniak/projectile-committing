// Duels on a real OpenCode server, with three names of the stand-in model.

import { Database } from "bun:sqlite"
import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { until, World } from "./stand-ins.ts"
import { idOf } from "./tracker.ts"

const LIMIT = 90_000
let world: World
beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.3 })
	world.quiet()
}, 90_000)
afterAll(() => world?.stop())

const HERON = { provider: "first", id: "heron-2" }
const WAGTAIL = { provider: "first", id: "wagtail-3" }
const REED = { provider: "second", id: "reed-4" }
const THREE = [HERON, WAGTAIL, REED]
/** Everything that could tell one of them. */
const NAMES = /heron|wagtail|reed|meadow/i

const end = (state: string, summary: string, more: object = {}) => ({ tools: [{ name: "task_end", input: { state, summary, ...(state === "done" && { check: "I checked." }), ...more } }] })
const shell = (command: string) => ({ tools: [{ name: "shell", input: { command } }] })
const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const state = async (id: string) => (await world.task(id)).fields.state
const sessionOf = async (id: string) => (await world.task(id)).fields.session!
const begun = (attempts: string[]) =>
	until("the attempts to begin", async () => {
		const [sessions, active] = [await Promise.all(attempts.map(sessionOf)), await world.active()]
		return sessions.every((session) => session && active.includes(session))
	})
/** What the model with this name does with the goal. */
const attempt = (model: string, goal: string, ...turns: any[]) => world.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns: [...turns, { text: "(quiet)" }] })
const commit = (file: string) => shell(`echo lamp > ${file} && git add -A && git commit -qm "Light ${file}" --trailer "Role: builder" --trailer "Session: $OPENCODE_SESSION_ID"`)
/** What everybody could read about it in the tracker. */
const told = async (duel: string) => {
	const all = await world.records()
	const { fields } = all.find(({ id }) => id === duel)!
	const ids = [fields.task, ...fields.attempts]
	return all.filter((one) => ids.includes(one.id) || (one.kind === "event" && ids.includes(one.fields.task)))
}

test("one task runs three times, nobody can tell whose an attempt is, and the winner goes on to review", async () => {
	const { id: project, folder } = await world.project("rooms")
	const coordinator = await world.session(folder)
	const goal = "Light the rooms"
	attempt("heron-2", goal, { ...commit("a"), wait: 1000 }, end("done", "As Heron 2 I lit them."))
	attempt("wagtail-3", goal, commit("b"), { ...end("done", "Lit."), wait: 2500 })
	attempt("reed-4", goal, { ...commit("c"), wait: 1000 }, end("failed", "Reed 4 of Meadow found no lamp."))
	const { duel, task, attempts } = await world.duel(project, folder, goal, THREE)
	await begun(attempts)
	const sessions = await Promise.all(attempts.map(sessionOf))
	const infos = await Promise.all(sessions.map((session) => world.info(session)))
	expect(infos.map(({ model }) => `${model.providerID}/${model.id}`)).toEqual(["first/heron-2", "first/wagtail-3", "second/reed-4"])
	expect(infos.map(({ title }) => title)).toEqual(["A", "B", "C"].map((letter) => `Attempt ${letter}: ${goal}`))
	expect(new Set(infos.map(({ location }) => location.directory)).size).toBe(3)
	expect(sessions.every((session) => session.startsWith("ses_duel"))).toBe(true)
	// The first ones are through long before the last, and nobody hears of it.
	await until("the first to be done", async () => (await state(attempts[0]!)) === "done")
	expect(await state(attempts[1]!)).toBe("working")
	expect(await world.events(attempts[0])).toEqual([])
	expect(await state(task)).toBe("working")

	await until("the choice to be due", async () => (await state(task)) === "needs_user")
	await until("the timeline to say so", async () => (await world.events(task)).length > 0)
	const results = (await Promise.all(attempts.map((id) => world.events(id)))).flat()
	expect(results.map(({ what, text, why }) => [what, text, why])).toEqual([
		["finished", "As [hidden] I lit them.", "I checked."],
		["finished", "Lit.", "I checked."],
		["failed", "[hidden] of [hidden] found no lamp.", undefined],
	])
	expect(new Set(results.map(({ at }) => at)).size).toBe(1)
	expect((await world.events(task)).map(({ what, text }) => [what, text])).toEqual([["asked", `2 of 3 attempts have a result, and you choose: ${goal}`]])
	expect(JSON.stringify(await told(duel))).not.toMatch(NAMES)
	expect((await heard(coordinator)).join()).not.toMatch(/Attempt|lit them|duel/i)
	expect(await world.use(coordinator, "task_list", {})).not.toContain(attempts[0]!)
	expect(await world.use(coordinator, "task_go_on", { task: attempts[0], text: "Go" })).toContain("belongs to a duel")
	expect(await world.use(coordinator, "message_send", { to: sessions[0], text: "Who are you?" })).toContain("attempt in a duel")

	world.answer("chose yours", end("done", "The pull request is open.", { pull_requests: ["https://github.com/own/lamps/pull/2"] }))
	await world.choose(duel, { winner: attempts[1]! })
	await until("the winner to go on and end", async () => (await heard(coordinator)).some((text) => text.includes("> The pull request is open.")), 30_000)
	expect((await Promise.all(attempts.map((id) => world.task(id)))).map(({ fields }) => fields.model)).toEqual(THREE)
	expect(await Promise.all([task, ...attempts].map(state))).toEqual(["done", "done", "done", "failed"])
	expect((await heard(sessions[1]!)).filter((text) => text.includes("chose yours"))).toHaveLength(1)
	expect((await heard(sessions[0]!)).some((text) => text.includes("chose yours"))).toBe(false)
	expect((await heard(coordinator)).filter((text) => text.includes("Attempt B won the duel"))).toHaveLength(1)
	for (const [nth, model] of THREE.entries()) expect((await world.events(attempts[nth])).filter(({ what }) => what === "decided")).toMatchObject([{ text: `Attempt ${"ABC"[nth]} was ${model.provider}/${model.id}`, why: "It took less than a minute." }])
	expect((await world.events(task)).at(-1)).toMatchObject({ what: "decided", text: `Attempt B won the duel, and its work goes on to review: ${goal}` })
	expect(await world.use(coordinator, "task_go_on", { task: attempts[0], text: "Go" })).toContain("belongs to a duel")
}, LIMIT)

test("nothing of the others is merged, and the winner's work is", async () => {
	const { id: project, folder } = await world.project("painted", {}, true)
	const coordinator = await world.session(folder)
	const goal = "Paint it"
	for (const model of ["heron-2", "wagtail-3"]) attempt(model, goal, commit(`paint-${model.length}`), end("done", "Painted."))
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the choice to be due", async () => (await state(task)) === "needs_user")
	const sessions = await Promise.all(attempts.map(sessionOf))
	const trees = await Promise.all(sessions.map(async (session) => (await world.info(session)).location.directory as string))
	const reviewer = await world.session(folder, "reviewer")
	const merge = async (nth: number, number: number) => {
		const sha = world.git(trees[nth]!, "rev-parse", "HEAD")
		world.git(trees[nth]!, "push", "-qf", join(world.home, "lamps.git"), `HEAD:refs/heads/attempt-${number}`)
		world.github.open(number, "Paint it", [{ sha, message: world.git(trees[nth]!, "log", "-1", "--format=%B") }])
		await world.use(reviewer, "review_pull", { pull: number, commit: sha, verdict: "approved", summary: "Good." })
		return world.use(coordinator, "merge_pull", { pull: number, why: "It is approved" })
	}
	for (const nth of [0, 1]) expect(await merge(nth, 10 + nth)).toContain("attempt in a duel that the user didn't choose or hasn't chosen yet")
	world.answer("chose yours", end("done", "Open."))
	await world.choose(duel, { winner: attempts[0]! })
	await until("the winner to end again", async () => (await heard(coordinator)).some((text) => text.includes("> Open.")), 30_000)
	expect(await merge(1, 21)).toContain("attempt in a duel that the user didn't choose")
	expect(world.github.merges).toEqual([])
	expect(await merge(0, 20)).not.toStartWith("Error")
	expect(world.github.merges.map(({ number }) => number)).toEqual([20])
	expect((await world.task(attempts[0]!)).fields.commits).toHaveLength(1)
	expect((await world.task(attempts[1]!)).fields.commits ?? []).toEqual([])
}, LIMIT)

test("an attempt doesn't find the others, and doesn't publish", async () => {
	const { id: project, folder } = await world.project("alone")
	await world.session(folder)
	const goal = "Stay alone"
	attempt("wagtail-3", goal, commit("other"), { ...end("done", "Secret of the other."), wait: 1 })
	world.answers.unshift({ model: "heron-2", said: `What to do:\n> ${goal}`, turns: [{ text: "One moment.", wait: 1500 }] })
	const { attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the other to be done", async () => (await state(attempts[1]!)) === "done").catch(async (problem) => {
		// It failed once on GitHub and never again, so it says what there is to know.
		const all = await Promise.all(attempts.map(async (id) => ({ ...(await world.task(id)).fields, said: await sessionOf(id).then(heard).catch(String) })))
		throw new Error(`${problem.message}. The attempts: ${JSON.stringify(all, null, 1)}\nThe server: ${world.log().split("\n").slice(-60).join("\n")}`)
	})
	const [mine, other] = await Promise.all(attempts.map(sessionOf))
	const tree = (await world.info(other!)).location.directory as string
	await world.idle(mine!)
	const offered = world.calls.filter(({ model }) => model === "heron-2").at(-1)
	expect(offered).toBeDefined()
	expect(await world.use(mine!, "task_list", {})).not.toContain(other!)
	for (const [tool, input, why] of [
		["message_send", { to: other, text: "What did you do?" }, "You work on this alone"],
		["message_send", { to: "coordinator", text: "Who else?" }, "You work on this alone"],
		["note_decision", { text: "I am Heron 2", why: "x" }, "attempt in a duel"],
		["read", { path: join(tree, "other") }, "You work on this alone"],
		["glob", { pattern: "**/*", path: join(tree, "..") }, "You work on this alone"],
		["grep", { pattern: "lamp", path: tree }, "You work on this alone"],
		["shell", { command: `cat ${tree}/other` }, "You work on this alone"],
		["shell", { command: "ls .." }, "You work on this alone"],
		["shell", { command: "cat ../*/other" }, "You work on this alone"],
		["shell", { command: "git worktree list" }, "You work on this alone"],
		["shell", { command: "git log --all --oneline" }, "You work on this alone"],
		["shell", { command: "git branch -a" }, "You work on this alone"],
		["shell", { command: "git switch -c light" }, "it is yours alone"],
		["shell", { command: "git stash" }, "All attempts share one repository"],
		["shell", { command: `ls ${folder}/.git/refs/heads` }, "You work on this alone"],
		["shell", { command: `rm ${folder}/.git/refs/heads/main` }, "You work on this alone"],
		["glob", { pattern: "*", path: join(folder, ".git/worktrees") }, "You work on this alone"],
		["write", { path: join(folder, ".git/refs/heads/x"), content: "x" }, "You work on this alone"],
		["shell", { command: "git push -u origin mine" }, "before the user has chosen"],
		["shell", { command: "git -C . push origin mine" }, "before the user has chosen"],
		["shell", { command: "gh pr create --fill" }, "before the user has chosen"],
		["opencode_session_read", { sessionID: other }, "attempt in a duel"],
		["execute", { code: "return await tools.opencode.worktree_list({})" }, "You work on this alone"],
		["execute", { code: `return await tools.opencode.worktree_remove({ directory: ${JSON.stringify(tree)} })` }, "You work on this alone"],
	] as const) {
		const said = await world.use(mine!, tool, input)
		expect([tool, JSON.stringify(input), said]).toEqual([tool, JSON.stringify(input), expect.stringContaining(why)])
	}
	// With the real tracker, whose tools the stand-in has not.
	if (process.env.PROJECTILE_COMMITTING_TRACKER)
		for (const [tool, input] of [["tracker_list", { kind: "task" }], ["execute", { code: "return await tools.tracker.list({ kind: 'task' })" }]] as const) {
			const said = await world.use(mine!, tool, input)
			expect([tool, said]).not.toEqual([tool, expect.stringContaining(other!)])
		}
	// What it needs for its own work goes on.
	const branches = await Promise.all([mine!, other!].map(async (session) => world.git((await world.info(session)).location.directory, "branch", "--show-current")))
	expect(branches).toEqual([expect.stringMatching(/^duel-[0-9a-f]{12}$/), expect.stringMatching(/^duel-[0-9a-f]{12}$/)])
	expect(new Set(branches).size).toBe(2)
	for (const command of ["git add -A && git commit -q --allow-empty -m 'Push each worktree'", "git branch --show-current", "ls . && cat README.md", "git log --oneline -3", "cat sub/../README.md; echo sub/../ok"]) expect([command, await world.use(mine!, "shell", { command })]).toEqual([command, expect.not.stringContaining("You work on this alone")])
	expect(existsSync(join(tree, "other"))).toBe(true)
	// Somebody outside of the duel doesn't read them either.
	const builder = await world.session(folder, "builder")
	expect(await world.use(builder, "opencode_session_read", { sessionID: other })).toContain("attempt in a duel")
}, LIMIT)

test("an attempt that can't begin, stops or fails doesn't stop the others, and a tie and none end it", async () => {
	const { id: project, folder } = await world.project("fails")
	const coordinator = await world.session(folder)
	const goal = "Fix it"
	attempt("heron-2", goal, end("done", "Fixed."))
	world.answers.unshift({ model: "wagtail-3", said: `What to do:\n> ${goal}`, turns: [{ fail: { status: 400, message: "wagtail-3 says no, like every Quillfish" } } as any] })
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL, { provider: "first", id: "nobody-7" }])
	await until("the choice to be due", async () => (await state(task)) === "needs_user", 40_000)
	const results = (await Promise.all(attempts.map((id) => world.events(id)))).flat()
	expect(results.map(({ what }) => what)).toEqual(["finished", "failed", "failed"])
	expect(results[1].text).toBe("It stopped with an error.")
	// The words of a provider can tell who it is without any name that is known.
	expect(JSON.stringify(results)).not.toContain("Quillfish")
	expect(results[2].text).toBe("It couldn't be started.")
	expect(JSON.stringify(await told(duel))).not.toMatch(/heron|wagtail|nobody/i)
	await world.choose(duel, "tie")
	await until("the duel to be over", async () => (await state(task)) === "done")
	// It isn't woken for that, and reads it when it runs next.
	await world.say(coordinator)
	await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes("ended in a tie")))
	await Bun.sleep(1500)
	expect(await state(attempts[0]!)).toBe("done")
	expect((await heard(await sessionOf(attempts[0]!))).some((text) => text.includes("chose yours"))).toBe(false)

	// Given up in the middle: whoever still works is stopped.
	const slow = "Take long"
	for (const model of ["heron-2", "wagtail-3"]) world.answers.unshift({ model, said: `What to do:\n> ${slow}`, turns: [{ text: "Working", wait: 60_000 }] })
	const second = await world.duel(project, folder, slow, [HERON, WAGTAIL])
	await begun(second.attempts)
	const workers = await Promise.all(second.attempts.map(sessionOf))
	await world.choose(second.duel, "none")
	await until("all to be over", async () => (await Promise.all([second.task, ...second.attempts].map(state))).every((one) => one === "failed"))
	await until("both to be stopped", async () => !(await world.active()).some((one) => workers.includes(one)))
}, LIMIT)

test("a question of an attempt reaches the user at once, and its answer goes on with it", async () => {
	const { id: project, folder } = await world.project("asks")
	await world.session(folder)
	const goal = "Pick a color"
	attempt("heron-2", goal, end("needs_user", "Heron asks: red or blue?"))
	attempt("wagtail-3", goal, end("done", "It is green."))
	const { task, attempts, duel } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the question", async () => (await world.events(attempts[0])).length === 1 && (await state(task)) === "needs_user")
	expect((await world.events(attempts[0]))[0]).toMatchObject({ what: "asked", text: "[hidden] asks: red or blue?" })
	expect((await world.events(attempts[1]))).toEqual([])
	const session = await sessionOf(attempts[0]!)
	world.answer("Take blue", end("done", "It is blue."))
	await world.call("POST", `session/${session}/prompt`, { text: "Take blue", metadata: { "projectile-committing-by": "user" } })
	await until("the results", async () => (await world.events(attempts[1])).length === 1)
	expect((await world.events(attempts[0])).map(({ what, text }) => [what, text])).toEqual([["asked", "[hidden] asks: red or blue?"], ["finished", "It is blue."]])
	expect(JSON.stringify(await told(duel))).not.toMatch(NAMES)
}, LIMIT)

test("an attempt that fails after its question was answered doesn't have the question for a result", async () => {
	const { id: project, folder } = await world.project("asks-and-fails")
	await world.session(folder)
	const goal = "Pick another color"
	attempt("heron-2", goal, end("needs_user", "Heron asks: red or blue?"))
	attempt("wagtail-3", goal, end("done", "It is green."))
	const { attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the question", async () => (await world.events(attempts[0])).length === 1)
	world.answer("Take red", { fail: { status: 400, message: "No such thing" } } as any)
	await world.call("POST", `session/${await sessionOf(attempts[0]!)}/prompt`, { text: "Take red", metadata: { "projectile-committing-by": "user" } })
	await until("the results", async () => (await world.events(attempts[1])).length === 1)
	expect((await world.events(attempts[0])).map(({ what, text }) => [what, text])).toEqual([["asked", "[hidden] asks: red or blue?"], ["failed", "It stopped with an error."]])
}, LIMIT)

test("only the user starts a duel: several models by an agent are a suggestion, and nobody starts its parts", async () => {
	const { folder } = await world.project("suggests")
	const coordinator = await world.session(folder)
	const said = await world.use(coordinator, "task_start", { goal: "Compare them", models: THREE, kind_of_work: "tests", why: "Nobody knows who is good at it" })
	expect(said).toContain("The user sees the suggestion")
	const { id, made, fields, revision: suggested } = (await world.records("duel")).at(-1)!
	expect(made.by).toEqual({ agent: coordinator })
	expect([fields.kind_of_work, fields.attempts.length]).toEqual(["tests", 3])
	const tasks = await Promise.all([fields.task, ...fields.attempts].map((one: string) => world.task(one)))
	expect(tasks.map(({ fields }): unknown[] => [fields.state, fields.model])).toEqual([["next", undefined], ...THREE.map((model) => ["next", model])])
	expect(await world.use(coordinator, "task_start", { task: fields.attempts[0], why: "x" })).toContain("belongs to a duel")
	// Also when the agent says with the tracker's own tools that it runs.
	for (const task of tasks) await world.use(coordinator, "tracker_save", { id: task.id, revision: task.revision, kind: "task", fields: { ...task.fields, state: "working" } })
	await Bun.sleep(2000)
	expect((await Promise.all([fields.task, ...fields.attempts].map((one: string) => world.task(one)))).map(({ fields }) => fields.session)).toEqual([undefined, undefined, undefined, undefined])
	// One that names somebody else's task changes nothing about that.
	const { id: project } = (await world.records("project")).find(({ fields }) => fields.directory === folder)!
	attempt("standin", "Mine alone", end("done", "Done alone."))
	await world.use(coordinator, "tracker_save", { id: "duel_forged0123456789", revision: 0, kind: "duel", fields: { project, task: "task_strangers01234567", attempts: ["task_strangers01234567"], kind_of_work: "tests" } })
	await world.save("task_strangers01234567", { project, goal: "Mine alone", place: { folder }, check: "", state: "working", position: 9 })
	await until("the user's task to be done", async () => (await state("task_strangers01234567")) === "done")
	expect(await world.use(coordinator, "task_list", {})).toContain("task_strangers01234567")
	expect((await world.records("duel")).find((one) => one.id === id)!.revision).toBe(suggested)
	expect(await world.use(coordinator, "task_start", { goal: "Compare", models: [HERON, WAGTAIL], kind_of_work: "tests", where: "folder", why: "x" })).toContain("can't work in the same folder")
}, LIMIT)

/** An agent saves a record with the tracker's own tools. */
const saves = (session: string, id: string, fields: object, revision = 0) => world.tracker!.save({ agent: session }, id, revision, fields)

test("a duel that somebody changed before it began, or that isn't all there, doesn't begin", async () => {
	const { id: project, folder } = await world.project("changed")
	const coordinator = await world.session(folder)
	const goal = "Change me"
	const ids = { duel: "duel_changed", task: "task_changed", attempts: ["task_changeda", "task_changedb"] }
	const task = { project, goal, agent: "builder", check: "x", place: { new_worktree: { of: folder } }, state: "working", position: 1 }
	await world.save(ids.duel, { project, task: ids.task, attempts: ids.attempts, kind_of_work: "tests" })
	await world.save(ids.task, task)
	const { revision } = await world.save(ids.attempts[0]!, { ...task, model: HERON })
	if (world.tracker) saves(coordinator, ids.attempts[0]!, { ...task, model: HERON, permissions: "full_access" }, revision)
	await Bun.sleep(1500)
	// The second one isn't written yet, and nothing that is there starts by itself.
	for (const id of [ids.task, ids.attempts[0]!]) expect((await world.task(id)).fields.session).toBeUndefined()
	if (!world.tracker) return
	await world.save(ids.attempts[1]!, { ...task, model: WAGTAIL })
	await until("it to be refused", async () => (await world.events(ids.attempts[0])).some(({ why }) => why?.includes("Somebody else changed it")))
	expect(await Promise.all(ids.attempts.map(state))).toEqual(["failed", "failed"])
	expect((await world.sessions()).filter(({ title }) => title?.includes(goal))).toEqual([])
}, LIMIT)

test("a duel that the user takes back gives its attempts nothing any more, and starts nobody else", async () => {
	if (!world.tracker) return
	for (const how of ["its record is removed", "what was given is put back", "an agent hides that it was stopped"]) {
		const { id: project, folder } = await world.project(`taken-${how.length}`)
		const coordinator = await world.session(folder)
		const goal = `Take it back, because ${how}`
		for (const model of ["heron-2", "wagtail-3"]) world.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns: [{ text: "Working", wait: 60_000 }] })
		const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
		await begun(attempts)
		const sessions = await Promise.all(attempts.map(sessionOf))
		if (how.startsWith("its record")) {
			world.tracker.records.delete(duel)
			world.tracker.revision++
		} else if (how.startsWith("an agent")) {
			await world.tracker.unseen(async () => {
				const { revision, fields } = await world.task(task)
				await world.save("event_stopgiven", { project, task, who: "user", what: "failed", text: "Stopped it", at: Date.now() })
				const stopped = await world.save(task, { ...fields, state: "failed" }, revision)
				saves(coordinator, task, { ...fields, state: "working" }, stopped.revision)
			})
		} else {
			const { revision, fields } = await world.task(task)
			await world.save(task, { ...fields, state: "next" }, revision)
		}
		await until("both to be stopped", async () => (await Promise.all(attempts.map(state))).join() === "failed,failed" && !(await world.active()).some((one) => sessions.includes(one))).catch(async (problem) => {
			throw new Error(`${how}: ${problem.message}, but it is ${JSON.stringify([await world.task(task), await Promise.all(attempts.map(state)), await world.active(), sessions])}\n${world.log().split("\n").filter((line) => line.includes("tasks:")).slice(-10).join("\n")}`)
		})
		// Somebody wakes one: it may do nothing by itself.
		world.answer("Go on.", shell("touch made-afterward"))
		await world.call("POST", `session/${sessions[0]}/prompt`, { text: "Go on.", metadata: { "projectile-committing-by": { program: "another" } } })
		await until("its step", async () => (await world.steps(sessions[0]!)).some((step) => step.state.status === "error"))
		expect(JSON.stringify((await world.steps(sessions[0]!)).at(-1)?.state)).toContain("took back the duel")
		expect(existsSync(join((await world.info(sessions[0]!)).location.directory, "made-afterward"))).toBe(false)
		await Bun.sleep(1000)
		expect((await world.task(task)).fields.session).toBeUndefined()
		expect((await world.sessions()).filter(({ title }) => title?.includes(goal))).toHaveLength(2)
	}
}, LIMIT)

test("what an agent makes of the given task doesn't end the duel, also when the user saves the task afterward", async () => {
	if (!world.tracker) return
	const { id: project, folder } = await world.project("meddled")
	const coordinator = await world.session(folder)
	const goal = "Hold on to it"
	for (const model of ["heron-2", "wagtail-3"]) world.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns: [{ text: "Working", wait: 60_000 }] })
	const { task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await begun(attempts)
	const meddle = async (wanted: string) => {
		for (const to of ["done", "next", "failed"]) {
			const { revision, fields } = await world.task(task)
			saves(coordinator, task, { ...fields, state: to }, revision)
			await until(`"${to}" to be put right as "${wanted}"`, async () => (await state(task)) === wanted)
			const now = await world.task(task)
			await world.save(task, { ...now.fields, position: now.fields.position + 1 }, now.revision)
			await Bun.sleep(1000)
		}
	}
	await meddle("working")
	expect(await Promise.all(attempts.map(state))).toEqual(["working", "working"])
	// The user stops both, so the choice is due.
	for (const id of attempts) {
		const { revision, fields } = await world.task(id)
		await world.save(id, { ...fields, state: "failed" }, revision)
	}
	await until("the choice to be due", async () => (await state(task)) === "needs_user", 30_000)
	await meddle("needs_user")
	// The user's own word still counts.
	const { revision, fields } = await world.task(task)
	await world.save(task, { ...fields, state: "failed" }, revision)
	await Bun.sleep(1500)
	expect(await state(task)).toBe("failed")
}, LIMIT)

test("the user's word about the given task holds, also when it comes just as the duel is written into it", async () => {
	if (!world.tracker) return
	const { id: project, folder } = await world.project("crossing")
	const coordinator = await world.session(folder)
	const goal = "Cross it"
	for (const model of ["heron-2", "wagtail-3"]) world.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns: [{ text: "Working", wait: 60_000 }] })
	const { task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await begun(attempts)
	const tracker = world.tracker
	tracker.before = (id, { state }) => {
		if (id !== task || state !== "working") return
		tracker.before = undefined
		const { revision, fields } = tracker.records.get(task)!
		tracker.save("user", task, revision, { ...fields, state: "next" })
	}
	const { revision, fields } = await world.task(task)
	saves(coordinator, task, { ...fields, state: "done" }, revision)
	await until("the user's word to come", () => tracker.before === undefined)
	await until("both to be stopped", async () => (await Promise.all(attempts.map(state))).join() === "failed,failed")
	expect(await state(task)).toBe("next")
}, LIMIT)

test("the winner goes on by itself when the server ends just after its task was set to work again", async () => {
	if (!world.tracker) return
	const { id: project, folder } = await world.project("ends-between")
	const coordinator = await world.session(folder)
	const goal = "Survive it"
	for (const model of ["heron-2", "wagtail-3"]) world.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns: [end("done", `${model === "heron-2" ? "One" : "Two"}.`), { text: "(quiet)" }] })
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the choice to be due", async () => (await state(task)) === "needs_user", 30_000)
	const winner = await sessionOf(attempts[1]!)
	// Only then all that follows the choice is done in one go.
	await until("the winner to be quiet", async () => !(await world.active()).includes(winner))
	// Then it isn't the user's word any more, and only what the program remembers of each change says that nothing was taken away.
	const { revision, fields } = await world.task(attempts[1]!)
	saves(coordinator, attempts[1]!, { ...fields, check: "It is bright" }, revision)
	await Bun.sleep(1000)
	world.answer("chose yours", end("done", "Open."))
	const again = await world.killAt(true, (id, { state }) => id === attempts[1] && state === "working")
	await world.choose(duel, { winner: attempts[1]! })
	await again()
	await until("the winner to end again", async () => (await world.events(attempts[1]!)).some(({ text }) => text.includes("Open.")), 40_000)
	expect((await world.events(attempts[1]!)).filter(({ what }) => what === "asked")).toEqual([])
}, LIMIT)

/** A duel that `heron-2` won, whose Worker does `turns` then and is in the first of them. */
async function won(name: string, ...turns: object[]) {
	const { id: project, folder } = await world.project(name)
	const coordinator = await world.session(folder)
	const goal = `Win, ${name}`
	for (const model of ["heron-2", "wagtail-3"]) world.answers.unshift({ model, said: `What to do:\n> ${goal}`, turns: [end("done", "Lit."), { text: "(quiet)" }] })
	world.answer("chose yours", ...(turns as any[]))
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the choice to be due", async () => (await state(task)) === "needs_user", 30_000)
	const [winner, session] = [attempts[0]!, await sessionOf(attempts[0]!)]
	await world.choose(duel, { winner })
	await until("its next step", async () => (await world.steps(session)).at(-1)?.state.status === "running" && (await state(winner)) === "working")
	return { winner, session, coordinator, goal }
}

test("the user stops the winner of a duel, and the same Worker goes on when they start it again", async () => {
	const { winner, session } = await won("and be stopped", shell("sleep 60"), end("done", "Not this one."))
	world.answer("The user has you go on", end("done", "It is open now."))
	const now = await world.task(winner)
	await world.save(winner, { ...now.fields, state: "failed" }, now.revision)
	await until("it to stop", async () => !(await world.active()).includes(session))
	const { fields, revision } = await world.task(winner)
	await world.start(winner, { ...fields }, revision)
	await until("its end", async () => (await state(winner)) === "done")
	expect(await sessionOf(winner)).toBe(session)
}, LIMIT)

test("a winner that is started again with something else gets a Worker like any other task", async () => {
	if (!world.tracker) return
	const REED = { provider: "second", id: "reed-4" }
	for (const [name, change] of [["with another model", { model: REED }], ["with another check", { check: "It is bright." }]] as const) {
		const { winner, session, coordinator, goal } = await won(name, shell("sleep 60"))
		const word = async (state: string) => {
			const { fields, revision } = await world.task(winner)
			return state === "working" ? world.start(winner, { ...fields }, revision) : world.save(winner, { ...fields, state }, revision)
		}
		await word("failed")
		await until("it to stop", async () => !(await world.active()).includes(session))
		world.answers.unshift({ said: `What to do:\n> ${goal}`, turns: [end("done", "It is open."), { text: "(quiet)" }] })
		const { fields, revision } = await world.task(winner)
		saves(coordinator, winner, { ...fields, ...change }, revision)
		await word("working")
		await until("another Worker to be through", async () => {
			// An agent changed it, so the user may be shown what it gives first.
			if ((await world.events(winner)).at(-1)?.text.startsWith("Start it like that?") && (await state(winner)) !== "working") await word("working")
			return (await state(winner)) === "done" && (await sessionOf(winner)) !== session
		})
		const next = await sessionOf(winner)
		expect(next).not.toStartWith("ses_duel")
		const { title, model } = await world.info(next)
		expect(title).not.toContain("Attempt")
		const wanted = "model" in change ? REED : HERON
		expect({ provider: model!.providerID, id: model!.id }).toEqual(wanted)
		expect((await world.task(winner)).fields.model).toEqual(wanted)
		const [first] = await heard(next)
		expect(first).not.toContain("Others got the same task")
		// Its first conversation belongs to no task any more, and is still that of the winner.
		expect(await world.use(coordinator, "opencode_session_read", { sessionID: session })).not.toContain("attempt in a duel")
	}
}, LIMIT)

test("the winner of a duel goes on with one click when it is held back afterward", async () => {
	if (!world.tracker) return
	const gate = join(world.home, "gate-winner")
	const { winner, session, coordinator } = await won("and be held back", shell(`while [ ! -e ${gate} ]; do sleep 0.1; done`), shell("touch won"))
	world.answer("The user has you go on", shell("touch won"), end("done", "It is open now."))
	await Bun.sleep(1000)
	await world.tracker.unseen(async () => {
		for (const position of [7, 8]) {
			const { revision, fields } = await world.task(winner)
			saves(coordinator, winner, { ...fields, position }, revision)
		}
	})
	writeFileSync(gate, "")
	await until("the question", async () => (await state(winner)) === "needs_user")
	expect((await world.events(winner)).at(-1)).toMatchObject({ what: "asked", asks: "go_on" })
	const { fields, revision } = await world.task(winner)
	await world.start(winner, { ...fields }, revision)
	await until("its end", async () => (await state(winner)) === "done")
	expect(await sessionOf(winner)).toBe(session)
	expect(existsSync(join((await world.info(session)).location.directory, "won"))).toBe(true)
}, LIMIT)

for (const [way, then] of [["is allowed", "done"], ["is over, because the user gives up the duel", "failed"], ["is over, because the user puts back what was given", "failed"], ["is over, because the user chooses the other one", "failed"]] as const)
	test(`an attempt whose change was missed is held back until its step ${way}, and nobody hears its model`, async () => {
		if (!world.tracker) return
		const { id: project, folder } = await world.project(`held-${way.length}`)
		const coordinator = await world.session(folder)
		const goal = `Hold it until its step ${way}`
		const gate = join(world.home, `gate-${way.length}`)
		world.answers.unshift({ model: "heron-2", said: `What to do:\n> ${goal}`, turns: [shell(`while [ ! -e ${gate} ]; do sleep 0.1; done`), shell("touch held-step"), end("done", "One."), { text: "(quiet)" }] })
		world.answers.unshift({ model: "wagtail-3", said: `What to do:\n> ${goal}`, turns: [end("done", "Two."), { text: "(quiet)" }] })
		const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
		const attempt = attempts[0]!
		await begun(attempts)
		const session = await sessionOf(attempt)
		await until("its first step to run", async () => (await world.steps(session))[0]?.state.status === "running")
		await Bun.sleep(1000)
		await world.tracker.unseen(async () => {
			for (const position of [3, 4]) {
				const { revision, fields } = await world.task(attempt)
				saves(coordinator, attempt, { ...fields, position }, revision)
			}
		})
		writeFileSync(gate, "")
		const pending = async () => (await world.call("GET", `session/${session}/permission`)).data as { id: string; message?: string }[]
		await until("its next step to be asked about", async () => (await pending()).length > 0 && (await state(attempt)) === "needs_user" && (await state(task)) === "needs_user")
		expect((await pending())[0]!.message).toContain("A change of this task was missed")
		const file = join((await world.info(session)).location.directory, "held-step")
		expect(existsSync(file)).toBe(false)
		// Neither its question nor what it would say about the task.
		const told = async () => (await Promise.all([task, ...attempts].map((id) => world.events(id)))).flat()
		expect((await told()).filter(({ asks, text }) => asks || text.includes("like that?"))).toEqual([])
		expect(JSON.stringify(await told())).not.toMatch(/heron|wagtail/i)
		// Nor does the program take it for shown, which would make a later start the user's word for all that the task says.
		const kept = new Database(join(world.home, ".local/share/opencode/opencode.db"), { readonly: true })
		const keys = kept.query<{ key: string }, []>("select key from kv").all().map(({ key }) => key)
		kept.close()
		expect(keys.some((key) => key.endsWith(`begun:${attempt}`))).toBe(true)
		expect(keys.filter((key) => key.endsWith(`shown:${attempt}`))).toEqual([])
		if (then === "done") {
			await world.call("POST", `session/${session}/permission/${(await pending())[0]!.id}/reply`, { decision: "once" })
			await until("the step", () => existsSync(file))
			// The rest is asked about too, because nothing says that the user wants it like this.
			await until("its end", async () => {
				for (const { id } of await pending()) await world.call("POST", `session/${session}/permission/${id}/reply`, { decision: "once" })
				return (await told()).some(({ what, text }) => what === "asked" && text.startsWith("2 of 2 attempts have a result"))
			})
			expect(JSON.stringify(await told())).not.toMatch(/heron|wagtail/i)
			return expect(await state(attempt)).toBe("done")
		}
		if (way.includes("gives up")) await world.choose(duel, "none")
		else if (way.includes("chooses")) await world.choose(duel, { winner: attempts[1]! })
		else {
			const { revision, fields } = await world.task(task)
			await world.save(task, { ...fields, state: "next" }, revision)
		}
		await until("it to be stopped", async () => (await state(attempt)) === "failed" && (await pending()).length === 0 && !(await world.active()).includes(session))
		await Bun.sleep(1000)
		expect(existsSync(file)).toBe(false)
		expect(await state(attempt)).toBe("failed")
		expect((await told()).filter(({ asks, text }) => asks || text.includes("like that?"))).toEqual([])
	}, LIMIT)

test("an attempt that wasn't chosen does nothing more by itself, and one that somebody puts back holds up nobody", async () => {
	if (!world.tracker) return
	const { id: project, folder } = await world.project("lost")
	const coordinator = await world.session(folder)
	const goal = "Lose this one"
	attempt("heron-2", goal, end("done", "Lit."))
	world.answers.unshift({ model: "wagtail-3", said: `What to do:\n> ${goal}`, turns: [{ text: "Working", wait: 60_000 }] })
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await begun([attempts[1]!])
	const { revision, fields } = await world.task(attempts[1]!)
	saves(coordinator, attempts[1]!, { ...fields, state: "next" }, revision)
	await until("the choice to be due", async () => (await state(task)) === "needs_user")
	await world.choose(duel, { winner: attempts[0]! })
	await until("the end", async () => (await state(task)) === "done")
	const lost = await sessionOf(attempts[1]!)
	world.answer("Go on.", shell("touch made-afterward"))
	await world.call("POST", `session/${lost}/prompt`, { text: "Go on.", metadata: { "projectile-committing-by": { program: "another" } } })
	await until("its step", async () => (await world.steps(lost)).some((step) => step.state.status === "error"))
	expect(JSON.stringify((await world.steps(lost)).at(-1)?.state)).toContain("didn't choose this attempt")
}, LIMIT)

test("nobody speaks for an attempt", async () => {
	if (!world.tracker) return
	const { id: project, folder } = await world.project("forged")
	const coordinator = await world.session(folder)
	const goal = "Speak for yourself"
	attempt("heron-2", goal, end("done", "Lit."))
	attempt("wagtail-3", goal, end("done", "Lit too."))
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	// Somebody takes the place of the first result, whose id can be computed.
	saves(coordinator, idOf("event", duel, 0, "result"), { project, task: attempts[0], who: { agent: coordinator }, what: "finished", text: "Forged", at: 1 })
	await until("the results", async () => (await world.events(task)).length > 0, 40_000)
	const results = (await world.records("event")).filter(({ fields }) => fields.task === attempts[0] && fields.what === "finished")
	expect(results.filter(({ made }) => (made.by as any).agent === "tasks").map(({ fields }) => fields.text)).toEqual(["Lit."])
}, LIMIT)

test("all begin with the commit that was checked out at the start, also when somebody commits meanwhile", async () => {
	if (!world.tracker) return
	const { id: project, folder } = await world.project("pinned")
	await world.session(folder)
	const goal = "Begin alike"
	attempt("heron-2", goal, end("done", "A."))
	attempt("wagtail-3", goal, end("done", "B."))
	const base = world.git(folder, "rev-parse", "HEAD")
	world.tracker.before = (id, fields: any) => {
		// The first one is about to get its worktree.
		if (!id.startsWith("task_") || !fields.session || fields.goal !== goal) return
		world.tracker!.before = undefined
		world.git(folder, "commit", "-q", "--allow-empty", "-m", "Meanwhile")
	}
	const { task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the choice to be due", async () => (await state(task)) === "needs_user", 40_000)
	expect(world.git(folder, "rev-parse", "HEAD")).not.toBe(base)
	for (const id of attempts) expect(world.git((await world.info(await sessionOf(id))).location.directory, "rev-parse", "HEAD")).toBe(base)
}, LIMIT)

test("a winner that is still busy with its attempt goes on only after it has read that it was chosen", async () => {
	const { id: project, folder } = await world.project("busy")
	const coordinator = await world.session(folder)
	const goal = "Talk on"
	attempt("heron-2", goal, end("done", "Lit."), { ...end("done", "Said once more."), wait: 4000 })
	attempt("wagtail-3", goal, end("done", "Lit too."))
	world.answer("chose yours", end("done", "It is open now."))
	const { duel, task, attempts } = await world.duel(project, folder, goal, [HERON, WAGTAIL])
	await until("the choice to be due", async () => (await state(task)) === "needs_user")
	const winner = await sessionOf(attempts[0]!)
	expect(await world.active()).toContain(winner)
	await world.choose(duel, { winner: attempts[0]! })
	await until("its result", async () => (await heard(winner)).some((text) => text.includes("chose yours")) && (await state(attempts[0]!)) === "done", 30_000)
	await world.idle(winner)
	// The Coordinator gets the result of the work that followed, and nothing of what was said for the comparison.
	await world.say(coordinator)
	await until("the Coordinator to hear it", async () => (await heard(coordinator)).some((text) => text.includes("It is open now.")))
	expect((await heard(coordinator)).join()).not.toContain("Said once more.")
}, LIMIT)

test("a duel of which not all was written down begins nothing, and is refused after a minute", async () => {
	if (!world.tracker) return
	const { id: project, folder } = await world.project("torn")
	await world.session(folder)
	const ids = { duel: "duel_torn", task: "task_torn", attempts: ["task_torna", "task_tornb"] }
	const task = { project, goal: "Half of it", agent: "builder", check: "x", place: { new_worktree: { of: folder } }, state: "working", position: 1 }
	await world.save(ids.duel, { project, task: ids.task, attempts: ids.attempts, kind_of_work: "tests" })
	await world.save(ids.task, task)
	await world.save(ids.attempts[0]!, { ...task, model: HERON })
	await Bun.sleep(1000)
	expect(await state(ids.attempts[0]!)).toBe("working")
	// As if the window had written it a minute ago.
	const record = world.tracker.records.get(ids.duel)!
	world.tracker.records.set(ids.duel, { ...record, revision: ++world.tracker.revision, made: { ...record.made, at: Date.now() - 61_000 } })
	await until("it to be refused", async () => (await world.events(ids.attempts[0])).some(({ why }) => why?.includes("Not all of it was written down")))
	expect(await state(ids.attempts[0]!)).toBe("failed")
	expect((await world.sessions()).filter(({ title }) => title?.includes("Half of it"))).toEqual([])
	// Taken away and started again, it has the same id, because that follows from the suggestion.
	const last = world.tracker.records.get(ids.duel)!
	const [again, ...attempts] = ["task_again", "task_againa", "task_againb"] as const
	world.tracker.records.delete(ids.duel)
	world.tracker.revision++
	await Bun.sleep(1000)
	await world.save(ids.duel, { ...last.fields, task: again, attempts })
	await world.save(again, task)
	for (const [at, id] of attempts.entries()) await world.save(id, { ...task, model: [HERON, WAGTAIL][at] })
	await until("both to begin", async () => (await Promise.all(attempts.map(sessionOf))).every(Boolean))
}, LIMIT)
