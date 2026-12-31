import { afterEach, beforeEach, describe, expect, test } from "bun:test"
import { GitHub, repositoryOf, Unanswered } from "./github.ts"
import { type Book, merge, Pending, review, signedBy, type Ledger, type Policy, type Standing, type Waiting } from "./rules.ts"

const FIRST = "a".repeat(40)
const SECOND = "b".repeat(40)
const policy: Policy = { base: "main", check: "check.yml", rounds: 3 }
const quick: Waiting = { every: 1, start: 20, finish: 60, silent: 60, answer: 1000 }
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
			mergeable: true as boolean | null,
			html_url: "https://github.test/pull/7",
			head: { sha: FIRST },
			base: { ref: "main" },
		},
		commits: [{ sha: FIRST, commit: { message: signed("ses_builder") } }],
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
			if (path === `GET pulls/${state.number}`) return Response.json(state.pull)
			if (path === `GET pulls/${state.number}/commits`) return Response.json(state.commits)
			if (path === "GET actions/workflows/check.yml/runs") {
				state.runQueries.push(search)
				await state.onRun?.()
				const run = state.runs.length > 1 ? state.runs.shift() : state.runs[0]
				return Response.json({ workflow_runs: run ? [run] : [] })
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
		expect(fake.state.runQueries).toHaveLength(3)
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
