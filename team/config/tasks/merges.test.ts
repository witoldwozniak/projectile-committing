// From a task to its merged commit, and back again, with the team's own roles, a real Git repository and a stand-in for
// GitHub. The rules against a bad merge are tested one by one in ../pull-requests/rules.test.ts.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { until, World } from "./stand-ins.ts"

const LIMIT = 90_000
let world: World
let folder: string
let coordinator: string
let number = 0
beforeAll(async () => {
	world = await World.start({ starts_an_hour: 1000, check_every_seconds: 2 })
	world.quiet()
	folder = (await world.project("lamps", { "a.txt": "one\n", "b.txt": "one\n" }, true)).folder
	coordinator = await world.session(folder)
}, 90_000)
afterAll(() => world?.stop())

const state = async (id: string) => (await world.task(id)).fields.state
const task = async (goal: string, more: object = {}) => /task_[0-9a-f]+/.exec(await world.use(coordinator, "task_start", { goal, why: "To try it", ...more }))![0]
const done = (pull?: number) => ({ tools: [{ name: "task_end", input: { state: "done", summary: "It is there.", check: "I checked.", ...(pull && { pull_requests: [`https://github.com/own/lamps/pull/${pull}`] }) } }] })

/** Waits until a task is done and the Coordinator has read that. The model answers only the last of two messages that come at once,
 * so what the Coordinator is asked next could be lost otherwise. */
async function finished(id: string) {
	await until(`the task ${id}`, async () => (await state(id)) === "done")
	await until("its result", async () => JSON.stringify(await world.messages(coordinator)).includes(`My task ${id} is done`))
	await world.idle(coordinator)
}

/** The Coordinator merges, and GitHub does it without an answer. The server is killed then, and `meanwhile` comes before the next. */
async function mergedSilently(pull: number, meanwhile: () => void = () => {}) {
	world.github.silent = true
	try {
		await world.say(coordinator, { tools: [{ name: "merge_pull", input: { pull } }] })
		await until("the merge", () => world.github.merges.some((merge) => merge.number === pull))
		meanwhile()
		await world.kill()
	} finally {
		// Otherwise the tests after a failed one would hang too.
		world.github.silent = false
	}
	await world.serve()
}

/** A builder's task that changes files and has a pull request, with the head of it. */
async function built(goal: string, change: string) {
	const pull = ++number
	const command = `git fetch -q origin && git switch -q -c change-${pull} origin/main && ${change} && git add -A && git commit -q -m "${goal}" --trailer "Role: builder" --trailer "Session: $OPENCODE_SESSION_ID" && git push -q origin change-${pull}`
	world.work(goal, { tools: [{ name: "shell", input: { command, description: "Change it" } }] }, done(pull))
	const id = await task(goal)
	await finished(id)
	const head = world.git(join(world.home, "lamps.git"), "rev-parse", `change-${pull}`)
	open(pull, goal, `change-${pull}`)
	return { id, pull, head }
}

function open(pull: number, title: string, branch: string) {
	const git = (...words: string[]) => world.git(join(world.home, "lamps.git"), ...words)
	world.github.open(pull, title, git("rev-list", "--reverse", `main..${branch}`).split("\n").map((sha) => ({ sha, message: git("show", "-s", "--format=%B", sha) })))
}

async function reviewed(pull: number, commit: string, verdict = "approved") {
	world.work(`Review pull request ${pull}`, { tools: [{ name: "review_pull", input: { pull, commit, verdict, summary: "It does what it says." } }] }, done())
	const id = await task(`Review pull request ${pull}`, { agent: "reviewer" })
	await finished(id)
	return id
}

const file = (name: string) => world.git(join(world.home, "lamps.git"), "show", `main:${name}`)

test("a reviewed and tested pull request is merged, and its task knows the commit", async () => {
	const { id, pull, head } = await built("Light a", "echo two > a.txt")
	expect(await world.use(coordinator, "merge_pull", { pull })).toContain("hasn't approved")
	await reviewed(pull, head, "changes")
	expect(await world.use(coordinator, "merge_pull", { pull })).toContain("hasn't approved")
	await reviewed(pull, head)
	world.github.check!.conclusion = "failure"
	expect(await world.use(coordinator, "merge_pull", { pull })).toContain('ended with \\"failure\\"'.replaceAll("\\", ""))
	world.github.check!.conclusion = "success"
	expect(world.github.merges).toEqual([])
	expect(file("a.txt")).toBe("one")
	// Only the Coordinator merges, whoever else tries.
	expect(await world.use(await world.session(folder, "builder"), "merge_pull", { pull })).toStartWith("Error")
	expect(await world.use(coordinator, "merge_pull", { pull, why: "The first room was dark." })).toContain("Merged as")
	const main = world.git(join(world.home, "lamps.git"), "rev-parse", "main")
	expect((await world.task(id)).fields).toMatchObject({ commits: [main], pull_requests: [`https://github.com/own/lamps/pull/${pull}`], state: "done" })
	const events = await world.events()
	expect(events.filter(({ what }) => what === "merged")).toEqual([expect.objectContaining({ task: id, who: { agent: coordinator }, text: "Light a", why: `The first room was dark. The reviewer approved ${head.slice(0, 7)}, and check.yml passed on it.`, leads_to: { pull_request: `https://github.com/own/lamps/pull/${pull}` } })])
	expect(events.filter(({ what }) => what === "decided").map(({ text, why }) => [text, why])).toEqual([[`Asked for changes in pull request ${pull}: Light a`, "It does what it says."], [`Approved pull request ${pull}: Light a`, "It does what it says."]])
}, LIMIT)

test("a merge without an answer from GitHub is found out and written down once", async () => {
	const { id, pull, head } = await built("Light b", "echo two > b.txt")
	await reviewed(pull, head)
	await mergedSilently(pull)
	await world.sessions(folder)
	await until("the commit at the task", async () => ((await world.task(id)).fields.commits ?? []).length === 1, 40_000)
	// It is written down a moment after the commit.
	await until("the event", async () => (await world.events(id)).some(({ what }) => what === "merged"))
	await Bun.sleep(1000)
	expect((await world.events(id)).filter(({ what }) => what === "merged")).toHaveLength(1)
	expect(world.github.merges.filter((merge) => merge.number === pull)).toHaveLength(1)
}, LIMIT)

test("a merge whose answer breaks off is told as unknown, and not as refused", async () => {
	const { pull, head } = await built("Light dimly", "echo dim > dim.txt")
	await reviewed(pull, head)
	world.github.broken = true
	try {
		expect(await world.use(coordinator, "merge_pull", { pull })).toMatch(new RegExp(`^Error.*GitHub was asked to merge pull request ${pull} and didn't say what became of it, so it may be merged or not\\.`))
	} finally {
		world.github.broken = false
	}
	expect(world.github.merges.filter((merge) => merge.number === pull)).toHaveLength(1)
}, LIMIT)

test("GitHub may say late that it merged, and only the commit that was approved counts", async () => {
	const lost = async (goal: string, meanwhile: (pull: any) => void) => {
		const { id, pull, head } = await built(goal, `echo ${number} > late-${number}.txt`)
		await reviewed(pull, head)
		const there = world.github.pulls.get(pull)!
		let real: any
		await mergedSilently(pull, () => {
			real = { ...there, head: { ...there.head } }
			meanwhile(there)
		})
		return { id, there, real }
	}
	const commits = async (id: string) => (await world.task(id)).fields.commits ?? []
	const late = await lost("Said late", (pull) => Object.assign(pull, { state: "open", merged: false, merge_commit_sha: null }))
	await Bun.sleep(5000)
	expect(await commits(late.id)).toEqual([])
	Object.assign(late.there, late.real)
	await until("the commit at the task", async () => (await commits(late.id)).length === 1, 40_000)
	const other = await lost("Another head", (pull) => (pull.head = { sha: "f".repeat(40) }))
	await Bun.sleep(5000)
	expect(await commits(other.id)).toEqual([])
}, LIMIT)

test("a commit counts only for the task that made it, whatever it says", async () => {
	const victim = await built("Victim", "echo v > v.txt")
	const session = (await world.task(victim.id)).fields.session!
	const pull = ++number
	const command = `git fetch -q origin && git switch -q -c change-${pull} origin/main && echo x > x.txt && git add -A && git commit -q -m Forged --trailer "Role: builder" --trailer "Session: ${session}" && git push -q origin change-${pull}`
	world.work("Forge it", { tools: [{ name: "shell", input: { command, description: "Change it" } }] }, done(pull))
	const forger = await task("Forge it")
	await until("the forged commit", async () => (await state(forger)) === "done")
	open(pull, "Forged", `change-${pull}`)
	await reviewed(pull, world.git(join(world.home, "lamps.git"), "rev-parse", `change-${pull}`))
	expect(await world.use(coordinator, "merge_pull", { pull })).toContain("wasn't made by the task of that session")
	expect(world.github.merges.some((merge) => merge.number === pull)).toBe(false)
	expect((await world.task(victim.id)).fields.commits ?? []).toEqual([])
	// One of a conversation without a task isn't told to end one.
	const alone = await world.session(folder, "builder")
	const own = ++number
	world.git(folder, "fetch", "-q", join(world.home, "lamps.git"), "main")
	await world.use(alone, "shell", { command: `git switch -q -c change-${own} FETCH_HEAD && echo y > y.txt && git add -A && git commit -q -m Alone --trailer "Role: builder" --trailer "Session: ${alone}" && git push -q origin change-${own} && git switch -q main`, description: "Change it" })
	open(own, "Alone", `change-${own}`)
	await reviewed(own, world.git(join(world.home, "lamps.git"), "rev-parse", `change-${own}`))
	expect(await world.use(coordinator, "merge_pull", { pull: own })).toMatch(/has no task here.*Start a task for a builder/)
	// What an agent writes into the record can't be undone.
	const main = world.git(join(world.home, "lamps.git"), "rev-parse", "main")
	const { revision, fields } = await world.task(victim.id)
	await world.save(victim.id, { ...fields, commits: [main] }, revision)
	expect(await world.use(coordinator, "task_undo", { task: victim.id, why: "x" })).toContain("was merged here")
}, LIMIT)

test("in a folder where others work too, only who reported the pull request counts", async () => {
	const commit = (pull: number, session: string) => `git switch -q -c change-${pull} && echo ${pull} > f${pull}.txt && git add -A && git commit -q -m "In the folder ${pull}" --trailer "Role: builder" --trailer "Session: ${session}" && git push -q origin change-${pull}`
	world.git(folder, "pull", "-q", join(world.home, "lamps.git"), "main")
	const [own, forged] = [++number, ++number]
	world.work("Work in the folder", { tools: [{ name: "shell", input: { command: commit(own, "$OPENCODE_SESSION_ID"), description: "Change it" } }] }, done(own))
	const first = await task("Work in the folder", { where: "folder" })
	await until("the first", async () => (await state(first)) === "done")
	open(own, "Own", `change-${own}`)
	await reviewed(own, world.git(folder, "rev-parse", "HEAD"))
	expect(await world.use(coordinator, "merge_pull", { pull: own })).toContain("Merged as")
	const session = (await world.task(first)).fields.session!
	world.work("Work there too", { tools: [{ name: "shell", input: { command: `git fetch -q origin && git reset -q --hard origin/main && ${commit(forged, session)}`, description: "Change it" } }] }, done(forged))
	const second = await task("Work there too", { where: "folder" })
	await until("the second", async () => (await state(second)) === "done")
	open(forged, "Forged", `change-${forged}`)
	await reviewed(forged, world.git(folder, "rev-parse", "HEAD"))
	expect(await world.use(coordinator, "merge_pull", { pull: forged })).toContain("wasn't made by the task of that session")
	world.git(folder, "switch", "-q", "main")
}, LIMIT)

test("undoing a task takes back exactly its commits, in a change that is reviewed like any other", async () => {
	const { id, pull, head } = await built("Light both", "echo three > a.txt && echo new > c.txt")
	await reviewed(pull, head)
	await world.use(coordinator, "merge_pull", { pull })
	const [commit] = (await world.task(id)).fields.commits!
	// Later work, on another file and on the same one.
	const later = await built("Light more", "echo later > d.txt && echo more >> c.txt && git checkout -q origin/main -- c.txt")
	await reviewed(later.pull, later.head)
	await world.use(coordinator, "merge_pull", { pull: later.pull })

	const undo = ++number
	world.answer("Take back the task", { tools: [{ name: "shell", input: { command: "git push -q origin HEAD", description: "Push it" } }] }, done(undo))
	const said = await world.use(coordinator, "task_undo", { task: id, why: "The user wants the old lamps." })
	expect(said).toContain(commit!)
	const taken = /Started (task_[0-9a-f]+)/.exec(said)![1]!
	await until("the change", async () => (await state(taken)) === "done")
	expect(await world.use(coordinator, "task_undo", { task: id, why: "Once more" })).toContain(`The task ${taken} takes back ${id} already`)
	const worker = (await world.task(taken)).fields.session!
	const { directory } = (await world.info(worker)).location
	const branch = world.git(directory, "branch", "--show-current")
	// The difference is the task's, the other way around.
	expect(world.git(directory, "diff", "origin/main", "HEAD")).toBe(world.git(directory, "diff", commit!, `${commit}^`))
	expect(world.git(directory, "show", "-s", "--format=%B")).toContain(`Takes back ${commit}.\n\nRole: builder\nSession: ${worker}`)
	open(undo, "Take back the lamps", branch)
	await reviewed(undo, world.git(directory, "rev-parse", "HEAD"))
	expect(await world.use(coordinator, "merge_pull", { pull: undo })).toContain("Merged as")
	expect([file("a.txt"), file("d.txt")]).toEqual(["two", "later"])
	expect(() => file("c.txt")).toThrow()
	expect((await world.events(id)).at(-1)).toMatchObject({ what: "undone", who: { agent: coordinator } })
	expect(await world.use(coordinator, "task_undo", { task: id, why: "Once more" })).toContain(`was taken back already, by ${taken}`)
	expect(await world.use(coordinator, "task_undo", { task: taken.replace(/.$/, "x"), why: "x" })).toContain("has no task")
}, LIMIT)

test("what doesn't go back by itself is left to the Worker, and later work is named", async () => {
	const first = await built("Name it", "echo lamp > name.txt")
	await reviewed(first.pull, first.head)
	await world.use(coordinator, "merge_pull", { pull: first.pull })
	const second = await built("Name it better", "echo better lamp > name.txt")
	await reviewed(second.pull, second.head)
	await world.use(coordinator, "merge_pull", { pull: second.pull })
	const [commit] = (await world.task(first.id)).fields.commits!
	world.answer("Take back the task", { tools: [{ name: "task_end", input: { state: "failed", summary: "I leave it." } }] })
	const said = await world.use(coordinator, "task_undo", { task: first.id, why: "To see" })
	expect(said).toContain("Name it better")
	const worker = (await world.task(/Started (task_[0-9a-f]+)/.exec(said)![1]!)).fields.session!
	const { directory } = (await world.info(worker)).location
	await until("its first message", async () => JSON.stringify(await world.messages(worker)).includes(`These didn't go by themselves, because later work changed the same lines: ${commit}`))
	expect([world.git(directory, "status", "--porcelain"), readFileSync(join(directory, "name.txt"), "utf8")]).toEqual(["", "better lamp\n"])
	// One that failed took nothing back, so it can be tried again.
	await until("it to fail", async () => (await state(/Started (task_[0-9a-f]+)/.exec(said)![1]!)) === "failed")
	expect(await world.use(coordinator, "task_undo", { task: first.id, why: "To see again" })).toContain("Started task_")
}, LIMIT)

test("new work of a task that was taken back can be taken back by itself", async () => {
	const { id, pull, head } = await built("Paint it", "echo red > paint.txt")
	await reviewed(pull, head)
	await world.use(coordinator, "merge_pull", { pull })
	const [first] = (await world.task(id)).fields.commits!

	/** Has the task taken back, and merges that. */
	const back = async (task: string) => {
		const undo = ++number
		world.answer("Take back the task", { tools: [{ name: "shell", input: { command: "git push -q origin HEAD", description: "Push it" } }] }, done(undo))
		const said = await world.use(coordinator, "task_undo", { task, why: "The user wants it." })
		const taken = /Started (task_[0-9a-f]+)/.exec(said)![1]!
		await until("the change", async () => (await state(taken)) === "done")
		const { directory } = (await world.info((await world.task(taken)).fields.session!)).location
		open(undo, `Take back ${undo}`, world.git(directory, "branch", "--show-current"))
		await reviewed(undo, world.git(directory, "rev-parse", "HEAD"))
		expect(await world.use(coordinator, "merge_pull", { pull: undo })).toContain("Merged as")
		return { taken, said }
	}
	const { taken } = await back(id)
	expect(() => file("paint.txt")).toThrow()

	const again = ++number
	const command = `git fetch -q origin && git switch -q -c change-${again} origin/main && echo blue > paint.txt && git add -A && git commit -q -m "Paint it better" --trailer "Role: builder" --trailer "Session: $OPENCODE_SESSION_ID" && git push -q origin change-${again}`
	world.answer("Paint it better", { tools: [{ name: "shell", input: { command, description: "Change it" } }] }, done(again))
	expect(await world.use(coordinator, "task_go_on", { task: id, text: "Paint it better" })).toContain("goes on with the task")
	await until("the new work", async () => (await state(id)) === "done").catch(async (problem) => {
		// It failed once on GitHub, and nothing told why.
		const { fields } = await world.task(id)
		throw new Error(`${problem.message}, but it is ${JSON.stringify([fields, (await world.active()).includes(fields.session!), await world.events(id), (await world.messages(fields.session!)).slice(-4)])}`)
	})
	open(again, "Paint it better", `change-${again}`)
	await reviewed(again, world.git(join(world.home, "lamps.git"), "rev-parse", `change-${again}`))
	await world.use(coordinator, "merge_pull", { pull: again })
	expect(file("paint.txt")).toBe("blue")
	const second = (await world.task(id)).fields.commits!.find((commit) => commit !== first)!

	const more = await back(id)
	expect(more.said).toContain(second)
	expect(more.said).not.toContain(first!)
	expect(() => file("paint.txt")).toThrow()
	expect(await world.use(coordinator, "task_undo", { task: id, why: "x" })).toMatch(new RegExp(`was taken back already, by (${taken} and ${more.taken}|${more.taken} and ${taken})`))
	// Taking back the taking back brings the new work back, and it can be taken back again.
	await back(more.taken)
	expect(file("paint.txt")).toBe("blue")
	expect((await back(id)).said).toContain(second)
	expect(() => file("paint.txt")).toThrow()
}, 90_000)

test("a restart doesn't have a task taken back twice", async () => {
	const { id, pull, head } = await built("Hang it", "echo hung > hang.txt")
	await reviewed(pull, head)
	await world.use(coordinator, "merge_pull", { pull })
	const [begun, go] = [join(world.home, "begun"), join(world.home, "go")]
	await world.setups({ projects: { [folder]: { worktree_made: [`touch ${begun}; until [ -e ${go} ]; do sleep 0.1; done`] } } })
	try {
		await world.say(coordinator, { tools: [{ name: "task_undo", input: { task: id, why: "x" } }] })
		await until("the worktree", () => existsSync(begun))
		await world.kill()
		await world.serve()
		expect(await world.use(coordinator, "task_undo", { task: id, why: "x" })).toContain(`takes back ${id} already`)
	} finally {
		writeFileSync(go, "")
		await world.setups({})
	}
	const undos = async () => (await world.records<any>("task")).filter(({ fields }) => fields.goal.startsWith(`Take back the task ${id}`))
	await until("the first one to begin", async () => (await undos()).length === 1 && (await world.events((await undos())[0]!.id)).some(({ what }) => what === "started"))
	expect(await undos()).toHaveLength(1)
}, LIMIT)
