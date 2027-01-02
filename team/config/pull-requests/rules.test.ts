import { afterEach, beforeEach, describe, expect, test } from "bun:test"
import settings from "../opencode.json"
import { GitHub, GitHubRefused, repositoryOf, Unanswered } from "./github.ts"
import { type Book, merge, Pending, policyFor, review, signedBy, type Ledger, type Policy, type Standing, type Waiting } from "./rules.ts"

const FIRST = "a".repeat(40)
const SECOND = "b".repeat(40)
const policy: Policy = { base: "main", check: "check.yml", rounds: 3 }
const quick: Waiting = { every: 1, start: 20, finish: 60, silent: 60, answer: 1000 }
/** Long enough ago that no other run is waited for. */
const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString()
/** What a run says about the pull request's branch. */
const OURS = { head_branch: "change", head_repository: { full_name: "own/repo" }, created_at: ago(3600) }
const signed = (session: string) => `Do a thing\n\nWhy it matters.\n\nRole: builder\nSession: ${session}`
const signal = new AbortController().signal
const reviewer = { agent: "reviewer", session: "ses_reviewer", signal }
const coordinator = { agent: "coordinator", session: "ses_coordinator", signal }

/** GitHub as far as the tools use it, with one pull request. */
function fakeGitHub() {
	const state = {
		number: 7,
		pull: {
			number: 7,
			title: "Do a thing",
			state: "open",
			draft: false,
			commits: 1,
			changed_files: 1,
			mergeable: true as boolean | null,
			html_url: "https://github.test/pull/7",
			head: { sha: FIRST, ref: "change", repo: { full_name: "own/repo" } },
			created_at: ago(7200),
			closed_at: null as string | null,
			base: { ref: "main" } as { ref: string; repo?: { default_branch: string } },
		},
		commits: [{ sha: FIRST, commit: { message: signed("ses_builder") } }],
		/** The workflows on each branch. */
		workflows: { main: ["check.yml"] } as Record<string, string[]>,
		/** What the pull request changes. */
		files: [{ filename: "a.rs" }] as { filename: string; previous_filename?: string }[],
		/** Other pull requests from the same branch. */
		siblings: [] as { number: number; created_at: string; closed_at: string | null; head: { sha: string }; base: { ref: string } }[],
		/** What happened to each pull request. */
		events: {} as Record<number, { event: string; created_at: string }[]>,
		/** Runs of other workflows than check.yml, the newest first. */
		others: [] as (typeof OURS & { id: number; path: string; status: string; conclusion: string | null; html_url: string })[],
		/** Calls that GitHub refuses, by how they begin. */
		refuses: {} as Record<string, [status: number, message: string]>,
		/** What each look at the check finds. The last one stays. */
		runs: [{ id: 1, status: "completed", conclusion: "success" as string | null, html_url: "https://github.test/run" }] as
			| { id?: number; status: string; conclusion: string | null; html_url: string }[],
		/** The checks of the run, or nothing when GitHub doesn't tell them. */
		jobs: undefined as { name: string; status: string; conclusion: string | null; html_url: string }[] | undefined,
		refuseReviews: false,
		/** The answer to a merge breaks off in the middle. */
		breakMerge: false,
		onJobs: undefined as (() => unknown) | undefined,
		onRun: undefined as (() => Promise<unknown>) | undefined,
		reviews: [] as any[],
		merges: [] as any[],
		runQueries: [] as string[],
	}
	const server = Bun.serve({
		port: 0,
		hostname: "127.0.0.1",
		async fetch(request) {
			const { pathname, search } = new URL(request.url)
			const path = `${request.method} ${pathname.replace("/repos/own/repo/", "")}`
			if (request.headers.get("authorization") !== "Bearer secret") return new Response("no", { status: 401 })
			for (const [begin, [status, message]] of Object.entries(state.refuses)) if (path.startsWith(begin)) return Response.json({ message }, { status })
			if (path === `GET pulls/${state.number}`) return Response.json(state.pull)
			if (path === "GET pulls") return Response.json(new URLSearchParams(search).get("head") === "own:change" ? [...state.siblings, state.pull] : [])
			const [, about] = /^GET issues\/(\d+)\/events$/.exec(path) ?? []
			if (about) return Response.json((state.events[Number(about)] ?? []).slice((Number(new URLSearchParams(search).get("page")) - 1) * 100).slice(0, 100))
			if (path === `GET pulls/${state.number}/commits`) return Response.json(state.commits)
			const query = new URLSearchParams(search)
			const page = <Row>(rows: Row[]) => rows.slice((Number(query.get("page")) - 1) * 100, Number(query.get("page")) * 100)
			if (path === `GET pulls/${state.number}/files`) return Response.json(page(state.files))
			if (path === "GET contents/.github/workflows") {
				const names = state.workflows[query.get("ref")!]
				return names ? Response.json(names.map((name) => ({ name, type: "file" }))) : Response.json({ message: "Not Found" }, { status: 404 })
			}
			if (path === "GET actions/runs") {
				state.runQueries.push(search)
				await state.onRun?.()
				const run = state.runs.length > 1 ? state.runs.shift() : state.runs[0]
				return Response.json({ workflow_runs: page([...(run ? [{ path: ".github/workflows/check.yml", ...OURS, ...run }] : []), ...state.others]) })
			}
			if (path.startsWith("GET actions/runs/")) state.onJobs?.()
			if (path.startsWith("GET actions/runs/") && state.jobs) return Response.json({ jobs: state.jobs })
			if (path === "POST pulls/7/reviews") {
				if (state.refuseReviews) return new Response("line isn't part of the diff", { status: 422 })
				state.reviews.push(await request.json())
				return Response.json({ html_url: "https://github.test/review" })
			}
			if (path === "PUT pulls/7/merge") {
				state.merges.push(await request.json())
				if (state.breakMerge) return new Response(new ReadableStream({ start: (stream) => stream.enqueue(new TextEncoder().encode('{"sha": "')), pull: (stream) => stream.error(new Error("broken")) }))
				return Response.json({ sha: "c".repeat(40) })
			}
			return new Response("not found", { status: 404 })
		},
	})
	return { state, server, github: new GitHub("own/repo", "secret", `http://127.0.0.1:${server.port}`) }
}

function memory(): Ledger {
	const kept = new Map<string, Standing>()
	return { get: async (key) => kept.get(key), set: async (key, standing) => void kept.set(key, standing) }
}

let fake: ReturnType<typeof fakeGitHub>
let ledger: Ledger
beforeEach(() => {
	fake = fakeGitHub()
	ledger = memory()
})
afterEach(() => fake.server.stop(true))

const judge = (verdict: "approved" | "changes", commit = FIRST, caller = reviewer) =>
	review(fake.github, policy, ledger, { pull: 7, commit, verdict, summary: "Looked at it." }, caller)
const land = () => merge(fake.github, policy, ledger, { pull: 7 }, coordinator, quick)
/** The same later, for a merge that was asked for `ago` milliseconds before, at the commit `head`. */
const landLater = (ago: number, head = FIRST) => merge(fake.github, policy, ledger, { pull: 7 }, coordinator, quick, undefined, { at: Date.now() - ago, head })

function push(sha: string, message = signed("ses_builder")) {
	fake.state.pull.head.sha = sha
	fake.state.pull.commits += 1
	fake.state.commits.push({ sha, commit: { message } })
}

describe("merge", () => {
	test("an approved and tested pull request is merged at the commit that was approved", async () => {
		await judge("approved")
		await land()
		expect(fake.state.merges).toEqual([
			{
				sha: FIRST,
				merge_method: "squash",
				commit_title: "Do a thing (#7)",
				commit_message:
					"Role: builder\nSession: ses_builder\nRole: reviewer\nSession: ses_reviewer\nRole: coordinator\nSession: ses_coordinator",
			},
		])
		expect(fake.state.runQueries[0]).toContain(`event=pull_request&head_sha=${FIRST}`)
	})

	test("without a review nothing is merged", async () => {
		await expect(land()).rejects.toThrow("hasn't approved")
		expect(fake.state.merges).toEqual([])
	})

	test("a commit after the approval needs a new review", async () => {
		await judge("approved")
		push(SECOND)
		await expect(land()).rejects.toThrow("needs a new review")
		await judge("approved", SECOND)
		await land()
		expect(fake.state.merges[0].sha).toBe(SECOND)
	})

	test("a request for changes ends an earlier approval", async () => {
		await judge("approved")
		await judge("changes")
		await expect(land()).rejects.toThrow("hasn't approved")
	})

	test("an approval taken back while the tests run stops the merge", async () => {
		await judge("approved")
		fake.state.onRun = () => judge("changes")
		await expect(land()).rejects.toThrow("hasn't approved")
		expect(fake.state.merges).toEqual([])
	})

	test("says that the tests still run instead of waiting, and merges once they have passed", async () => {
		await judge("approved")
		const html_url = "https://github.test/run"
		fake.state.runs = [
			{ status: "queued", conclusion: null, html_url },
			{ status: "in_progress", conclusion: null, html_url },
			{ status: "completed", conclusion: "success", html_url },
		]
		const began = Date.now()
		const first = await land().catch((problem) => problem)
		expect(first).toBeInstanceOf(Pending)
		expect([first.run, first.pull.head.sha]).toEqual([html_url, FIRST])
		await expect(landLater(1)).rejects.toBeInstanceOf(Pending)
		expect(fake.state.merges).toEqual([])
		await landLater(2)
		expect(Date.now() - began).toBeLessThan(2000)
		// The last one is looked at once more right before the merge.
		expect(fake.state.runQueries).toHaveLength(4)
		expect(fake.state.merges).toHaveLength(1)
	})

	test("a check that failed is named at once, while the others still run", async () => {
		await judge("approved")
		fake.state.runs = [{ id: 5, status: "in_progress", conclusion: null, html_url: "https://github.test/run" }]
		fake.state.jobs = [
			{ name: "team (kills)", status: "completed", conclusion: "failure", html_url: "https://github.test/job/1" },
			{ name: "check", status: "completed", conclusion: "success", html_url: "https://github.test/job/2" },
			{ name: "whole", status: "in_progress", conclusion: null, html_url: "https://github.test/job/3" },
		]
		for (const attempt of [land, () => landLater(1)]) {
			const said = await attempt().catch((problem) => problem)
			expect(said).not.toBeInstanceOf(Pending)
			expect(said.message).toBe(`"team (kills)" (https://github.test/job/1) failed on ${FIRST}, while other checks of check.yml still run. The builder has to look: https://github.test/run`)
		}
		// While none has failed, it waits.
		fake.state.jobs = fake.state.jobs.slice(1)
		await expect(land()).rejects.toBeInstanceOf(Pending)
		// At the end of the run, the ones that failed are named too.
		fake.state.runs = [{ id: 5, status: "completed", conclusion: "failure", html_url: "https://github.test/run" }]
		fake.state.jobs = [{ name: "tracker", status: "completed", conclusion: "timed_out", html_url: "https://github.test/job/4" }]
		await expect(land()).rejects.toThrow(`ended with "failure" on ${FIRST}, in "tracker" (https://github.test/job/4). The builder has to look: https://github.test/run`)
		expect(fake.state.merges).toEqual([])
	})

	test("a merge that waited isn't done at another commit than it was asked for, whoever approved that one", async () => {
		await judge("approved")
		push(SECOND)
		await judge("approved", SECOND)
		await expect(landLater(1)).rejects.toThrow(`has a new commit, ${SECOND}, since its merge was asked for at ${FIRST}`)
		expect(fake.state.merges).toEqual([])
		// Asked for anew, it is merged.
		await land()
		expect(fake.state.merges[0].sha).toBe(SECOND)
	})

	test("a merge that waited and was done before a kill is said as done, and not done again", async () => {
		await judge("approved")
		Object.assign(fake.state.pull, { state: "closed", merged: true, merge_commit_sha: "c".repeat(40) })
		expect(await landLater(1)).toBe(`Merged as ${"c".repeat(40)}. https://github.test/pull/7`)
		await expect(landLater(1, SECOND)).rejects.toThrow("is merged already")
		await expect(land()).rejects.toThrow("is merged already")
		expect(fake.state.merges).toEqual([])
	})

	test.each(["failure", "cancelled", "skipped", "timed_out"])("tests that end with %s stop the merge", async (conclusion) => {
		await judge("approved")
		fake.state.runs = [{ status: "completed", conclusion, html_url: "https://github.test/run" }]
		await expect(land()).rejects.toThrow(`ended with "${conclusion}"`)
		expect(fake.state.merges).toEqual([])
	})

	test("tests that never start or never finish stop the merge", async () => {
		await judge("approved")
		fake.state.runs = []
		// GitHub needs a moment after a push.
		await expect(land()).rejects.toBeInstanceOf(Pending)
		await expect(landLater(10)).rejects.toBeInstanceOf(Pending)
		await expect(landLater(20)).rejects.toThrow("didn't run")
		fake.state.runs = [{ status: "in_progress", conclusion: null, html_url: "https://github.test/run" }]
		await expect(landLater(20)).rejects.toBeInstanceOf(Pending)
		await expect(landLater(60)).rejects.toThrow("haven't finished")
		expect(fake.state.merges).toEqual([])
	})

	test("a conflict goes to the builder", async () => {
		await judge("approved")
		fake.state.runs = []
		fake.state.pull.mergeable = false
		await expect(land()).rejects.toThrow("The builder has to merge origin/main")
	})

	test("a conflict that comes up while the tests run goes to the builder", async () => {
		await judge("approved")
		fake.state.onRun = async () => void (fake.state.pull.mergeable = false)
		await expect(land()).rejects.toThrow("The builder has to merge origin/main")
		expect(fake.state.merges).toEqual([])
	})

	test.each([
		["into another branch", () => void (fake.state.pull.base.ref = "release"), "goes into release"],
		["with another commit", () => void (fake.state.pull.head.sha = SECOND), "It needs a new review"],
	])("a pull request that goes %s while the tests run isn't merged", async (_, change, why) => {
		await judge("approved")
		fake.state.onRun = async () => change()
		await expect(land()).rejects.toThrow(why)
		expect(fake.state.merges).toEqual([])
	})

	test("an approval counts for its own pull request only", async () => {
		await judge("approved")
		fake.state.number = 8
		fake.state.pull.number = 8
		await expect(merge(fake.github, policy, ledger, { pull: 8 }, coordinator, quick)).rejects.toThrow("hasn't approved")
	})

	test("stopping the agent ends the call", async () => {
		await judge("approved")
		const stop = new AbortController()
		fake.state.onRun = async () => stop.abort(new Error("stopped"))
		await expect(merge(fake.github, policy, ledger, { pull: 7 }, { ...coordinator, signal: stop.signal }, quick)).rejects.toThrow("stopped")
		expect(fake.state.merges).toEqual([])
	})

	test("stopping the agent while the checks are read ends the call, and nothing waits", async () => {
		await judge("approved")
		fake.state.runs = [{ id: 5, status: "in_progress", conclusion: null, html_url: "https://github.test/run" }]
		const stop = new AbortController()
		fake.state.onJobs = () => stop.abort(new Error("stopped"))
		const said = await merge(fake.github, policy, ledger, { pull: 7 }, { ...coordinator, signal: stop.signal }, quick).catch((problem) => problem)
		expect(said).not.toBeInstanceOf(Pending)
		expect(said.message).toBe("stopped")
	})

	test("the user's word is asked for right before the merge, after everything that takes time", async () => {
		await judge("approved")
		let stopped = false
		const asked: string[][] = []
		const book: Book = {
			makers: async () => ["ses_builder"],
			before: async () => {},
			after: async () => "",
			judged: async () => {},
			wanted: async (makers) => {
				asked.push(makers)
				if (stopped) throw new Error("The user stopped it.")
			},
		}
		// While GitHub is asked about the checks, which comes after the look at who made the commits.
		fake.state.onRun = async () => void (stopped = true)
		await expect(merge(fake.github, policy, ledger, { pull: 7 }, coordinator, quick, book, { at: Date.now(), head: FIRST })).rejects.toThrow("The user stopped it.")
		expect(asked).toEqual([["ses_builder"]])
		expect(fake.state.merges).toEqual([])
	})

	test("an answer to the merge that breaks off is no refusal: what became of it isn't known", async () => {
		await judge("approved")
		fake.state.breakMerge = true
		const outcomes: unknown[] = []
		const book: Book = { makers: async () => ["ses_builder"], before: async () => {}, after: async (_, outcome) => (outcomes.push(outcome), ""), judged: async () => {} }
		const said = await merge(fake.github, policy, ledger, { pull: 7 }, coordinator, quick, book).catch((problem) => problem)
		expect(said).toBeInstanceOf(Unanswered)
		expect(outcomes).toEqual(["unsure"])
		expect(fake.state.merges).toHaveLength(1)
	})

	test("a GitHub that is down or asked too often is told apart from one that says no", async () => {
		await judge("approved")
		const answers = [new Response("down", { status: 502 }), new Response("slow down", { status: 429 }), new Response("limit", { status: 403, headers: { "x-ratelimit-remaining": "0" } }), new Response("no", { status: 403 })]
		const other = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => answers.shift()! })
		const there = new GitHub("own/repo", "secret", `http://127.0.0.1:${other.port}`)
		try {
			for (const unanswered of [true, true, true, false]) expect((await there.pull(7, signal).catch((problem) => problem)) instanceof Unanswered).toBe(unanswered)
		} finally {
			await other.stop(true)
		}
		expect((await new GitHub("own/repo", "secret", "http://127.0.0.1:1").pull(7, signal).catch((problem) => problem)) instanceof Unanswered).toBe(true)
	})
})

/** A run of a workflow, which has passed unless something else is said. */
const ran = (name: string, conclusion: string | null = "success", id = 10) => ({ ...OURS, id, path: `.github/workflows/${name}`, status: conclusion ? "completed" : "in_progress", conclusion, html_url: `https://github.test/${name}` })
const ON_GITHUB = "the user can merge it on GitHub: https://github.test/pull/7"
const refusal = (attempt: Promise<unknown>) => attempt.then(() => "merged", (problem: Error) => problem.message)

describe("the tests of a project", () => {
	/** A project whose tests are in ci.yml, beside a workflow that doesn't run for pull requests. */
	beforeEach(async () => {
		Object.assign(fake.state, { workflows: { main: ["ci.yml", "deploy.yml"] }, runs: [], others: [ran("ci.yml")] })
		await judge("approved")
	})
	afterEach(() => void (fake.state.merges.length = 0))
	const nothingMerged = () => expect(fake.state.merges).toEqual([])

	test("can have another name, and the answer and the timeline say which ones counted", async () => {
		const noted: string[] = []
		const book: Book = { makers: async () => ["ses_builder"], before: async ({ why }) => void noted.push(why), after: async () => "", judged: async () => {} }
		expect(await merge(fake.github, policy, ledger, { pull: 7 }, coordinator, quick, book)).toBe(`Merged as ${"c".repeat(40)}. https://github.test/pull/7\nThe reviewer approved aaaaaaa, and ci.yml passed on it.`)
		expect(noted).toEqual(["The reviewer approved aaaaaaa, and ci.yml passed on it."])
		expect(fake.state.merges[0].sha).toBe(FIRST)
		expect(fake.state.runQueries[0]).toContain(`event=pull_request&head_sha=${FIRST}`)
	})

	test("are all workflows that ran, and each has to pass", async () => {
		fake.state.workflows.main!.push("lint.yml")
		for (const conclusion of ["failure", "cancelled", "timed_out", "skipped", "neutral", "action_required"]) {
			fake.state.others = [ran("ci.yml"), ran("lint.yml", conclusion)]
			expect(await refusal(land())).toStartWith(`lint.yml ended with "${conclusion}" on ${FIRST}.`)
			fake.state.others = [ran("lint.yml", conclusion)]
			expect(await refusal(land())).toContain(`ended with "${conclusion}"`)
		}
		nothingMerged()
		fake.state.others = [ran("ci.yml"), ran("lint.yml", null)]
		const waits = await land().catch((problem) => problem)
		expect(waits).toBeInstanceOf(Pending)
		expect([waits.run, waits.still]).toEqual(["https://github.test/lint.yml", "lint.yml still runs on it (https://github.test/lint.yml)"])
		fake.state.others = [ran("ci.yml", null), ran("lint.yml", null)]
		expect((await land().catch((problem) => problem)).still).toBe("ci.yml (https://github.test/ci.yml) and lint.yml (https://github.test/lint.yml) still run on it")
		// One that failed is told while the other still runs.
		fake.state.others = [ran("ci.yml", null), ran("lint.yml", "failure")]
		expect(await refusal(land())).toBe(`lint.yml ended with "failure" on ${FIRST}. The builder has to look: https://github.test/lint.yml`)
		nothingMerged()
		fake.state.others = [ran("ci.yml"), ran("lint.yml")]
		expect(await land()).toContain("ci.yml and lint.yml passed on it")
	})

	test("count by their newest run, also behind a hundred others", async () => {
		fake.state.others = [ran("ci.yml", "failure", 12), ran("ci.yml", "success", 11)]
		expect(await refusal(land())).toContain('ci.yml ended with "failure"')
		fake.state.workflows.main!.push("lint.yml")
		fake.state.others = [...Array.from({ length: 120 }, (_, at) => ran("lint.yml", "success", 300 - at)), ran("ci.yml", "failure", 12)]
		expect(await refusal(land())).toContain('ci.yml ended with "failure"')
		nothingMerged()
		fake.state.others = [ran("ci.yml", "success", 12), ran("ci.yml", "cancelled", 11)]
		await land()
		expect(fake.state.merges).toHaveLength(1)
	})

	test("a workflow with the usual name counts alone, and only when it is on the branch", async () => {
		fake.state.others = [ran("ci.yml", "failure"), ran("check.yml")]
		// Somebody's check.yml that isn't on main doesn't count.
		expect(await refusal(land())).toContain('ci.yml ended with "failure"')
		fake.state.others = [ran("check.yml")]
		expect(await refusal(land())).toBe(`No tests can be found for pull request 7: check.yml passed on ${FIRST}, but isn't on main. So it isn't merged here, but ${ON_GITHUB}`)
		nothingMerged()
		fake.state.workflows.main!.push("check.yml")
		fake.state.others = [ran("ci.yml", "failure"), ran("check.yml")]
		expect(await land()).toContain("check.yml passed on it")
	})

	test.each<[string, { filename: string; previous_filename?: string }[], string]>([
		["removes or empties one", [{ filename: ".github/workflows/ci.yml" }], ".github/workflows/ci.yml"],
		["renames one", [{ filename: "old/ci.yml", previous_filename: ".github/workflows/ci.yml" }], ".github/workflows/ci.yml"],
		["adds one that always passes", [{ filename: "a.rs" }, { filename: ".github/workflows/fine.yml" }], ".github/workflows/fine.yml"],
		["changes a step that they share", [{ filename: ".github/actions/test/action.yml" }], ".github/actions/test/action.yml"],
		["changes one in another folder", [{ filename: "ci/test/action.yml" }], "ci/test/action.yml"],
		["changes one at the top", [{ filename: "action.yaml" }], "action.yaml"],
		["does it behind a hundred other files", [...Array.from({ length: 150 }, (_, at) => ({ filename: `${at}.rs` })), { filename: ".github/workflows/ci.yml" }], ".github/workflows/ci.yml"],
	])("a pull request that %s goes to the user, whatever passes", async (_, files, named) => {
		const says = `Pull request 7 changes the workflows that test it (${named}), so their result doesn't count for it. It isn't merged here, but ${ON_GITHUB}`
		fake.state.files = files
		for (const others of [[ran("ci.yml")], [ran("fine.yml")], [ran("ci.yml"), ran("fine.yml")], []]) {
			fake.state.others = others
			expect(await refusal(land())).toBe(says)
			expect(await refusal(landLater(1))).toBe(says)
		}
		// The same where check.yml is the usual one.
		fake.state.workflows.main = ["check.yml"]
		fake.state.others = [ran("check.yml")]
		expect(await refusal(land())).toBe(says)
		nothingMerged()
	})

	test("a file with an @ in its name isn't taken for another one", async () => {
		fake.state.workflows.main = ["check.yml"]
		fake.state.others = [ran("check.yml@other.yml")]
		expect(await refusal(landLater(20))).toStartWith(`check.yml didn't run on ${FIRST}.`)
		fake.state.others = [ran("check.yml@other.yml@main")]
		expect(await refusal(landLater(20))).toStartWith(`check.yml didn't run on ${FIRST}.`)
		nothingMerged()
		// What GitHub puts behind a name is left out.
		fake.state.others = [ran("check.yml@refs/heads/main")]
		expect(await land()).toContain("check.yml passed on it")
	})

	test("one that is skipped says how the tests can be named", async () => {
		fake.state.others = [ran("ci.yml"), ran("deploy.yml", "skipped")]
		const said = await refusal(land())
		expect(said).toContain(ON_GITHUB)
		expect(said).toEndWith('in the option "repositories" of team/config/opencode.json: "own/repo": { "check": "ci.yml" }')
	})

	test("a workflow that begins later than another one is waited for", async () => {
		fake.state.others = [{ ...ran("lint.yml"), created_at: new Date().toISOString() }]
		fake.state.workflows.main!.push("lint.yml")
		const slow = { ...quick, start: 60_000 }
		const later = (asked?: { at: number; head: string }) => merge(fake.github, policy, ledger, { pull: 7 }, coordinator, slow, undefined, asked)
		for (const asked of [undefined, { at: Date.now() - 1, head: FIRST }]) {
			const waits = await later(asked).catch((problem) => problem)
			expect(waits).toBeInstanceOf(Pending)
			expect(waits.still).toBe("lint.yml passed on it, but other workflows may still begin")
		}
		fake.state.others.unshift({ ...ran("ci.yml", "failure"), created_at: new Date().toISOString() })
		expect(await refusal(later({ at: Date.now() - 1, head: FIRST }))).toContain('ci.yml ended with "failure"')
		nothingMerged()
		// With a name it is known which one counts.
		fake.state.workflows.main!.push("check.yml")
		fake.state.others = [{ ...ran("check.yml"), created_at: new Date().toISOString() }]
		expect(await later()).toContain("check.yml passed on it")
	})

	test("a test that is started again right before the merge holds it up", async () => {
		for (const then of [[ran("ci.yml", null)], [ran("ci.yml", "failure")], [ran("ci.yml"), ran("lint.yml", null)], []]) {
			fake.state.others = [ran("ci.yml")]
			let looks = 0
			fake.state.onRun = async () => void (++looks === 2 && (fake.state.others = then))
			expect(await land().catch((problem) => problem)).toBeInstanceOf(Pending)
			expect(looks).toBe(2)
		}
		nothingMerged()
	})

	const AGAIN = "The builder has to push a new commit, which then needs a new review."
	const sibling = (more: object = {}) => ({ number: 5, created_at: ago(7000), closed_at: null, head: { sha: FIRST }, base: { ref: "release" }, ...more })
	// For every project, also one whose workflow is named.
	describe.each([["ci.yml"], ["check.yml"]])("run for one pull request and its base (%s)", (name) => {
		beforeEach(() => void Object.assign(fake.state, { workflows: { main: [name] }, others: [ran(name)] }))

		test("so one of another branch or repository isn't taken for them", async () => {
			for (const other of [{ head_branch: "other" }, { head_repository: { full_name: "else/repo" } }, { head_repository: null }]) {
				fake.state.others = [{ ...ran(name, "success", 20), ...other } as (typeof fake.state.others)[number]]
				await expect(land()).rejects.toBeInstanceOf(Pending)
				expect(await refusal(landLater(20))).toMatch(/didn't run on|ran for it on/)
				fake.state.others.push(ran(name, "failure"))
				expect(await refusal(land())).toContain(`${name} ended with "failure"`)
			}
			nothingMerged()
		})

		test("so they run again when they may have run for another one", async () => {
			fake.state.siblings = [sibling()]
			expect(await refusal(land())).toBe(`It can't be told whether the tests on ${FIRST} ran for pull request 7 as it is now: pull request 5 from the same branch goes into release. So they have to run again for it. Pull request 5 has to be closed first. ${AGAIN}`)
			// Nobody waits for tests that can't count.
			fake.state.others = [ran(name, null)]
			expect(await refusal(land())).toContain("It can't be told")
			fake.state.others = [ran(name)]
			for (const one of [sibling({ closed_at: ago(3700) }), sibling({ closed_at: ago(3000), head: { sha: SECOND } }), sibling({ head: { sha: SECOND } }), sibling({ created_at: "" })]) {
				fake.state.siblings = [one]
				expect(await refusal(land())).toContain("goes into release")
				expect(await refusal(landLater(1))).toEndWith(AGAIN)
			}
			// One with the same base now may have had another.
			fake.state.siblings = [sibling({ base: { ref: "main" }, closed_at: ago(3000) })]
			fake.state.events = { 5: [{ event: "base_ref_changed", created_at: ago(3100) }] }
			expect(await refusal(land())).toContain("the base of pull request 5 was changed")
			nothingMerged()
		})

		test.each([
			["was closed before they began", sibling({ closed_at: ago(3700), head: { sha: SECOND } })],
			["was opened after they began", sibling({ created_at: ago(3500) })],
			["has had the same base all along", sibling({ base: { ref: "main" }, closed_at: ago(3000) })],
		])("and another one that %s doesn't matter", async (_, one) => {
			fake.state.siblings = [one]
			expect(await land()).toContain(`${name} passed on it`)
		})

		test("so they run again after the base was changed", async () => {
			for (const event of ["base_ref_changed", "automatic_base_change_succeeded"])
				// The last one is right before the run began, which GitHub needs a moment for.
				for (const at of [ago(60), OURS.created_at, new Date(Date.parse(OURS.created_at) - quick.start / 2).toISOString()]) {
					fake.state.events = { 7: [...Array.from({ length: 120 }, () => ({ event: "labeled", created_at: ago(5000) })), { event, created_at: at }] }
					expect(await refusal(land())).toBe(`It can't be told whether the tests on ${FIRST} ran for pull request 7 as it is now: the base of pull request 7 was changed shortly before they ran, or later. So they have to run again for it. The builder has to push a new commit a few minutes after that change or later, which then needs a new review.`)
				}
			fake.state.events = { 7: Array.from({ length: 3000 }, () => ({ event: "labeled", created_at: ago(5000) })) }
			expect(await refusal(land())).toContain("too many events")
			nothingMerged()
			// A change from long before they began is no matter.
			fake.state.events = { 7: [{ event: "base_ref_changed", created_at: ago(3700) }, { event: "labeled", created_at: ago(60) }] }
			expect(await land()).toContain(`${name} passed on it`)
		})

		test("so they run again when GitHub doesn't name the pull request", async () => {
			fake.state.pull.head.ref = "change "
			fake.state.others = [{ ...ran(name), head_branch: "change " }]
			expect(await refusal(land())).toContain("GitHub doesn't name it among the pull requests of its branch")
			nothingMerged()
		})
	})

	test("a pull request with more files than GitHub names goes to the user", async () => {
		fake.state.pull.changed_files = 3001
		expect(await refusal(land())).toContain("changes 3001 files, and GitHub names only 1 of them")
		nothingMerged()
	})

	test("none at all is a refusal that says so", async () => {
		const says = `No tests can be found for this project: there is no workflow in .github/workflows on main. So pull request 7 isn't merged here, but ${ON_GITHUB}`
		fake.state.workflows = {}
		expect(await refusal(land())).toBe(says)
		fake.state.workflows = { main: [] }
		expect(await refusal(land())).toBe(says)
		// There are some, but none runs for this pull request. GitHub needs a moment for that.
		fake.state.workflows = { main: ["ci.yml", "deploy.yml"] }
		fake.state.others = []
		const waits = await land().catch((problem) => problem)
		expect(waits).toBeInstanceOf(Pending)
		expect(waits.still).toBe("no workflow has begun on it yet")
		expect(await refusal(landLater(20))).toStartWith(`No tests can be found for pull request 7: none of the workflows on main (ci.yml and deploy.yml) ran for it on ${FIRST}.`)
		expect(await refusal(landLater(20))).toEndWith(ON_GITHUB)
		nothingMerged()
	})

	test("what changes while a merge waits is looked at again", async () => {
		fake.state.others = [ran("ci.yml", null)]
		await expect(land()).rejects.toBeInstanceOf(Pending)
		// Another one ran meanwhile, and then the project gets a check.yml.
		fake.state.others = [ran("ci.yml"), ran("lint.yml", "failure")]
		expect(await refusal(landLater(1))).toContain('lint.yml ended with "failure"')
		fake.state.workflows.main!.push("check.yml")
		expect(await refusal(landLater(20))).toStartWith(`check.yml didn't run on ${FIRST}.`)
		nothingMerged()
	})

	test("what is set for the project counts before everything else", async () => {
		const set = policyFor({ base: "main", check: "check.yml", rounds: 3, repositories: { "Own/Repo": { base: "trunk", check: "test.yml" } } }, "own/repo")
		const landSet = () => merge(fake.github, set, ledger, { pull: 7 }, coordinator, quick)
		expect(await refusal(landSet())).toBe("Pull request 7 goes into main, not trunk.")
		fake.state.pull.base = { ref: "trunk", repo: { default_branch: "main" } }
		fake.state.workflows = { trunk: ["check.yml", "ci.yml"] }
		expect(await refusal(landSet())).toStartWith("This project has no workflow test.yml on trunk, though that is set as its tests.")
		expect(await refusal(landSet())).toEndWith(ON_GITHUB)
		fake.state.workflows = { trunk: ["check.yml", "ci.yml", "test.yml"] }
		fake.state.others = [ran("check.yml"), ran("ci.yml"), ran("test.yml", "failure")]
		expect(await refusal(landSet())).toContain('test.yml ended with "failure"')
		nothingMerged()
		fake.state.others = [ran("check.yml", "failure"), ran("test.yml")]
		expect(await landSet()).toContain("and test.yml passed on it")
	})

	test("the base branch is the repository's own one, unless another is set", async () => {
		fake.state.pull.base = { ref: "main", repo: { default_branch: "trunk" } }
		expect(await refusal(land())).toBe("Pull request 7 goes into main, not trunk.")
		fake.state.pull.base.ref = "trunk"
		// Its workflows are read from there.
		expect(await refusal(land())).toContain("there is no workflow in .github/workflows on trunk")
		nothingMerged()
		fake.state.workflows = { trunk: ["ci.yml"] }
		await land()
		expect(fake.state.merges).toHaveLength(1)
	})

	test("a token that may not read is told apart from what isn't there", async () => {
		const may = "Resource not accessible by personal access token"
		for (const [call, permission, to] of [
			["GET contents/", "Contents: Read and write", "read the workflows on main"],
			["GET actions/runs", "Actions: Read-only", "see which tests ran on aaaaaaa"],
			["GET pulls/7/files", "Pull requests: Read and write", "read which files pull request 7 changes"],
		] as const) {
			fake.state.refuses = { [call]: [403, may] }
			const said = await land().catch((problem) => problem)
			expect(said).toBeInstanceOf(GitHubRefused)
			expect(said.message).toBe(`GitHub's token may not ${to}: it lacks the permission "${permission}" for own/repo (403). The user can add it at https://github.com/settings/personal-access-tokens.`)
		}
		fake.state.refuses = { "GET pulls/7": [404, "Not Found"] }
		expect(await refusal(land())).toStartWith("GitHub found nothing when it was asked to read pull request 7 in own/repo (404): either it isn't there, or the token doesn't include this repository")
		fake.state.refuses = { "GET pulls/7": [401, "Bad credentials"] }
		expect(await refusal(land())).toStartWith("GitHub doesn't take the team's token any more (401)")
		fake.state.refuses = { "PUT pulls/7/merge": [405, "Repository rule violations found\n\nChanges must be made through a pull request."] }
		expect(await refusal(land())).toBe("GitHub refused to merge pull request 7 (405): Repository rule violations found Changes must be made through a pull request.")
		nothingMerged()
	})
})

test("for this project check.yml on main has to pass, and nothing else counts", async () => {
	const options = settings.plugins.find((plugin) => plugin.package === "./pull-requests")!.options as Record<string, unknown>
	const ours = policyFor(options, "witoldwozniak/projectile-committing")
	expect(ours).toEqual({ base: "main", check: "check.yml", rounds: 3, own: { base: "main", check: "check.yml", workflow_changes: "reviewed" } })
	// Any other one has only what most projects have.
	expect(policyFor(options, "own/repo")).toEqual(policy)
	const landOurs = (asked?: { at: number; head: string }) => merge(fake.github, ours, ledger, { pull: 7 }, coordinator, quick, undefined, asked)
	await judge("approved")
	fake.state.workflows.main!.push("voice.yml")
	fake.state.runs = [{ id: 1, status: "completed", conclusion: "failure", html_url: "https://github.test/run" }]
	fake.state.others = [ran("voice.yml")]
	expect(await refusal(landOurs())).toContain('check.yml ended with "failure"')
	// Without a run of it, whatever the reason.
	fake.state.runs = []
	expect(await refusal(landOurs({ at: Date.now() - 20, head: FIRST }))).toStartWith(`check.yml didn't run on ${FIRST}.`)
	expect(fake.state.merges).toEqual([])
	fake.state.runs = [{ id: 1, status: "completed", conclusion: "success", html_url: "https://github.test/run" }]
	fake.state.others = [ran("voice.yml", "failure")]
	expect(await landOurs()).toContain("and check.yml passed on it")
})

test("options that don't fit are named", () => {
	const general = { base: "main", check: "check.yml", rounds: 3 }
	expect(() => policyFor({ base: "main" })).toThrow("are required")
	for (const wrong of [{ check: 1 }, { base: null }, { workflow_changes: true }, { chek: "ci.yml" }]) expect(() => policyFor({ ...general, repositories: { "own/repo": wrong } }, "own/repo")).toThrow('of "own/repo" in the option "repositories" isn\'t right')
})

describe("review", () => {
	test("goes on the pull request with the role and the session", async () => {
		await judge("approved")
		expect(fake.state.reviews).toEqual([
			{
				commit_id: FIRST,
				event: "COMMENT",
				body: `**Approved** at ${FIRST}\n\nLooked at it.\n\nRole: reviewer\nSession: ses_reviewer`,
				comments: [],
			},
		])
	})

	test("of an older commit is refused", async () => {
		push(SECOND)
		await expect(judge("approved")).rejects.toThrow("newest commit")
		expect(fake.state.reviews).toEqual([])
	})

	test("by a session that made one of the commits is refused", async () => {
		push(SECOND, signed(reviewer.session))
		await expect(judge("approved", SECOND)).rejects.toThrow("can't review")
	})

	test("by a session that changed someone else's commit is refused", async () => {
		push(SECOND, `${signed("ses_builder")}\nRole: reviewer\nSession: ${reviewer.session}`)
		await expect(judge("approved", SECOND)).rejects.toThrow("can't review")
	})

	test("puts its points on the new version of the lines", async () => {
		const comments = [{ path: "a.rs", line: 3, body: "Wrong" }]
		await review(fake.github, policy, ledger, { pull: 7, commit: FIRST, verdict: "changes", summary: "No.", comments }, reviewer)
		expect(fake.state.reviews[0].comments).toEqual([{ path: "a.rs", line: 3, body: "Wrong", side: "RIGHT" }])
	})

	test("needs every commit to say who made it", async () => {
		push(SECOND, "No signature")
		await expect(judge("approved", SECOND)).rejects.toThrow("bbbbbbb")
	})

	test("that GitHub refuses leaves no approval behind", async () => {
		await judge("approved")
		fake.state.refuseReviews = true
		await expect(judge("approved")).rejects.toThrow("422")
		await expect(land()).rejects.toThrow("hasn't approved")
	})

	test("says when the rounds are used up, also across an approval", async () => {
		expect(await judge("changes")).toContain("round 1 of 3")
		await judge("approved")
		expect(await judge("changes")).toContain("The builder goes next")
		expect(await judge("changes")).toContain("ask the user")
	})

	test.each([
		["closed", { state: "closed" }],
		["draft", { draft: true }],
		["other branch", { base: { ref: "release" } }],
		["too many commits", { commits: 101 }],
	])("and merge refuse a pull request that isn't ready: %s", async (_, change) => {
		await judge("approved")
		Object.assign(fake.state.pull, change)
		await expect(judge("approved")).rejects.toThrow("Pull request 7")
		await expect(land()).rejects.toThrow("Pull request 7")
	})
})

test("a signature counts only in the last paragraph", () => {
	expect(signedBy(signed("ses_1"))).toEqual([{ role: "builder", session: "ses_1" }])
	expect(signedBy("Title\n\nRole: builder\nSession: ses_1\n\nMore text")).toEqual([])
	expect(signedBy("Title\n\nRole: builder")).toEqual([])
	expect(signedBy(`${signed("ses_1")}\nRole: builder`)).toEqual([])
})

test("the repository comes from the remote", () => {
	expect(repositoryOf("https://github.com/own/repo.git\n")).toBe("own/repo")
	expect(repositoryOf("git@github.com:own/re.po")).toBe("own/re.po")
	expect(() => repositoryOf("https://example.com/own/repo")).toThrow("isn't a GitHub repository")
	expect(() => repositoryOf("https://evilgithub.com/own/repo")).toThrow()
})
