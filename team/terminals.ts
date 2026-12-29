// What runs in the terminals on the team's displays. The server only names it by conversation, and doesn't list all of them, so
// this reads it from the system.

import { readFileSync, readdirSync } from "node:fs"
import { basename } from "node:path"

interface Process {
	pid: number
	parent: number
	/** What was started together, such as the programs of one line. */
	group: number
	session: number
	/** The group that has the keyboard of the terminal. */
	front: number
	/** The program and what it was given. */
	words: string[]
}

const SHELL = /^(ba|z|fi|da|k|a|mk|c|tc)?sh$/

/** The programs in front in the terminals of the server that keeps its data in `home`, one for each terminal where something
 * runs. Each as {@link shown} says. A shell that waits, and what it runs in the background, don't count. */
export function inTerminals(home: string) {
	const all = processes()
	// OpenCode's program for terminals. Each terminal is a child of it, with a session of its own.
	const service = all.find((one) => one.words[0]?.includes("opencode-pty") && one.words.some((word) => word.startsWith(`${home}/`)))
	if (!service) return []
	return all
		.filter((one) => one.parent === service.pid && one.session === one.pid)
		.flatMap((terminal) => {
			const front = all.filter((one) => one.session === terminal.pid && one.group === one.front && !waits(one))
			// The terminal's own program comes last: a shell runs others, but it can have become one itself with `exec`.
			const [first] = front.sort((one, other) => Number(one === terminal) - Number(other === terminal) || one.pid - other.pid)
			return first ? [shown(first)] : []
		})
}

/** A shell without a script or a command waits for one, also when somebody opened it in another one. */
function waits(one: Process) {
	return SHELL.test(nameOf(one)) && one.words.slice(1).every((word) => word.startsWith("-"))
}

/** A plain name, such as of a script or of what the program is to do. An address or a setting isn't one. */
const PLAIN = /^[A-Za-z0-9._/-]+$/

/** The program and the word right after it, such as `bun run`. Nothing else, because it can hold a password: that is why a
 * word after an option doesn't count either. */
export function shown(one: Pick<Process, "words">) {
	const word = one.words[1] ?? ""
	const plain = PLAIN.test(word) && !word.startsWith("-") ? basename(word) : ""
	return plain !== "" && plain.length <= 40 ? `${nameOf(one)} ${plain}` : nameOf(one)
}

/** A program can write anything in the place of its name, so that ends with the first space. A shell that signs somebody in
 * has a line before it. */
function nameOf({ words: [program = ""] }: Pick<Process, "words">) {
	return basename(program.split(" ")[0]!).replace(/^-/, "") || "A program"
}

function processes(): Process[] {
	return readdirSync("/proc").flatMap((pid) => {
		if (!/^\d+$/.test(pid)) return []
		try {
			// The name comes first, in brackets, and may hold any letter: https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html
			const stat = readFileSync(`/proc/${pid}/stat`, "utf8")
			const [, parent, group, session, , front] = stat.slice(stat.lastIndexOf(")") + 2).split(" ").map(Number)
			const words = readFileSync(`/proc/${pid}/cmdline`, "utf8").split("\0").slice(0, -1)
			return [{ pid: Number(pid), parent: parent!, group: group!, session: session!, front: front!, words }]
		} catch (problem) {
			// It ended meanwhile.
			if (["ENOENT", "ESRCH"].includes((problem as NodeJS.ErrnoException).code ?? "")) return []
			throw problem
		}
	})
}
