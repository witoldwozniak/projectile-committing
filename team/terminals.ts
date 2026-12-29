// What runs in the terminals on the team's displays. The server only names it by conversation and without what a program was
// given, and doesn't list all conversations, so this reads it from the system.

import { readFileSync, readdirSync } from "node:fs"

interface Process {
	pid: number
	parent: number
	/** What was started together, such as the programs of one line. */
	group: number
	session: number
	/** The group that has the keyboard of the terminal. */
	front: number
	line: string
}

/** A shell that somebody opened in another one waits for a command, too. */
const SHELL = /^-?(\S*\/)?(ba|z|fi|da|k|a|mk|c|tc)?sh$/

/** The commands in front in the terminals of the server that keeps its data in `home`, one for each terminal where something
 * runs. A shell that waits, and what it runs in the background, don't count. */
export function inTerminals(home: string) {
	const all = processes()
	// OpenCode's program for terminals. Each terminal is a child of it, with a session of its own.
	const service = all.find((one) => one.line.includes("opencode-pty") && one.line.includes(`--runtime-dir ${home}/`))
	if (!service) return []
	return all
		.filter((one) => one.parent === service.pid && one.session === one.pid)
		.flatMap((terminal) => {
			const front = all.filter((one) => one.session === terminal.pid && one.pid !== terminal.pid && one.group === one.front)
			const first = front.sort((one, other) => one.pid - other.pid).find((one) => !SHELL.test(one.line))
			return first ? [first.line] : []
		})
}

function processes(): Process[] {
	return readdirSync("/proc").flatMap((pid) => {
		if (!/^\d+$/.test(pid)) return []
		try {
			// The name comes first, in brackets, and may hold any letter: https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html
			const stat = readFileSync(`/proc/${pid}/stat`, "utf8")
			const [, parent, group, session, , front] = stat.slice(stat.lastIndexOf(")") + 2).split(" ").map(Number)
			const line = readFileSync(`/proc/${pid}/cmdline`, "utf8").replaceAll("\0", " ").trim()
			return [{ pid: Number(pid), parent: parent!, group: group!, session: session!, front: front!, line }]
		} catch (problem) {
			// It ended meanwhile.
			if (["ENOENT", "ESRCH"].includes((problem as NodeJS.ErrnoException).code ?? "")) return []
			throw problem
		}
	})
}
