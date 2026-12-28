// What agents are told about tasks. Each message says first from whom it is, and what an agent or the user wrote stands
// behind `>` on every line, so nobody can write a line that looks like this program's. Delivery does the same with what
// agents write to each other (crates/delivery/src/letters.rs).

import type { Kept, Task } from "./tracker.ts"

/** Where a reader may begin a new line, or see the text in another order than it is. */
const BREAKS = /\r\n|[\u0000-\u0008\u000a-\u001f\u007f-\u009f\u2028\u2029\u202a-\u202e\u2066-\u2069]/

export const quoted = (text: string) => text.trim().split(BREAKS).map((line) => `> ${line}`).join("\n")

/** In one line, and not more than `most` characters. */
export function line(text: string, most = 120): string {
	const one = text.split(BREAKS).map((part) => part.trim()).filter(Boolean).join(" ")
	const all = [...one]
	return all.length > most ? `${all.slice(0, most).join("").trimEnd()}…` : one
}

/** What a task gives its Worker, for the user to look at before they start it. */
export function gives({ permissions, agent, place }: Task): string {
	const where = "folder" in place ? `in ${place.folder}` : `in a new worktree of ${place.new_worktree.of}`
	return line(`the role "${agent ?? "builder"}", ${permissions ? `the permission mode "${permissions}"` : "no permission mode of its own"}, ${where}`, 400)
}

const FROM = "From: the program that runs tasks, not the user"
const QUIET = 'If there is nothing to do or say, answer with exactly "(quiet)", which nobody is shown.'

export interface Brief {
	id: string
	task: Task
	/** The session that started it, or nothing when the user did. */
	from?: string
	/** Whom the result goes to. */
	parent?: string
	/** What was prepared in its folder. */
	prepared?: string
}

/** The first message to a Worker. */
export function brief({ id, task, from, parent, prepared }: Brief): string {
	return [
		`${FROM}\nYou have a task, ${id}. ${from ? `The Coordinator of this project, ${from}, gives it to you.` : "The user started it."} What to do:\n${quoted(task.goal)}`,
		`It is done when this holds:\n${quoted(task.check || "The goal is reached, and you have checked it yourself.")}`,
		...(task.issue ? [`It belongs to the issue ${task.issue} in the tracker.`] : []),
		...(prepared ? [prepared] : []),
		"Do the check yourself before you say that the task is done. When you are through, call `task_end` once, with `done` or `failed`, or with `needs_user` when only the user can answer something. " +
			(parent ? "What you say there goes to the Coordinator, who sees nothing else of this conversation." : "What you say there is what the user reads first.") +
			" Another Worker of this project can be asked with `message_send`, and `task_list` shows who does what.",
	].join("\n\n")
}

/** What the Worker's result looks like to its Coordinator. It is sent as a message of the Worker. */
export function result(record: Kept<Task>, state: "done" | "failed" | "needs_user", summary: string, check: string | undefined): string {
	const how = { done: "is done", failed: "failed", needs_user: "waits for something that only the user can say" }[state]
	const pulls = record.fields.pull_requests ?? []
	return [`My task ${record.id} ${how}: ${line(record.fields.goal)}`, summary.trim(), ...(check ? [`The check: ${check.trim()}`] : []), ...(pulls.length > 0 ? [`Pull requests: ${pulls.join(", ")}`] : [])].join("\n\n")
}

/** A Worker went idle and didn't say how its task ended. */
export const nudge = (id: string) =>
	`${FROM}\nYou stopped, and your task ${id} is still open. If it is done, or can't be done, call \`task_end\` and say so. If you wait for something that runs in the background, say what it is. Otherwise go on with it.`

/** Something happened to a task that its Worker didn't say itself. */
export function happened(record: Kept<Task>, what: string, why: string): string {
	return `${FROM}\nThe task ${record.id}, which the Worker ${record.fields.session} has, ${what}. The goal was:\n${quoted(line(record.fields.goal, 300))}\nThe reason:\n${quoted(why)}\n${QUIET}`
}

export const added = (record: Kept<Task>) =>
	`${FROM}\nThe user added the task ${record.id}:\n${quoted(record.fields.goal)}\nIt hasn't been started. When its turn has come, start it with \`task_start\` and this id. Ask the user first only when the goal can't be understood.`

export const settled = (from: string, to: string, text: string, why: string | undefined) =>
	`${FROM}\nSettled without you: the Worker ${from} wrote to the Worker ${to}. You don't have to do anything about it, and \`task_list\` shows the latest of these.\n${quoted(text)}${why ? `\nThe reason it gave:\n${quoted(why)}` : ""}`

export const held = (sessions: string[], stopped: boolean) =>
	`${FROM}\n${sessions.length > 1 ? `The agents ${sessions.join(" and ")} wrote to each other again and again` : `The agent ${sessions[0]} wrote to others again and again`}, without anything from the user in between. ${stopped ? "The user stopped them, so their messages aren't delivered any more" : "Their messages are held back now, and the user was asked whether they may go on"}. Look at what they are about with \`task_list\`, and settle it yourself: change a task, or end one. ${QUIET}`

export const report = (asked: boolean) =>
	`${FROM}\n${asked ? "The user asks how the project stands now" : "It is time to say how the project stands, because things happened since the last report"}. Look at \`task_list\`, then call \`project_report\` once. The user reads it on the home screen, in place of this conversation, so answer with exactly "(quiet)" afterwards.`

export const undoing = (what: Kept<Task>, commits: string[]) =>
	`Take back the task ${what.id} (“${line(what.fields.goal)}”) as a whole: undo exactly its commits ${commits.join(", ")}, and nothing else. Open a pull request with that. Its text says what is taken back and why.`

export function prepared(branch: string, done: string[], left: string[]): string {
	const made = done.length > 0 ? `The branch ${branch} is checked out in your folder, and a commit on it takes back ${done.join(", ")} already. Don't change that commit.` : `The branch ${branch} is checked out in your folder.`
	return left.length === 0 ? made : `${made} These didn't go by themselves, because later work changed the same lines: ${left.join(", ")}. Take them back by hand, in this order, with \`git revert\`, and keep what the later work added.`
}
