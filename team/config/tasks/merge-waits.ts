// What the tests of merges that wait for their checks share: a project with pull requests that a builder's task made, and a
// reviewer that approves them.

import { join } from "node:path"
import { until, World } from "./stand-ins.ts"

/** The pace of the waiting, in seconds, so that a test doesn't take minutes. */
export const QUICK = { every: 0.4, start: 3, finish: 12, silent: 4, answer: 3 }

export const heard = async (world: World, session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))

/** What the Coordinator was told about the merge of a pull request that waited. */
export const told = async (world: World, coordinator: string, pull: number) => (await heard(world, coordinator)).filter((text) => new RegExp(`^Pull request ${pull} (is merged|wasn't merged)`, "m").test(text))

export interface Lamps {
	folder: string
	project: string
	coordinator: string
	/** The builder's task, which made every pull request. */
	task: string
	/** Opens the next pull request, approved by a reviewer. Gives its number and its newest commit. */
	next(): Promise<{ pull: number; head: string }>
	/** A reviewer says something else about it. */
	review(pull: number, commit: string, verdict: "approved" | "changes"): Promise<string>
}

/** A project in which one task of a builder has made `count` branches, each with a commit of its own in another file. */
export async function lamps(world: World, count: number): Promise<Lamps> {
	const { id: project, folder } = await world.project("lamps", {}, true)
	const coordinator = await world.session(folder)
	const reviewer = await world.session(folder, "reviewer")
	const origin = join(world.home, "lamps.git")
	const branch = (pull: number) => `git switch -q -c change-${pull} origin/main && echo ${pull} > lamp-${pull}.txt && git add -A && git commit -q -m "Light ${pull}" --trailer "Role: builder" --trailer "Session: $OPENCODE_SESSION_ID"`
	const pulls = Array.from({ length: count }, (_, at) => at + 1)
	const command = `git fetch -q origin && ${pulls.map(branch).join(" && ")} && git push -q origin ${pulls.map((pull) => `change-${pull}`).join(" ")}`
	world.work("Light them all", { tools: [{ name: "shell", input: { command, description: "Change it" } }] }, { tools: [{ name: "task_end", input: { state: "done", summary: "They are there.", check: "I checked." } }] })
	const task = /task_[0-9a-f]+/.exec(await world.use(coordinator, "task_start", { goal: "Light them all", why: "To try it" }))![0]
	await until("the builder's task", async () => (await world.task(task)).fields.state === "done", 60_000)
	await until("its result", async () => JSON.stringify(await world.messages(coordinator)).includes(`My task ${task} is done`))
	await world.idle(coordinator)
	const git = (...words: string[]) => world.git(origin, ...words)
	const review = (pull: number, commit: string, verdict: "approved" | "changes") => world.use(reviewer, "review_pull", { pull, commit, verdict, summary: "It does what it says." })
	let opened = 0
	return {
		folder,
		project,
		coordinator,
		task,
		review,
		next: async () => {
			const pull = ++opened
			if (pull > count) throw new Error(`Only ${count} pull requests were made.`)
			const head = git("rev-parse", `change-${pull}`)
			world.github.open(pull, `Light ${pull}`, [{ sha: head, message: git("show", "-s", "--format=%B", head) }])
			const said = await review(pull, head, "approved")
			if (!said.includes(`Approved ${head}`)) throw new Error(`The review wasn't taken: ${said}`)
			return { pull, head }
		},
	}
}
