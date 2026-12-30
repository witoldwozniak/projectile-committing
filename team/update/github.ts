// Which version of the app is newer, as GitHub tells everybody. Only a commit on main counts whose checks all passed there.

import { Problem } from "../problem.ts"
import { REPOSITORY } from "../repository.ts"

/** The run that has all tests of the app. Others, such as those of the voices, only run for some commits. */
const CHECK = ".github/workflows/check.yml"
const API = "https://api.github.com"
/** How long GitHub may take for an answer. */
const ANSWER_MS = 20_000
/** So many lines say what is new. */
const NEWS = 50

export interface Newer {
	commit: string
	/** When its checks began, in milliseconds. */
	at: number
	/** What changed since the version in use, the newest first. Words of others, so they are only ever shown. */
	news: string[]
	/** How many changes there are besides. */
	more: number
	/** The version in use has something that main doesn't have. */
	apart: boolean
}

export interface Found {
	newer?: Newer
	/** Why the newest commit of main, or any, isn't offered. */
	why: string[]
}

interface Run {
	head_sha: string
	head_branch: string
	event: string
	status: string
	conclusion: string | null
	path: string
	name: string
	created_at: string
	head_repository: { full_name: string } | null
}

export const isCommit = (text: unknown): text is string => typeof text === "string" && /^[0-9a-f]{40}$/.test(text)
export const short = (commit: string) => commit.slice(0, 8)

/** Where GitHub is asked. The tests have one of their own. */
export interface GitHub {
	api: string
	get(address: string, how: RequestInit): Promise<Response>
}
export const gitHub: GitHub = { api: API, get: (address, how) => fetch(address, how) }

/** Asks GitHub without any sign-in: everything here is public. `none` is the answer that means that there is nothing. */
async function ask<T>({ api, get }: GitHub, path: string, none?: number): Promise<T | undefined> {
	let response: Response
	try {
		response = await get(`${api}/repos/${REPOSITORY}/${path}`, { headers: { accept: "application/vnd.github+json" }, signal: AbortSignal.timeout(ANSWER_MS) })
	} catch (problem) {
		throw new Problem(`GitHub can't be reached: ${(problem as Error).message}`)
	}
	if (response.status === none) return
	if (response.status === 403 || response.status === 429) throw new Problem("GitHub answers no more questions from this network for up to an hour.")
	if (!response.ok) throw new Problem(`GitHub answered ${response.status}.`)
	return (await response.json()) as T
}

/** Throws unless all checks of `commit` have passed on main. */
export async function mustHavePassed(commit: string, at = gitHub) {
	const { workflow_runs } = (await ask<{ workflow_runs: Run[] }>(at, `actions/runs?head_sha=${commit}&branch=main&event=push&per_page=100`))!
	const why = judge(commit, workflow_runs)
	if (why) throw new Problem(`${short(commit)} isn't built, because ${why}`)
}

/** Looks for a version after `installed`, and says why there is none. */
export async function look(installed: string | undefined, github = gitHub): Promise<Found> {
	const [{ workflow_runs }, main] = (await Promise.all([ask(github, "actions/runs?branch=main&event=push&per_page=100"), ask(github, "commits?sha=main&per_page=100")])) as [{ workflow_runs: Run[] }, { sha: string }[]]
	const why: string[] = []
	const passes = ({ sha }: { sha: string }) => {
		const says = judge(sha, workflow_runs)
		if (says) why.push(`${short(sha)}: ${says}`)
		return says === undefined
	}
	// In the order of main, so nothing older than the version in use is even looked at.
	const at = main.findIndex(({ sha }) => sha === installed)
	const found = (at < 0 ? main : main.slice(0, at)).find(passes)
	if (!found || !isCommit(found.sha)) {
		if (at === 0) why.push("The version in use is the newest on main.")
		return { why }
	}
	const newer: Newer = { commit: found.sha, at: Date.parse(workflow_runs.find((run) => run.head_sha === found.sha)!.created_at), news: [], more: 0, apart: false }
	if (!isCommit(installed)) return { newer: { ...newer, apart: true }, why }
	type Compared = { status: string; total_commits: number; commits: { commit: { message: string } }[] }
	const compared = await ask<Compared>(github, `compare/${installed}...${found.sha}?per_page=${NEWS}`, 404)
	// A commit that GitHub doesn't know is the user's own.
	if (!compared) return { newer: { ...newer, apart: true }, why }
	if (compared.status === "behind" || compared.status === "identical") return { why: [...why, "The version in use is newer than all whose checks have passed."] }
	const news = compared.commits.map(({ commit }) => title(commit.message))
	return { newer: { ...newer, news: news.toReversed(), more: Math.max(0, compared.total_commits - news.length), apart: compared.status === "diverged" }, why }
}

/** Why the commit doesn't count, or nothing when all its checks passed. */
function judge(commit: string, all: Run[]) {
	// A fork's branch or a tag can be called "main" too. `source.ts` looks at main itself once more.
	const runs = all.filter((run) => run.head_sha === commit && run.head_branch === "main" && run.event === "push" && run.head_repository?.full_name === REPOSITORY)
	if (!runs.some(({ path }) => path === CHECK)) return "no checks ran for it, which is so when it only changes documents."
	const waits = runs.find(({ status }) => status !== "completed")
	if (waits) return `its checks still run (${waits.name}).`
	const failed = runs.find(({ conclusion }) => conclusion !== "success")
	if (failed) return `its checks didn't pass (${failed.name}: ${failed.conclusion}).`
}

/** The first line of a commit, without the number of its pull request. */
const title = (message: string) => message.split("\n")[0]!.replace(/( \(#\d+(, #\d+)*\))+$/, "").trim()
