// What has to be true before a pull request is approved or merged. The roles decide what to do; this decides what they
// can't skip.

import { type Commit, type GitHub, GitHubRefused, type LineComment, type Pull } from "./github.ts"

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
}

export interface Caller {
	agent: string
	session: string
	signal: AbortSignal
}

export interface Waiting {
	/** Between two looks at a running check. */
	every: number
	/** For a check to show up at all: GitHub needs a moment after a push. */
	start: number
	/** For a check to finish. */
	finish: number
}

export const patience: Waiting = { every: 15_000, start: 120_000, finish: 45 * 60_000 }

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

export async function merge(
	github: GitHub,
	policy: Policy,
	ledger: Ledger,
	input: MergeInput,
	caller: Caller,
	waiting: Waiting = patience,
	book?: Book,
) {
	const pull = await github.pull(input.pull, caller.signal)
	mustBeOpen(pull, policy)
	const head = pull.head.sha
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
	await checked(github, policy, input.pull, head, caller.signal, waiting)
	// The tests can take many minutes. Meanwhile, another pull request may have been merged, or the approval taken back.
	const now = await github.pull(input.pull, caller.signal)
	mustBeOpen(now, policy)
	if (now.head.sha !== head) throw new Error(`The newest commit is ${now.head.sha} by now, not ${head}. It needs a new review.`)
	mustNotConflict(now, policy)
	const reviewer = await approval()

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

/** Waits until the check has passed on exactly this commit. */
async function checked(github: GitHub, policy: Policy, number: number, sha: string, signal: AbortSignal, waiting: Waiting) {
	const began = Date.now()
	for (;;) {
		const run = await github.run(policy.check, sha, signal)
		const waited = Date.now() - began
		if (run?.status === "completed") {
			if (run.conclusion === "success") return
			throw new Error(`The tests ended with "${run.conclusion}" on ${sha}. The builder has to look: ${run.html_url}`)
		}
		if (!run && waited >= waiting.start) {
			// GitHub runs no tests while there is a conflict.
			mustNotConflict(await github.pull(number, signal), policy)
			throw new Error(
				`${policy.check} didn't run on ${sha}. It may skip some changes, such as those to Markdown files only. ` +
					"Then this pull request needs the user.",
			)
		}
		if (waited >= waiting.finish) throw new Error(`The tests haven't finished yet: ${run?.html_url}. Try again later.`)
		await pause(waiting.every, signal)
	}
}

function pause(ms: number, signal: AbortSignal) {
	return new Promise<void>((resolve, reject) => {
		if (signal.aborted) return reject(signal.reason)
		const stop = () => {
			clearTimeout(timer)
			reject(signal.reason)
		}
		const timer = setTimeout(() => {
			signal.removeEventListener("abort", stop)
			resolve()
		}, ms)
		signal.addEventListener("abort", stop, { once: true })
	})
}
