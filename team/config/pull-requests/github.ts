// The few GitHub calls the two tools need. https://docs.github.com/en/rest

export interface Pull {
	number: number
	title: string
	state: string
	draft: boolean
	commits: number
	/** GitHub works it out after a push. Until then it is null. */
	mergeable: boolean | null
	merged: boolean
	/** The commit on the branch that it went into, once it is merged. */
	merge_commit_sha: string | null
	html_url: string
	head: { sha: string }
	base: { ref: string }
}

export interface Commit {
	sha: string
	commit: { message: string }
}

export interface Run {
	id: number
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
export class GitHubRefused extends Error {}

/** GitHub gave no answer, or one that says nothing: it is down, can't be reached, or was asked too often. Later it may answer. */
export class Unanswered extends Error {}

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
		return this.#call<Pull>("GET", `pulls/${number}`, signal)
	}

	commits(number: number, signal: AbortSignal) {
		return this.#call<Commit[]>("GET", `pulls/${number}/commits?per_page=100`, signal)
	}

	/** The newest run of a workflow for the pull requests of this commit. */
	async run(workflow: string, sha: string, signal: AbortSignal) {
		const query = `event=pull_request&head_sha=${sha}&per_page=1`
		const page = await this.#call<{ workflow_runs: Run[] }>("GET", `actions/workflows/${workflow}/runs?${query}`, signal)
		return page.workflow_runs[0]
	}

	/** The checks of a run, each with its own end. One can have failed while others still run. */
	async jobs(run: number, signal: AbortSignal) {
		return (await this.#call<{ jobs: Job[] }>("GET", `actions/runs/${run}/jobs?filter=latest&per_page=100`, signal)).jobs
	}

	/** A review that is only a comment: GitHub lets nobody approve a pull request of their own account. */
	review(number: number, sha: string, body: string, comments: LineComment[], signal: AbortSignal) {
		return this.#call<{ html_url: string }>("POST", `pulls/${number}/reviews`, signal, {
			commit_id: sha,
			event: "COMMENT",
			body,
			comments: comments.map((comment) => ({ ...comment, side: "RIGHT" })),
		})
	}

	/** GitHub refuses when the newest commit is no longer `sha`. */
	merge(number: number, sha: string, title: string, message: string, signal: AbortSignal) {
		return this.#call<{ sha: string }>("PUT", `pulls/${number}/merge`, signal, {
			sha,
			merge_method: "squash",
			commit_title: title,
			commit_message: message,
		})
	}

	async #call<T>(method: string, path: string, signal: AbortSignal, body?: unknown): Promise<T> {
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
			const why = `GitHub answered ${response.status} to ${method} ${path}: ${await all(response.text())}`
			// Its limits: https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api
			const tooOften = response.status === 429 || (response.status === 403 && (response.headers.get("x-ratelimit-remaining") === "0" || response.headers.has("retry-after")))
			// What went wrong on its side may be done all the same.
			throw response.status < 500 && !tooOften ? new GitHubRefused(why) : new Unanswered(why)
		}
		return all(response.json() as Promise<T>)
	}
}

/** `owner/name` from the address of a GitHub remote. */
export function repositoryOf(remote: string): string {
	const match = remote.trim().match(/^(?:https:\/\/|(?:ssh:\/\/)?git@)github\.com[/:]([\w.-]+\/[\w.-]+?)(?:\.git)?$/)
	if (!match?.[1]) throw new Error(`The remote "origin" isn't a GitHub repository: ${remote.trim() || "(none)"}`)
	return match[1]
}
