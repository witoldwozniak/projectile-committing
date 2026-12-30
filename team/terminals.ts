// What runs in the terminals on the team's displays. The server only names it by conversation, and doesn't list all of them, so
// this reads it from the system.

import { readFileSync, readdirSync } from "node:fs"
import { basename } from "node:path"
import { kill } from "./left.ts"

interface Process {
	pid: number
	/** The name of the file that was started, cut after 15 bytes. */
	file: string
	parent: number
	/** What was started together, such as the programs of one line. */
	group: number
	session: number
	/** The group that has the keyboard of the terminal. */
	front: number
	/** When it was started, in the clock of the system. A number is given again, and never with the same time. */
	since: string
	/** The program and what it was given. */
	words: string[]
}

const SHELL = /^(ba|z|fi|da|k|a|mk|c|tc)?sh$/

/** The programs in front in the terminals of the server that keeps its data in `home`, one for each terminal where something
 * runs. Each as {@link shown} says. A shell that waits, and what it runs in the background, don't count. */
export function inTerminals(home: string) {
	const all = processes()
	return terminals(home, all).flatMap((terminal) => {
			const front = all.filter((one) => one.session === terminal.pid && one.group === one.front && !waits(one))
			// The terminal's own program comes last: a shell runs others, but it can have become one itself with `exec`.
			const [first] = front.sort((one, other) => Number(one === terminal) - Number(other === terminal) || one.pid - other.pid)
			return first ? [shown(first)] : []
		})
}

/** The first program of each terminal. */
function terminals(home: string, all: Process[]) {
	// OpenCode's program for terminals. Each terminal is a child of it, with a session of its own.
	const service = all.find((one) => one.words[0]?.includes("opencode-pty") && one.words.some((word) => word.startsWith(`${home}/`)))
	return all.filter((one) => one.parent === service?.pid && one.session === one.pid)
}

/** How long a program in a terminal has to end after that is closed. */
const ENDS_MS = 1000

/** Looks what is in front in the terminals of `home` now, and returns what ends that once they are closed: a closed terminal only
 * asks its programs to end, and one that doesn't would run on where nobody sees it. What somebody put into the background is left
 * to the shell, as in any terminal, so that `nohup` still means what it says. */
export function endsTerminals(home: string) {
	const all = processes()
	const sessions = new Set(terminals(home, all).map(({ pid }) => pid))
	const those = all.filter((one) => sessions.has(one.session) && one.group === one.front).map(({ pid, since }) => `${pid} ${since}`)
	const left = () => processes().filter(({ pid, since }) => those.includes(`${pid} ${since}`))
	return async () => {
		if (those.length === 0) return
		for (const end = Date.now() + ENDS_MS; Date.now() < end; await Bun.sleep(50)) if (left().length === 0) return
		for (const { pid } of left()) kill(pid, "SIGKILL")
	}
}

/** Options of shells that take the next word, such as in `bash --rcfile FILE -o vi`. The commands for fish run before it waits. */
const TAKES = /^(--(rcfile|init-file|init-command)|[-+][A-Za-z]*[oO])$/

/** A shell without a script or a command waits for one, also when somebody opened it in another one. */
export function waits(one: Pick<Process, "words" | "file">) {
	const [, ...words] = one.words
	return SHELL.test(nameOf(one)) && words.every((word, at) => /^[-+]/.test(word) || TAKES.test(words[at - 1] ?? ""))
}

/** A plain name, such as of a script or of what the program is to do. An address or a setting isn't one. */
const PLAIN = /^[A-Za-z0-9._/-]+$/

/** The program and the word right after it, such as `bun run`. Nothing else, because it can hold a password: that is why a
 * word after an option doesn't count either. */
export function shown(one: Pick<Process, "words" | "file">) {
	const word = one.words[1] ?? ""
	const plain = PLAIN.test(word) && !word.startsWith("-") ? basename(word) : ""
	return plain !== "" && plain.length <= 40 ? `${nameOf(one)} ${plain}` : nameOf(one)
}

/** A program can write anything in the place of its name, so only a space that is in the name of its file or in the path to it
 * is taken for a part of it. A shell that signs somebody in has a line before its name. */
function nameOf({ words: [program = ""], file }: Pick<Process, "words" | "file">) {
	const name = basename(program)
	const isFile = name === file || (Buffer.byteLength(file) === LONGEST && name.startsWith(file) && !name.slice(file.length).includes(" "))
	return (isFile ? name : basename(program.split(" ")[0]!).replace(/^-/, "")) || "A program"
}

/** The system keeps no more of the name of a file: https://man7.org/linux/man-pages/man5/proc_pid_comm.5.html */
const LONGEST = 15

function processes(): Process[] {
	return readdirSync("/proc").flatMap((pid) => {
		if (!/^\d+$/.test(pid)) return []
		try {
			// The name comes first, in brackets, and may hold any letter: https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html
			const stat = readFileSync(`/proc/${pid}/stat`, "utf8")
			const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ")
			const [, parent, group, session, , front] = fields.map(Number)
			const file = stat.slice(stat.indexOf("(") + 1, stat.lastIndexOf(")"))
			const words = readFileSync(`/proc/${pid}/cmdline`, "utf8").split("\0").slice(0, -1)
			return [{ pid: Number(pid), file, parent: parent!, group: group!, session: session!, front: front!, since: fields[19]!, words }]
		} catch (problem) {
			// It ended meanwhile.
			if (["ENOENT", "ESRCH"].includes((problem as NodeJS.ErrnoException).code ?? "")) return []
			throw problem
		}
	})
}
