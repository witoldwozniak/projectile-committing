// The few GitHub calls the two tools need. https://docs.github.com/en/rest

export interface Pull {
	number: number
	title: string
	state: string
	draft: boolean
	commits: number
	/** How many files it changes. */
	changed_files?: number
	/** GitHub works it out after a push. Until then it is null. */
	mergeable: boolean | null
	merged: boolean
	/** The commit on the branch that it went into, once it is merged. */
	merge_commit_sha: string | null
	html_url: string
	head: Head
	base: { ref: string; repo?: { default_branch?: string } }
}

/** What a pull request brings. The repository is gone when a fork was deleted. */
export interface Head {
	sha: string
	ref: string
	repo: { full_name: string } | null
}

/** A pull request in the list of those from one branch. */
export interface Sibling {
	number: number
	created_at: string
	/** Nothing while it is open. */
	closed_at: string | null
	head: { sha: string }
	base: { ref: string }
}

export interface Commit {
	sha: string
	commit: { message: string }
}

export interface Run {
	id: number
	/** The file of its workflow, such as `.github/workflows/check.yml`, sometimes with `@` and a branch behind it. */
	path: string
	head_branch: string | null
	head_repository: { full_name: string } | null
	/** It stays the same when the run is started again. */
	created_at: string
	status: string
	conclusion: string | null
	html_url: string
}

/** One check of a run, such as "team (kills)". */
export interface Job {
	name: string
	status: string
	conclusion: string | null
	html_url: string
}

export interface LineComment {
	path: string
	line: number
	body: string
}

/** GitHub said no, so nothing was changed. */
export class GitHubRefused extends Error {
	constructor(
		message: string,
		readonly status: number,
	) {
		super(message)
	}
}

/** GitHub gave no answer, or one that says nothing: it is down, can't be reached, or was asked too often. Later it may answer. */
export class Unanswered extends Error {}

/** What a call is for, so that a refusal can say it, and the permission of the token that it needs. */
interface Aim {
	/** Behind "may not" or "to", such as "merge pull request 7". */
	to: string
	needs: "Contents: Read and write" | "Pull requests: Read and write" | "Actions: Read-only"
}

/** GitHub gives at most this many rows of a list at once. */
const PAGE = 100
/** And at most this many pages of the files of a pull request. It gives fewer of the runs for a commit. */
const MOST_PAGES = 30

export class GitHub {
	readonly repository: string
	readonly #token: string
	readonly #api: string

	constructor(repository: string, token: string, api = "https://api.github.com") {
		this.repository = repository
		this.#token = token
		this.#api = api
	}

	pull(number: number, signal: AbortSignal) {
		return this.#call<Pull>("GET", `pulls/${number}`, { to: `read pull request ${number}`, needs: "Pull requests: Read and write" }, signal)
	}

	commits(number: number, signal: AbortSignal) {
		return this.#call<Commit[]>("GET", `pulls/${number}/commits?per_page=100`, { to: `read the commits of pull request ${number}`, needs: "Pull requests: Read and write" }, signal)
	}

	/** The paths of the files that a pull request changes, also those from which a file was moved away. */
	async files(number: number, signal: AbortSignal) {
		const aim: Aim = { to: `read which files pull request ${number} changes`, needs: "Pull requests: Read and write" }
		const files = await this.#pages(`pulls/${number}/files?`, aim, signal, (page: { filename: string; previous_filename?: string }[]) => page)
		return { count: files.length, paths: files.flatMap(({ filename, previous_filename }) => (previous_filename ? [filename, previous_filename] : [filename])) }
	}

	/** The names of the workflow files on a branch. None when it has no folder for them. */
	async workflows(branch: string, signal: AbortSignal) {
		const aim: Aim = { to: `read the workflows on ${branch}`, needs: "Contents: Read and write" }
		const found = await this.#call<unknown>("GET", `contents/.github/workflows?ref=${encodeURIComponent(branch)}`, aim, signal).catch((problem) => {
			// Whoever calls this has read a pull request into the branch, so the token sees the repository, and the branch is there.
			// A token that may not read files gets another answer (403).
			if (problem instanceof GitHubRefused && problem.status === 404) return []
			throw problem
		})
		if (!Array.isArray(found)) return []
		return (found as { name: string; type: string }[]).filter(({ name, type }) => type === "file" && /\.ya?ml$/.test(name)).map(({ name }) => name)
	}

	/** The newest run of each workflow that ran for the pull requests of this commit from this branch, by the name of the workflow's file. */
	async runs({ sha, ref, repo }: Head, signal: AbortSignal) {
		const aim: Aim = { to: `see which tests ran on ${sha.slice(0, 7)}`, needs: "Actions: Read-only" }
		const runs = await this.#pages(`actions/runs?event=pull_request&head_sha=${sha}&`, aim, signal, (page: { workflow_runs: Run[] }) => page.workflow_runs)
		const newest = new Map<string, Run>()
		for (const run of runs) {
			if (!repo || run.head_branch !== ref || run.head_repository?.full_name !== repo.full_name) continue
			const name = fileOf(run.path).replace(/^\.github\/workflows\//, "")
			if (!(newest.get(name)?.id! >= run.id)) newest.set(name, run)
		}
		return newest
	}

	/** All pull requests from a branch, also closed ones. */
	async from({ ref, repo }: Head, signal: AbortSignal) {
		if (!repo) return []
		const aim: Aim = { to: `read the pull requests from ${ref}`, needs: "Pull requests: Read and write" }
		const head = encodeURIComponent(`${repo.full_name.split("/")[0]}:${ref}`)
		return this.#pages(`pulls?state=all&head=${head}&`, aim, signal, (page: Sibling[]) => page)
	}

	/** When the base of a pull request was changed, by somebody or by GitHub. Nothing when it has more events than GitHub is asked for. */
	async baseChanges(number: number, signal: AbortSignal) {
		const aim: Aim = { to: `read what happened to pull request ${number}`, needs: "Pull requests: Read and write" }
		const events = await this.#pages(`issues/${number}/events?`, aim, signal, (page: { event: string; created_at: string }[]) => page)
		if (events.length >= MOST_PAGES * PAGE) return undefined
		return events.filter(({ event }) => event === "base_ref_changed" || event === "automatic_base_change_succeeded").map(({ created_at }) => Date.parse(created_at))
	}

	/** The checks of a run, each with its own end. One can have failed while others still run. */
	async jobs(run: number, signal: AbortSignal) {
		return (await this.#call<{ jobs: Job[] }>("GET", `actions/runs/${run}/jobs?filter=latest&per_page=100`, { to: `read the checks of run ${run}`, needs: "Actions: Read-only" }, signal)).jobs
	}

	/** A review that is only a comment: GitHub lets nobody approve a pull request of their own account. */
	review(number: number, sha: string, body: string, comments: LineComment[], signal: AbortSignal) {
		return this.#call<{ html_url: string }>("POST", `pulls/${number}/reviews`, { to: `put a review on pull request ${number}`, needs: "Pull requests: Read and write" }, signal, {
			commit_id: sha,
			event: "COMMENT",
			body,
			comments: comments.map((comment) => ({ ...comment, side: "RIGHT" })),
		})
	}

	/** GitHub refuses when the newest commit is no longer `sha`. */
	merge(number: number, sha: string, title: string, message: string, signal: AbortSignal) {
		return this.#call<{ sha: string }>("PUT", `pulls/${number}/merge`, { to: `merge pull request ${number}`, needs: "Contents: Read and write" }, signal, {
			sha,
			merge_method: "squash",
			commit_title: title,
			commit_message: message,
		})
	}

	/** All rows of a list. `path` ends with what comes before another word of the query. */
	async #pages<Page, Row>(path: string, aim: Aim, signal: AbortSignal, rows: (page: Page) => Row[]) {
		const all: Row[] = []
		for (let page = 1; page <= MOST_PAGES; page++) {
			const found = rows(await this.#call<Page>("GET", `${path}per_page=${PAGE}&page=${page}`, aim, signal))
			all.push(...found)
			if (found.length < PAGE) break
		}
		return all
	}

	async #call<T>(method: string, path: string, aim: Aim, signal: AbortSignal, body?: unknown): Promise<T> {
		const response = await fetch(`${this.#api}/repos/${this.repository}/${path}`, {
			method,
			signal,
			headers: {
				accept: "application/vnd.github+json",
				authorization: `Bearer ${this.#token}`,
				"x-github-api-version": "2022-11-28",
			},
			...(body === undefined ? {} : { body: JSON.stringify(body) }),
		}).catch((problem) => {
			// Whoever stopped the call reads their own reason.
			if (signal.aborted) throw problem
			throw new Unanswered(`GitHub can't be reached for ${method} ${path}: ${problem instanceof Error ? problem.message : problem}`)
		})
		// The head of an answer can be there and the rest never come. Nothing is known then, also after a merge.
		const all = async <Body>(read: Promise<Body>) =>
			read.catch((problem) => {
				if (signal.aborted) throw problem
				throw new Unanswered(`GitHub's answer to ${method} ${path} broke off: ${problem instanceof Error ? problem.message : problem}`)
			})
		if (!response.ok) {
			const text = await all(response.text())
			// Its limits: https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api
			const tooOften = response.status === 429 || (response.status === 403 && (response.headers.get("x-ratelimit-remaining") === "0" || response.headers.has("retry-after")))
			// What went wrong on its side may be done all the same.
			if (response.status >= 500 || tooOften) throw new Unanswered(`GitHub answered ${response.status} to ${method} ${path}: ${text}`)
			throw new GitHubRefused(this.#refusal(response.status, text, aim), response.status)
		}
		return all(response.json() as Promise<T>)
	}

	/** What is missing when GitHub says no, and what to do, as far as it lets one know. */
	#refusal(status: number, text: string, { to, needs }: Aim) {
		const said = reason(text)
		if (status === 401) return `GitHub doesn't take the team's token any more (401), so nobody can ${to}. The user has to save a new one on the page "Set up".`
		if (status === 403 && /not accessible by/i.test(said))
			return `GitHub's token may not ${to}: it lacks the permission "${needs}" for ${this.repository} (403). The user can add it at https://github.com/settings/personal-access-tokens.`
		// It says the same for both, so that nobody learns of a repository that they may not see.
		if (status === 404)
			return `GitHub found nothing when it was asked to ${to} in ${this.repository} (404): either it isn't there, or the token doesn't include this repository, which GitHub doesn't tell apart. Check the number first. If it is right, the user has to add the repository to the token at https://github.com/settings/personal-access-tokens.`
		return `GitHub refused to ${to} (${status}): ${said || "it gave no reason."}`
	}
}

/** The path of a workflow without the branch that GitHub may put behind it. A file can have an "@" in its name too. */
const fileOf = (path: string) => (/\.ya?ml$/.test(path) ? path : (/^(.+\.ya?ml)@/.exec(path)?.[1] ?? path))

/** What GitHub says in an answer that refuses, in one line. */
function reason(text: string) {
	let said = text
	try {
		const { message, errors } = JSON.parse(text) as { message?: unknown; errors?: unknown }
		const more = Array.isArray(errors) ? errors.map((one) => (typeof one === "string" ? one : one?.message)).filter((one) => typeof one === "string") : []
		if (typeof message === "string") said = [message, ...more].join(" ")
	} catch {
		// It isn't JSON, so it stands as it is.
	}
	return said.replace(/\s+/g, " ").trim().slice(0, 500)
}

/** `owner/name` from the address of a GitHub remote. */
export function repositoryOf(remote: string): string {
	const match = remote.trim().match(/^(?:https:\/\/|(?:ssh:\/\/)?git@)github\.com[/:]([\w.-]+\/[\w.-]+?)(?:\.git)?$/)
	if (!match?.[1]) throw new Error(`The remote "origin" isn't a GitHub repository: ${remote.trim() || "(none)"}`)
	return match[1]
}
