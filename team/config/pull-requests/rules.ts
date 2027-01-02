// What has to be true before a pull request is approved or merged. The roles decide what to do; this decides what they
// can't skip.

import { type Commit, type GitHub, GitHubRefused, type LineComment, type Pull, type Run, Unanswered } from "./github.ts"

export interface Policy {
	/** The branch that pull requests go into, when neither `own` nor GitHub names one. */
	base: string
	/** The workflow file whose run has to pass in every project that has it, such as `check.yml`. */
	check: string
	/** Reviews that ask for changes before the matter goes to the user. */
	rounds: number
	/** What is set for this project by its name. It counts before everything else. */
	own?: Own
}

interface Own {
	base?: string
	check?: string
	/** `"reviewed"`: a change of the workflows needs the reviewer and no user, like every other change. */
	workflow_changes?: "reviewed"
}

/** What holds for a repository: the options of the plugin, with those that it has under its own name in `repositories`. They stand
 * in the app's own files, which neither a pull request nor an agent changes. */
export function policyFor(options: { readonly [name: string]: unknown }, repository = ""): Policy {
	const { repositories = {}, base, check, rounds: most } = options
	// GitHub doesn't tell capital letters apart in a name. What is set mustn't be missed for one.
	const entry = Object.entries(repositories as Record<string, Record<string, unknown>>).find(([name]) => name.toLowerCase() === repository.toLowerCase())?.[1]
	const { rounds = most, ...own } = entry ?? {}
	if (typeof base !== "string" || typeof check !== "string" || typeof rounds !== "number")
		throw new Error('pull-requests: the options "base", "check" and "rounds" are required')
	const fits = { base: (it: unknown) => typeof it === "string", check: (it: unknown) => typeof it === "string", workflow_changes: (it: unknown) => it === "reviewed" }
	for (const [name, value] of Object.entries(own))
		if (!(name in fits) || !fits[name as keyof typeof fits](value)) throw new Error(`pull-requests: "${name}" of "${repository}" in the option "repositories" isn't right`)
	return { base, check, rounds, ...(entry && { own }) }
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
	/** Between two looks at a running check. Each look is mostly six calls, and GitHub allows 5,000 an hour. */
	every: number
	/** For a check to show up at all: GitHub needs a moment after a push. So long after the last one appeared, no other is expected. */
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
		/** Which ones, as the end of "The reviewer approved it, and …". */
		readonly still: string,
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
	// Only who runs the repository can change its default branch.
	const base = policy.own?.base ?? pull.base.repo?.default_branch ?? policy.base
	if (pull.base.ref !== base) throw new Error(`Pull request ${pull.number} goes into ${pull.base.ref}, not ${base}.`)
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
	const { passed, still } = await checked(github, policy, pull, caller.signal, waiting, asked ? Date.now() - asked.at : 0)
	// Meanwhile, another pull request may have been merged, the approval taken back, or a test started again.
	const [now] = await Promise.all([github.pull(input.pull, caller.signal), still()])
	mustBeOpen(now, policy)
	if (now.head.sha !== head) throw new Error(`The newest commit is ${now.head.sha} by now, not ${head}. It needs a new review.`)
	mustNotConflict(now)
	const reviewer = await approval()
	await book?.wanted?.(by)
	caller.signal.throwIfAborted()

	const lines = [
		...commits.map((maker) => signature(maker.role, maker.session)),
		signature("reviewer", reviewer),
		signature(caller.agent, caller.session),
	]
	const title = `${pull.title} (#${pull.number})`
	const approved = `The reviewer approved ${head.slice(0, 7)}, and ${listed(passed)} passed on it.`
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
	return `Merged as ${merged.sha}. ${pull.html_url}\n${approved}${said ? `\n${said}` : ""}`
}

function mustNotConflict({ number, mergeable, base: { ref } }: Pull) {
	if (mergeable === false)
		throw new Error(
			`Pull request ${number} conflicts with ${ref}. The builder has to merge origin/${ref} into its ` +
				"branch and push. Then it needs a new review.",
		)
}

/** "a", "a and b", "a, b and c" */
const listed = (names: string[]) => (names.length < 2 ? names.join() : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`)

/** What decides what the tests are: the workflows, and the actions that they share, which may lie in any folder. */
const WORKFLOWS = /^\.github\/(workflows|actions)\/|(^|\/)action\.ya?ml$/

/**
 * Whether the tests have passed on exactly this commit. Returns the workflows that counted, and how to make sure right before
 * the merge that nothing has changed about them. Fails with what stands in the way, or with `Pending` while they run.
 *
 * Which workflows count is read from the branch that the pull request goes into, and never from the pull request: the one that
 * is set for the project, otherwise the usual one if the project has it, otherwise all that ran for the pull request.
 */
async function checked(github: GitHub, policy: Policy, pull: Pull, signal: AbortSignal, waiting: Waiting, waited: number): Promise<{ passed: string[]; still: () => Promise<void> }> {
	const { number, head: { sha }, base: { ref } } = pull
	const byUser = `the user can merge it on GitHub: ${pull.html_url}`
	const there = await github.workflows(ref, signal)
	const own = policy.own?.check
	if (own !== undefined && !there.includes(own))
		throw new Error(`This project has no workflow ${own} on ${ref}, though that is set as its tests. So nothing shows that pull request ${number} passed them, and it isn't merged. The user has to correct the name in the option "repositories" of team/config/opencode.json, or ${byUser}`)
	if (there.length === 0)
		throw new Error(`No tests can be found for this project: there is no workflow in .github/workflows on ${ref}. So pull request ${number} isn't merged here, but ${byUser}`)
	await mustLeaveWorkflows(github, policy, pull, signal, byUser)

	const named = own ?? (there.includes(policy.check) ? policy.check : undefined)
	const look = async () => [...(await github.runs(pull.head, signal))].filter(([name]) => named === undefined || name === named)
	const runs = await look()
	const passed: string[] = []
	const running: { name: string; url: string }[] = []
	const problems: string[] = []
	for (const [name, run] of runs) {
		if (run.status === "completed" && run.conclusion === "success") {
			passed.push(name)
			continue
		}
		// One check that failed is enough: the others can't make it good, so nobody waits for them. Only to say it sooner and by
		// name: without this answer the run itself says it at its end.
		const jobs = await github.jobs(run.id, signal).catch(() => [])
		// Whoever stopped the call gets no answer about the checks.
		signal.throwIfAborted()
		const failed = jobs.filter((job) => job.status === "completed" && FAILED.includes(job.conclusion ?? ""))
		const names = failed.map((job) => `"${job.name}" (${job.html_url})`).join(", ")
		if (run.status === "completed")
			problems.push(
				`${name} ended with "${run.conclusion}" on ${sha}${names && `, in ${names}`}. ` +
					(FAILED.includes(run.conclusion ?? "") ? `The builder has to look: ${run.html_url}` : `That doesn't count as passed (${run.html_url}). If it is right this way, ${byUser}${named === undefined ? `\nIf ${name} isn't among the tests of this project, the user can also name the workflow that is, in the option "repositories" of team/config/opencode.json: "${github.repository}": { "check": "${there.find((one) => one !== name) ?? "test.yml"}" }` : ""}`),
			)
		else if (failed.length > 0) problems.push(`${names} failed on ${sha}, while other checks of ${name} still run. The builder has to look: ${run.html_url}`)
		else running.push({ name, url: run.html_url })
	}
	if (problems.length > 0) throw new Error(problems.join("\n"))

	if (runs.length === 0) {
		// GitHub runs no tests while there is a conflict.
		mustNotConflict(waited >= waiting.start ? await github.pull(number, signal) : pull)
		if (waited >= waiting.start)
			throw new Error(
				named === undefined
					? `No tests can be found for pull request ${number}: none of the workflows on ${ref} (${listed(there)}) ran for it on ${sha}. Only those with the trigger "pull_request" do, and they may skip some changes. So it isn't merged here, but ${byUser}`
					: `${named} didn't run on ${sha}. It may skip some changes, such as those to Markdown files only. Then this pull request needs the user, who can merge it on GitHub: ${pull.html_url}`,
			)
		throw new Pending(pull, undefined, `${named ?? "no workflow"} ${named ? "hasn't" : "has"} begun on it yet`)
	}
	// At the first look, so that nobody waits for tests that can't count, and at the last one.
	if (waited === 0 || running.length === 0) await mustBeFor(github, pull, runs.map(([, run]) => run), signal, waiting)
	if (running.length > 0) {
		const which = running.map(({ name, url }) => `${name} (${url})`)
		if (waited >= waiting.finish)
			throw new Error(`The tests haven't finished after ${Math.round(waited / 60_000)} minutes: ${listed(which)}. Nobody waits for them any more: call \`merge_pull\` again to do so.`)
		const [first] = running
		throw new Pending(pull, first!.url, running.length === 1 ? `${first!.name} still runs on it (${first!.url})` : `${listed(which)} still run on it`)
	}
	// One that isn't on that branch, such as one that was removed there since, can stand in the way and shows nothing.
	const counted = passed.filter((name) => there.includes(name))
	if (counted.length === 0)
		throw new Error(`No tests can be found for pull request ${number}: ${listed(passed)} passed on ${sha}, but isn't on ${ref}. So it isn't merged here, but ${byUser}`)
	// Nothing says how many there should be, and one that begins a moment later may be the one with the tests.
	if (named === undefined && !(Date.now() - Math.max(...runs.map(([, run]) => Date.parse(run.created_at))) >= waiting.start))
		throw new Pending(pull, runs[0]![1].html_url, `${listed(counted)} passed on it, but other workflows may still begin`)
	const ends = (all: typeof runs) => all.map(([name, { id, status, conclusion }]) => [name, id, status, conclusion].join()).sort().join("\n")
	return {
		passed: counted,
		still: async () => {
			if (ends(await look()) !== ends(runs)) throw new Pending(pull, runs[0]![1].html_url, "its tests have just begun anew")
		},
	}
}

/**
 * A run counts only for the pull request and the base that it ran for. GitHub doesn't document that a run says either, so they
 * have to follow from what else is known. When they don't, the tests have to run again.
 */
async function mustBeFor(github: GitHub, pull: Pull, runs: Run[], signal: AbortSignal, waiting: Waiting) {
	const { number, head: { sha }, base: { ref } } = pull
	const times = runs.map((run) => Date.parse(run.created_at))
	const again = (why: string, first = "", when = "") =>
		new Error(`It can't be told whether the tests on ${sha} ran for pull request ${number} as it is now: ${why}. So they have to run again for it. ${first}The builder has to push a new commit${when}, which then needs a new review.`)
	const siblings = await github.from(pull.head, signal)
	if (!siblings.some((one) => one.number === number)) throw again("GitHub doesn't name it among the pull requests of its branch")
	for (const one of siblings) {
		const other = one.number !== number
		// One that was open when a run began, or that still stands at the same commit, may be what it ran for. The comparisons are
		// written so that a time that can't be read counts as "may be".
		const open = (at: number) => !(Date.parse(one.created_at) > at) && (one.closed_at === null || one.head.sha === sha || !(Date.parse(one.closed_at) < at))
		if (other && !times.some(open)) continue
		const close = other && one.closed_at === null ? `Pull request ${one.number} has to be closed first. ` : ""
		if (other && one.base.ref !== ref) throw again(`pull request ${one.number} from the same branch goes into ${one.base.ref}`, close)
		const changes = await github.baseChanges(one.number, signal)
		if (!changes) throw again(`pull request ${one.number} has too many events to look through`, close)
		// A run begins a moment after what it runs for.
		if (changes.some((change) => times.some((at) => !(at - change > waiting.start))))
			throw again(`the base of pull request ${one.number} was changed shortly before they ran, or later`, close, " a few minutes after that change or later")
	}
}

/** A pull request can't decide itself what tests it. */
async function mustLeaveWorkflows(github: GitHub, policy: Policy, pull: Pull, signal: AbortSignal, byUser: string) {
	if (policy.own?.workflow_changes === "reviewed") return
	const { count, paths } = await github.files(pull.number, signal)
	const changed = [...new Set(paths.filter((path) => WORKFLOWS.test(path)))]
	if (changed.length > 0)
		throw new Error(`Pull request ${pull.number} changes the workflows that test it (${listed(changed)}), so their result doesn't count for it. It isn't merged here, but ${byUser}`)
	if ((pull.changed_files ?? 0) > count)
		throw new Error(`Pull request ${pull.number} changes ${pull.changed_files} files, and GitHub names only ${count} of them, so it can't be told whether it changes its own tests. It isn't merged here, but ${byUser}`)
}
