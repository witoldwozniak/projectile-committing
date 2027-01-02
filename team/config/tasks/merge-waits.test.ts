// A merge whose checks still run: the call returns, and the program merges later by itself, with all rules looked at again at
// that moment. The rules themselves are tested one by one in ../pull-requests/rules.test.ts.

import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test"
import { join } from "node:path"
import { type Lamps, lamps, QUICK, told } from "./merge-waits.ts"
import { until, World } from "./stand-ins.ts"

const LIMIT = 60_000
/** The last of them is the new commit of another one. */
const PULLS = 28
let world: World
let there: Lamps
beforeAll(async () => {
	world = await World.start({ starts_an_hour: 1000, check_every_seconds: 1, look_every_seconds: 0.3 }, { patience_seconds: QUICK })
	world.quiet()
	there = await lamps(world, PULLS)
}, 120_000)
afterAll(() => world?.stop())
beforeEach(() => {
	Object.assign(world.github, { workflows: ["check.yml"], files: ["lamp.txt"], others: {}, check: { status: "in_progress", conclusion: null }, jobs: [], down: false, silent: false, broken: false, deaf: false, unheard: 0 })
})

const passes = () => void (world.github.check = { status: "completed", conclusion: "success" })
const mergesOf = (pull: number) => world.github.merges.filter((merge) => merge.number === pull)
const list = async () => String(JSON.parse(await world.use(there.coordinator, "task_list", {})).content[0].text)

/** The Coordinator asks for the merge while the checks run, and is told that it waits. */
async function waiting(coordinator = there.coordinator) {
	const { pull, head } = await there.next()
	const began = Date.now()
	const said = await world.use(coordinator, "merge_pull", { pull, why: "It was dark." })
	expect(said).toContain(`Not merged yet: the reviewer approved ${head.slice(0, 7)}, and check.yml still runs on it (https://github.test/run)`)
	expect(said).toContain("End your turn")
	// The model's stand-in takes a moment too. GitHub's checks take a quarter of an hour.
	expect(Date.now() - began).toBeLessThan(10_000)
	expect(mergesOf(pull)).toEqual([])
	return { pull, head }
}

/** What the Coordinator is told when the waiting ends without a merge, once. Afterwards passing checks merge nothing. */
async function notMerged(pull: number, why: string | RegExp) {
	const says = typeof why === "string" ? expect.stringContaining(why) : expect.stringMatching(why)
	await until(`word about pull request ${pull}`, async () => (await told(world, there.coordinator, pull)).length > 0, 30_000)
	const [said, ...more] = await told(world, there.coordinator, pull)
	expect(more).toEqual([])
	expect(said).toContain(`Pull request ${pull} wasn't merged, and nobody waits for its checks any more.`)
	expect(said).toEqual(says)
	await world.idle(there.coordinator)
	expect(await list()).not.toContain("Merges that wait")
	passes()
	await Bun.sleep(2500)
	expect(mergesOf(pull)).toEqual([])
	expect(await told(world, there.coordinator, pull)).toHaveLength(1)
}

test("the call returns while the checks run, and the pull request is merged by itself when they have passed", async () => {
	const { pull, head } = await waiting()
	expect(await list()).toMatch(new RegExp(`Merges that wait for their checks.*\\n- Pull request ${pull}, “Light ${pull}”, at ${head.slice(0, 7)}, since .*https://github.com/own/lamps/pull/${pull} \\(its checks: https://github.test/run\\)`))
	// Asked again, it still waits, and for the same.
	expect(await world.use(there.coordinator, "merge_pull", { pull })).toContain("Not merged yet")
	await Bun.sleep(2000)
	expect(mergesOf(pull)).toEqual([])
	expect(await told(world, there.coordinator, pull)).toEqual([])
	passes()
	await until("the merge", () => mergesOf(pull).length === 1)
	await until("word of it", async () => (await told(world, there.coordinator, pull)).length === 1)
	expect((await told(world, there.coordinator, pull))[0]).toMatch(new RegExp(`From: the program that runs tasks, not the user\\nPull request ${pull} is merged: .*https://github.com/own/lamps/pull/${pull}\\n> Merged as [0-9a-f]{40}\\.`))
	// In the name of the Coordinator that asked, with the reviewer and the builder.
	const builder = (await world.task(there.task)).fields.session
	expect(mergesOf(pull)[0]).toMatchObject({ sha: head, commit_title: `Light ${pull} (#${pull})` })
	expect(mergesOf(pull)[0].commit_message).toMatch(new RegExp(`^Role: builder\\nSession: ${builder}\\nRole: reviewer\\nSession: ses_\\w+\\nRole: coordinator\\nSession: ${there.coordinator}$`))
	const main = world.git(join(world.home, "lamps.git"), "rev-parse", "main")
	await until("the commit at its task", async () => ((await world.task(there.task)).fields.commits ?? []).includes(main))
	const merged = (await world.events(there.task)).filter(({ what, leads_to }) => what === "merged" && leads_to.pull_request.endsWith(`/${pull}`))
	expect(merged).toEqual([expect.objectContaining({ who: { agent: there.coordinator }, why: `It was dark. The reviewer approved ${head.slice(0, 7)}, and check.yml passed on it.` })])
	await world.idle(there.coordinator)
	expect(await list()).not.toContain("Merges that wait")
	await Bun.sleep(1500)
	expect(mergesOf(pull)).toHaveLength(1)
	expect(await told(world, there.coordinator, pull)).toHaveLength(1)
}, LIMIT)

test("a check that fails is told at once with its name, while the others still run", async () => {
	const { pull, head } = await waiting()
	world.github.jobs = [
		{ name: "check", status: "in_progress", conclusion: null, html_url: "https://github.test/job/1" },
		{ name: "team (kills)", status: "completed", conclusion: "failure", html_url: "https://github.test/job/2" },
	]
	const began = Date.now()
	await until("word about it", async () => (await told(world, there.coordinator, pull)).length > 0)
	expect(Date.now() - began).toBeLessThan(8000)
	expect(world.github.check?.status).toBe("in_progress")
	await notMerged(pull, `> "team (kills)" (https://github.test/job/2) failed on ${head}, while other checks of check.yml still run. The builder has to look: https://github.test/run`)
	// And when one has failed before the Coordinator asks, the call itself says it.
	const other = await there.next()
	Object.assign(world.github, { check: { status: "in_progress", conclusion: null } })
	expect(await world.use(there.coordinator, "merge_pull", { pull: other.pull })).toMatch(/^Error.*"team \(kills\)" \(https:\/\/github.test\/job\/2\) failed on/)
	expect(await list()).not.toContain("Merges that wait")
}, LIMIT)

test("a new commit ends the waiting, also one that a reviewer approved", async () => {
	const { pull, head } = await waiting()
	const newer = world.git(join(world.home, "lamps.git"), "rev-parse", `change-${PULLS}`)
	const there_ = world.github.pulls.get(pull)!
	there_.commits.push({ sha: newer, commit: { message: world.git(join(world.home, "lamps.git"), "show", "-s", "--format=%B", newer) } })
	there_.head.sha = newer
	expect(await there.review(pull, newer, "approved")).toContain(`Approved ${newer}`)
	await notMerged(pull, new RegExp(`> Pull request ${pull} has a new commit, ${newer}, since its merge was asked for at ${head}\\. It needs a new review\\.`))
}, LIMIT)

test("an approval that is taken back while the checks run prevents the merge", async () => {
	const { pull, head } = await waiting()
	expect(await there.review(pull, head, "changes")).toContain("round 1 of 3")
	await notMerged(pull, `> The reviewer hasn't approved pull request ${pull}.`)
}, LIMIT)

test("the user's stop of the task prevents the merge, and so does closing the pull request", async () => {
	const { pull } = await waiting()
	await world.save(`event_stopped${pull}`, { project: there.project, task: there.task, who: "user", what: "failed", text: "Stopped it.", at: Date.now() })
	await notMerged(pull, `> The user stopped the task ${there.task}, which made these commits, while its merge waited, so it isn't merged.`)
	// Their word from before the Coordinator asked doesn't hold up what it asks for afterwards.
	Object.assign(world.github, { check: { status: "in_progress", conclusion: null } })
	const closed = await waiting()
	world.github.pulls.get(closed.pull)!.state = "closed"
	await notMerged(closed.pull, `> Pull request ${closed.pull} is closed, not open.`)
}, LIMIT)

test("the Coordinator calls a waiting merge off", async () => {
	const { pull } = await waiting()
	expect(await world.use(there.coordinator, "merge_pull", { pull, call_off: true })).toContain(`Called off. Pull request ${pull} isn't merged by itself any more`)
	expect(await list()).not.toContain("Merges that wait")
	passes()
	await Bun.sleep(2500)
	expect(mergesOf(pull)).toEqual([])
	expect(await told(world, there.coordinator, pull)).toEqual([])
	expect(await world.use(there.coordinator, "merge_pull", { pull: 99, call_off: true })).toMatch(/^Error.*No merge of pull request 99 waits/)
	// Only the Coordinator can, like the merge itself.
	expect(await world.use(await world.session(there.folder, "builder"), "merge_pull", { pull, call_off: true })).toStartWith("Error")
	// Asked for again, it is merged at once.
	expect(await world.use(there.coordinator, "merge_pull", { pull })).toContain("Merged as")
}, LIMIT)

test("checks that don't end, and a GitHub that doesn't answer, are told after a while", async () => {
	const { pull } = await waiting()
	const began = Date.now()
	await until("word about it", async () => (await told(world, there.coordinator, pull)).length > 0, 30_000)
	expect(Date.now() - began).toBeGreaterThan(QUICK.finish * 1000 - 5000)
	await notMerged(pull, "> The tests haven't finished after")

	Object.assign(world.github, { check: { status: "in_progress", conclusion: null } })
	const silent = await waiting()
	world.github.down = true
	const before = world.github.asked
	await Bun.sleep(QUICK.silent * 1000 - 1500)
	expect(await told(world, there.coordinator, silent.pull)).toEqual([])
	// It is asked less and less often.
	expect(world.github.asked - before).toBeLessThan(5)
	await until("word about it", async () => (await told(world, there.coordinator, silent.pull)).length > 0, 30_000)
	world.github.down = false
	await notMerged(silent.pull, /> Nothing answered for \d+ minutes of trying, so it isn't known whether its checks passed\. The last answer: GitHub answered 502/)
}, LIMIT)

test("a pull request whose checks never begin goes to the user", async () => {
	const { pull, head } = await there.next()
	const runs = world.github.check
	// No run at all, as for a change to Markdown files only.
	Object.assign(world.github, { check: undefined })
	try {
		expect(await world.use(there.coordinator, "merge_pull", { pull })).toContain(`check.yml hasn't begun on it yet`)
		await until("word about it", async () => (await told(world, there.coordinator, pull)).length > 0, 30_000)
	} finally {
		world.github.check = runs
	}
	await notMerged(pull, `> check.yml didn't run on ${head}.`)
}, LIMIT)

test("in a project whose tests have other names, a waiting merge needs all that ran, and names them", async () => {
	const running = { status: "in_progress", conclusion: null }
	const passed = { status: "completed", conclusion: "success" }
	const began = world.github.began
	const begin = async () => {
		Object.assign(world.github, { workflows: ["ci.yml", "lint.yml", "deploy.yml"], files: ["lamp.txt"], check: running, others: { "lint.yml": running } })
		const { pull, head } = await there.next()
		const said = await world.use(there.coordinator, "merge_pull", { pull })
		expect(said).toContain(`Not merged yet: the reviewer approved ${head.slice(0, 7)}, and ci.yml (https://github.test/run) and lint.yml (https://github.test/run2) still run on it.`)
		return { pull, head }
	}
	const good = await begin()
	passes()
	await Bun.sleep(2000)
	// The other one still runs.
	expect(mergesOf(good.pull)).toEqual([])
	world.github.others = { "lint.yml": passed }
	await mergedOnce(good.pull)
	expect((await told(world, there.coordinator, good.pull))[0]).toContain(`The reviewer approved ${good.head.slice(0, 7)}, and ci.yml and lint.yml passed on it.`)

	// One that began only just now has passed, and another may still come.
	const early = await begin()
	passes()
	Object.assign(world.github, { others: {}, began: Date.now() })
	await Bun.sleep(1200)
	expect(mergesOf(early.pull)).toEqual([])
	world.github.others = { "lint.yml": { status: "completed", conclusion: "failure" } }
	await notMerged(early.pull, `> lint.yml ended with "failure" on ${early.head}.`)
	world.github.began = began

	const skipped = await begin()
	passes()
	world.github.others = { "lint.yml": { status: "completed", conclusion: "skipped" } }
	await notMerged(skipped.pull, `> lint.yml ended with "skipped" on ${skipped.head}. That doesn't count as passed`)

	// What the pull request changes is looked at again too.
	const changes = await begin()
	world.github.files = [".github/workflows/ci.yml"]
	passes()
	world.github.others = {}
	await notMerged(changes.pull, `> Pull request ${changes.pull} changes the workflows that test it (.github/workflows/ci.yml)`)
}, 90_000)

test("without any tests the merge is refused at once, and nothing waits", async () => {
	const { pull } = await there.next()
	world.github.workflows = []
	expect(await world.use(there.coordinator, "merge_pull", { pull })).toMatch(/^Error.*No tests can be found for this project.*the user can merge it on GitHub/)
	expect(await list()).not.toContain("Merges that wait")
	expect(mergesOf(pull)).toEqual([])
}, LIMIT)

/** GitHub merged it once, and the Coordinator was told so once, and never anything else. */
async function mergedOnce(pull: number, coordinator = there.coordinator) {
	await until(`word that pull request ${pull} is merged`, async () => (await told(world, coordinator, pull)).length > 0, 40_000)
	await Bun.sleep(1500)
	const heard = await told(world, coordinator, pull)
	expect(heard).toHaveLength(1)
	expect(heard[0]).toMatch(new RegExp(`Pull request ${pull} is merged: .*\\n> Merged as [0-9a-f]{40}\\.`))
	expect(mergesOf(pull)).toHaveLength(1)
}

test("two merges that wait at once are both done when their checks have passed", async () => {
	const [first, second] = [await waiting(), await waiting()]
	expect(await list()).toMatch(new RegExp(`- Pull request ${first.pull},.*\\n- Pull request ${second.pull},`))
	passes()
	await mergedOnce(first.pull)
	await mergedOnce(second.pull)
}, LIMIT)

test("a merge whose answer breaks off or never comes is told as merged, also when GitHub is silent for long afterwards", async () => {
	const broken = await waiting()
	world.github.broken = true
	passes()
	await mergedOnce(broken.pull)

	Object.assign(world.github, { check: { status: "in_progress", conclusion: null }, broken: false })
	const lost = await waiting()
	world.github.silent = true
	passes()
	await until("the merge", () => mergesOf(lost.pull).length === 1)
	world.github.down = true
	// Longer than a silent GitHub is waited for before the merge was sent.
	await Bun.sleep(QUICK.silent * 1000 + 6000)
	expect(await told(world, there.coordinator, lost.pull)).toEqual([])
	Object.assign(world.github, { down: false, silent: false })
	await mergedOnce(lost.pull)
}, 90_000)

test("the Coordinator conversation that asked last for a waiting merge hears what became of it", async () => {
	const { pull } = await waiting()
	const newer = await world.session(there.folder)
	expect(await world.use(newer, "merge_pull", { pull, why: "It was dark." })).toContain("a message says when it is merged")
	passes()
	await mergedOnce(pull, newer)
	expect(await told(world, there.coordinator, pull)).toEqual([])
}, LIMIT)

test("calling off a merge that GitHub was asked for already says what is known, and the end is told", async () => {
	// GitHub merged without an answer, and says so when it is asked.
	const known = await waiting()
	world.github.silent = true
	passes()
	await until("the merge", () => mergesOf(known.pull).length === 1)
	const merged = world.github.pulls.get(known.pull)!.merge_commit_sha
	expect(await world.use(there.coordinator, "merge_pull", { pull: known.pull, call_off: true })).toContain(`Too late: it was merged before this call, as ${merged}.`)
	await Bun.sleep(1500)
	expect(await told(world, there.coordinator, known.pull)).toEqual([])
	expect(mergesOf(known.pull)).toHaveLength(1)

	// The same, while GitHub can't be asked.
	Object.assign(world.github, { check: { status: "in_progress", conclusion: null }, silent: false })
	const open = await waiting()
	world.github.silent = true
	passes()
	await until("the merge", () => mergesOf(open.pull).length === 1)
	world.github.down = true
	const said = await world.use(there.coordinator, "merge_pull", { pull: open.pull, call_off: true })
	expect(said).toContain(`GitHub was asked to merge pull request ${open.pull} already and hasn't said what became of it.`)
	expect(said).not.toContain("Called off")
	await Bun.sleep(2000)
	expect(await told(world, there.coordinator, open.pull)).toEqual([])
	Object.assign(world.github, { down: false, silent: false })
	await mergedOnce(open.pull)
}, 90_000)

test("a merge that was called off when nobody knew what became of it isn't asked for again", async () => {
	const { pull } = await waiting()
	world.github.deaf = true
	passes()
	await until("the request to merge", () => world.github.unheard > 0)
	world.github.down = true
	expect(await world.use(there.coordinator, "merge_pull", { pull, call_off: true })).toContain("hasn't said what became of it")
	const asked = world.github.unheard
	Object.assign(world.github, { down: false })
	await notMerged(pull, "> The Coordinator called it off.")
	expect(world.github.unheard).toBe(asked)
}, LIMIT)

test("when the conversation that asked is gone, nothing is merged for it", async () => {
	const asker = await world.session(there.folder)
	const { pull } = await waiting(asker)
	world.github.deaf = true
	passes()
	await until("the request to merge", () => world.github.unheard > 0)
	expect((await world.call("DELETE", `session/${asker}`)).status).toBeLessThan(300)
	await until("the conversation to be gone", async () => (await world.call("GET", `session/${asker}`)).status === 404)
	await Bun.sleep(500)
	const asked = world.github.unheard
	world.github.deaf = false
	await until("the timeline", async () => (await world.events()).some(({ what, text, why }) => what === "decided" && text === `Not merged: Light ${pull}` && why.includes("is gone")), 30_000)
	await Bun.sleep(2500)
	expect(world.github.unheard).toBe(asked)
	expect(mergesOf(pull)).toEqual([])
}, LIMIT)
