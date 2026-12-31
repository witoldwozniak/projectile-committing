// What has to be true before a pull request is approved or merged. The roles decide what to do; this decides what they
// can't skip.

import { type Commit, type GitHub, GitHubRefused, type LineComment, type Pull, Unanswered } from "./github.ts"

export interface Policy {
	/** The branch that pull requests go into. */
	base: string
	/** The workflow file whose run has to pass, such as `check.yml`. */
	check: string
	/** Reviews that ask for changes before the matter goes to the user. */
	rounds: number
}

export interface Standing {
	/** The commit the reviewer approved, if the newest review is an approval. */
	approved?: string
	/** The reviewer's session. */
	reviewer?: string
	/** Reviews so far that asked for changes. */
	rounds: number
}

export interface Ledger {
	get(key: string): Promise<Standing | undefined>
	set(key: string, record: Standing): Promise<void>
}

export interface Merge {
	repository: string
	pull: number
	url: string
	title: string
	/** The commit that was approved. */
	head: string
	/** Who merges it. */
	coordinator: string
	/** The sessions that made its commits. */
	makers: string[]
	why: string
	at: number
}

/** Where it is written down what became of a pull request. */
export interface Book {
	/** The sessions that made these commits, by what is known about their tasks and not only by what the commits say. Fails
	 * with the reason when a commit isn't by a session that it names. */
	makers(commits: Commit[], pull: Pull): Promise<string[]>
	/** Before GitHub is asked. After an end in the middle, whoever keeps the book asks GitHub what happened. */
	before(merge: Merge): Promise<void>
	/** The commit on the main branch, `"refused"`, or `"unsure"` when there was no clear answer. Returns what the agent has to
	 * know about it. */
	after(merge: Merge, outcome: { commit: string } | "refused" | "unsure"): Promise<string>
	judged(caller: Caller, pull: Pull, approved: boolean, summary: string): Promise<void>
	/** Fails with the reason when the user doesn't want the work of these sessions merged any more. It is asked right before
	 * the merge, after everything that takes time. */
	wanted?(makers: string[]): Promise<void>
}

export interface Caller {
	agent: string
	session: string
	signal: AbortSignal
}

/** How long a merge waits for its checks, in milliseconds. Nobody waits inside a call: ../tasks/manager.ts looks again. */
export interface Waiting {
	/** Between two looks at a running check. Each look is up to four calls, and GitHub allows 5,000 an hour. */
	every: number
	/** For a check to show up at all: GitHub needs a moment after a push. */
	start: number
	/** For a check to finish. */
	finish: number
	/** For GitHub to answer again, in tries without an answer and the pauses between them, */
	silent: number
	/** and for its answers to one try, with all its calls. */
	answer: number
}

export const patience: Waiting = { every: 30_000, start: 120_000, finish: 45 * 60_000, silent: 15 * 60_000, answer: 60_000 }

/** A merge that was asked for before, and waits for its checks since. */
export interface Asked {
	at: number
	/** The newest commit then. Another one ends the waiting. */
	head: string
}

/** Nothing stands in the way but the checks, which haven't ended. */
export class Pending extends Error {
	constructor(
		readonly pull: Pull,
		/** The address of their run, once there is one. */
		readonly run: string | undefined,
	) {
		super(`The checks of pull request ${pull.number} haven't ended yet.`)
	}
}

/** The ends of a check that no later one makes good. */
const FAILED = ["failure", "timed_out", "cancelled", "startup_failure"]

/** GitHub gives at most this many commits of a pull request at once. */
const MOST_COMMITS = 100

/** Who made a commit. */
export interface Maker {
	role: string
	session: string
}

const signature = (role: string, session: string) => `Role: ${role}\nSession: ${session}`
const key = (github: GitHub, pull: number) => `pull/${github.repository}/${pull}`

/**
 * The `Role:` and `Session:` lines in the last paragraph of a commit message. A commit that a second session changed has
 * two pairs. Nothing if a line lacks its partner.
 */
export function signedBy(message: string): Maker[] {
	const last = message.trimEnd().split(/\n\s*\n/).at(-1) ?? ""
	const makers = [...last.matchAll(/^Role: *(\S+) *\nSession: *(\S+) *$/gm)].map(([, role, session]) => ({
		role: role!,
		session: session!,
	}))
	return last.match(/^(Role|Session):/gm)?.length === makers.length * 2 ? makers : []
}

function mustBeOpen(pull: Pull, policy: Policy) {
	if (pull.merged) throw new Error(`Pull request ${pull.number} is merged already.`)
	if (pull.state !== "open") throw new Error(`Pull request ${pull.number} is ${pull.state}, not open.`)
	if (pull.draft) throw new Error(`Pull request ${pull.number} is a draft. The builder has to mark it as ready.`)
	if (pull.base.ref !== policy.base)
		throw new Error(`Pull request ${pull.number} goes into ${pull.base.ref}, not ${policy.base}.`)
	if (pull.commits > MOST_COMMITS)
		throw new Error(`Pull request ${pull.number} has ${pull.commits} commits. More than ${MOST_COMMITS} can't be checked.`)
}

/** Who made the commits. Every one has to say it, so that each change leads back to its session. */
function makers(commits: Commit[]) {
	const unsigned = commits.filter((commit) => signedBy(commit.commit.message).length === 0)
	if (unsigned.length > 0)
		throw new Error(
			`These commits don't end with the lines "Role:" and "Session:": ${unsigned.map((c) => c.sha.slice(0, 7)).join(", ")}. ` +
				"The builder has to add them.",
		)
	return commits.flatMap((commit) => signedBy(commit.commit.message))
}

export interface ReviewInput {
	pull: number
	commit: string
	verdict: "approved" | "changes"
	summary: string
	comments?: LineComment[]
}

export async function review(github: GitHub, policy: Policy, ledger: Ledger, input: ReviewInput, caller: Caller, book?: Book) {
	const pull = await github.pull(input.pull, caller.signal)
	mustBeOpen(pull, policy)
	if (pull.head.sha !== input.commit)
		throw new Error(`The newest commit is ${pull.head.sha}, not ${input.commit}. Read what is new, then review again.`)
	const commits = makers(await github.commits(input.pull, caller.signal))
	if (commits.some((maker) => maker.session === caller.session))
		throw new Error("This session made some of the commits, so it can't review them.")

	const id = key(github, input.pull)
	const before = (await ledger.get(id)) ?? { rounds: 0 }
	// An older approval ends here, also when GitHub refuses the review below.
	await ledger.set(id, { rounds: before.rounds })
	const approved = input.verdict === "approved"
	const body = [
		approved ? `**Approved** at ${input.commit}` : "**Changes needed**",
		input.summary,
		signature(caller.agent, caller.session),
	].join("\n\n")
	const posted = await github.review(input.pull, input.commit, body, input.comments ?? [], caller.signal)

	await book?.judged(caller, pull, approved, input.summary)
	if (approved) {
		await ledger.set(id, { rounds: before.rounds, approved: input.commit, reviewer: caller.session })
		return `Approved ${input.commit}. The coordinator can merge it. ${posted.html_url}`
	}
	const rounds = before.rounds + 1
	await ledger.set(id, { rounds })
	const count = `This was round ${rounds} of ${policy.rounds} without an approval.`
	return rounds < policy.rounds
		? `${count} The builder goes next. ${posted.html_url}`
		: `${count} The limit is reached: the coordinator has to stop and ask the user. ${posted.html_url}`
}

export interface MergeInput {
	pull: number
	why?: string
}

/**
 * Merges when everything is there, at this moment. It never waits: while the checks still run, it fails with `Pending`, and
 * whoever calls it again later passes what was `asked`. All rules are looked at each time, so they hold when it is merged.
 */
export async function merge(
	github: GitHub,
	policy: Policy,
	ledger: Ledger,
	input: MergeInput,
	caller: Caller,
	waiting: Waiting = patience,
	book?: Book,
	asked?: Asked,
) {
	const pull = await github.pull(input.pull, caller.signal)
	// A kill may have come between GitHub's answer and the note of it.
	if (asked && pull.merged && pull.head.sha === asked.head) {
		// GitHub may name the commit only a moment later.
		if (!pull.merge_commit_sha) throw new Unanswered(`GitHub doesn't say yet as which commit pull request ${input.pull} was merged.`)
		return `Merged as ${pull.merge_commit_sha}. ${pull.html_url}`
	}
	mustBeOpen(pull, policy)
	const head = pull.head.sha
	if (asked && asked.head !== head)
		throw new Error(`Pull request ${input.pull} has a new commit, ${head}, since its merge was asked for at ${asked.head}. It needs a new review.`)
	const approval = async () => {
		const record = await ledger.get(key(github, input.pull))
		if (!record?.approved || !record.reviewer)
			throw new Error(`The reviewer hasn't approved pull request ${input.pull}.`)
		if (record.approved !== head)
			throw new Error(`The reviewer approved ${record.approved}, but the newest commit is ${head}. It needs a new review.`)
		return record.reviewer
	}
	await approval()
	const found = await github.commits(input.pull, caller.signal)
	const commits = makers(found)
	const by = book ? await book.makers(found, pull) : [...new Set(commits.map((maker) => maker.session))]
	await checked(github, policy, pull, caller.signal, waiting, asked ? Date.now() - asked.at : 0)
	// Meanwhile, another pull request may have been merged, or the approval taken back.
	const now = await github.pull(input.pull, caller.signal)
	mustBeOpen(now, policy)
	if (now.head.sha !== head) throw new Error(`The newest commit is ${now.head.sha} by now, not ${head}. It needs a new review.`)
	mustNotConflict(now, policy)
	const reviewer = await approval()
	await book?.wanted?.(by)
	caller.signal.throwIfAborted()

	const lines = [
		...commits.map((maker) => signature(maker.role, maker.session)),
		signature("reviewer", reviewer),
		signature(caller.agent, caller.session),
	]
	const title = `${pull.title} (#${pull.number})`
	const approved = `The reviewer approved ${head.slice(0, 7)}, and ${policy.check} passed on it.`
	const merging: Merge = {
		repository: github.repository,
		pull: input.pull,
		url: pull.html_url,
		title: pull.title,
		head,
		coordinator: caller.session,
		makers: by,
		why: input.why ? `${input.why.trim()} ${approved}` : approved,
		at: Date.now(),
	}
	await book?.before(merging)
	let merged: { sha: string }
	try {
		merged = await github.merge(input.pull, head, title, [...new Set(lines)].join("\n"), caller.signal)
		// An answer that doesn't name the commit says nothing either.
		if (typeof merged?.sha !== "string") throw new Unanswered(`GitHub's answer to the merge of pull request ${input.pull} doesn't say what became of it.`)
	} catch (problem) {
		if (problem instanceof GitHubRefused) await book?.after(merging, "refused")
		else await book?.after(merging, "unsure")
		throw problem
	}
	const said = await book?.after(merging, { commit: merged.sha })
	return `Merged as ${merged.sha}. ${pull.html_url}${said ? `\n${said}` : ""}`
}

function mustNotConflict({ number, mergeable }: Pull, policy: Policy) {
	if (mergeable === false)
		throw new Error(
			`Pull request ${number} conflicts with ${policy.base}. The builder has to merge origin/${policy.base} into its ` +
				"branch and push. Then it needs a new review.",
		)
}

/** Whether the check has passed on exactly this commit. Fails with what stands in the way, or with `Pending` while it runs. */
async function checked(github: GitHub, policy: Policy, pull: Pull, signal: AbortSignal, waiting: Waiting, waited: number) {
	const sha = pull.head.sha
	const run = await github.run(policy.check, sha, signal)
	if (run?.status === "completed" && run.conclusion === "success") return
	if (run) {
		// One check that failed is enough: the others can't make it good, so nobody waits for them. Only to say it sooner and by
		// name: without this answer the run itself says it at its end.
		const jobs = await github.jobs(run.id, signal).catch(() => [])
		// Whoever stopped the call gets no answer about the checks.
		signal.throwIfAborted()
		const failed = jobs.filter((job) => job.status === "completed" && FAILED.includes(job.conclusion ?? ""))
		const names = failed.map((job) => `"${job.name}" (${job.html_url})`).join(", ")
		if (run.status === "completed")
			throw new Error(`The tests ended with "${run.conclusion}" on ${sha}${names && `, in ${names}`}. The builder has to look: ${run.html_url}`)
		if (failed.length > 0)
			throw new Error(`${names} failed on ${sha}, while other checks of ${policy.check} still run. The builder has to look: ${run.html_url}`)
	} else {
		// GitHub runs no tests while there is a conflict.
		mustNotConflict(waited >= waiting.start ? await github.pull(pull.number, signal) : pull, policy)
		if (waited >= waiting.start)
			throw new Error(
				`${policy.check} didn't run on ${sha}. It may skip some changes, such as those to Markdown files only. ` +
					"Then this pull request needs the user.",
			)
	}
	if (waited >= waiting.finish)
		throw new Error(`The tests haven't finished after ${Math.round(waited / 60_000)} minutes: ${run?.html_url}. Nobody waits for them any more: call \`merge_pull\` again to do so.`)
	throw new Pending(pull, run?.html_url)
}
