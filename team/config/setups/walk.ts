// Finds every command that a command runs, as far as its text says: also those within `sh -c '…'`, behind `env` or
// `xargs`, and in what a shell is given as input. It runs nothing, and says where it can't tell.

import { basename } from "node:path"
import { read, type Simple, type Word } from "./read.ts"

export type Step =
	| {
			kind: "command"
			words: Word[]
			/** Its words are only words, or options of its own: no other command stands in them. */
			speaks: boolean
			/** It is known to run another command that stands among its words, such as `env`. */
			launches: boolean
			/** It writes to a file, or sets variables in front. */
			writes: boolean
			/** It puts more words behind the last one. */
			more: boolean
	  }
	/** What runs here is known only when it runs. */
	| { kind: "unclear" }
	/** Code in another language. */
	| { kind: "code"; text: string }
	/** The text has no end where it should have one. */
	| { kind: "broken"; text: string }

/** Programs whose words are only words: they never run them. */
const SPEAK = new Set("echo printf grep egrep fgrep rg ack ag man info whatis apropos which whereis type cat ls ll head tail wc less more test [ [[ case for select mkdir touch".split(" "))
/** Programs that take a word as a command to read. */
const SHELLS = new Set("sh bash zsh dash ksh mksh ash fish busybox eval source . su runuser ssh watch parallel script env flock trap nu pwsh".split(" "))
/** Shells that read from what runs before them. */
const READERS = /^(ba|z|da|k|mk|a|fi)?sh$/
/** Programs that take code in another language. */
const CODE = /^(python|pypy|node|nodejs|bun|deno|perl|ruby|php|lua|luajit|awk|gawk|mawk|nawk|tclsh|osascript|Rscript)[\d.]*$/i
/** Programs that put more words behind the ones that stand there. */
const MORE = new Set(["xargs", "parallel", "find", "fd"])
/** Options whose next word is a command to read, in many programs. */
const RUNS = /^(-\w*[cexS]|--(exec|command|run|eval|split-string))$/
/** Programs that run the command that stands behind their own words. */
const LAUNCH = new Set("sudo doas nohup timeout nice ionice time stdbuf setsid command exec builtin chroot unshare strace ltrace systemd-run direnv pass-cli npx bunx".split(" "))
const DEPTH = 6

/** `itself` says of a program that no command stands in its words. `whole` is all that the agent wrote, for a shell that
 * reads what another command writes. */
export function walk(source: string, itself: (program: string) => boolean, whole = source, depth = 0): Step[] {
	if (depth > DEPTH) return [{ kind: "unclear" }]
	const { commands, broken } = read(source)
	const steps = commands.flatMap((command) => within(command, itself, whole, depth))
	if (broken) steps.push({ kind: "broken", text: source })
	return steps
}

function within({ words, input, redirects, assigns }: Simple, itself: (program: string) => boolean, whole: string, depth: number): Step[] {
	const [head, ...rest] = words
	if (!head) return []
	const step = { kind: "command" as const, words, speaks: false, launches: false, more: false, writes: redirects || assigns }
	if (!head.fixed) return [{ kind: "unclear" }, step]
	const name = basename(head.text).toLowerCase()
	const asks = name === "command" && rest[0]?.fixed === true && /^-p?[vV]/.test(rest[0].text)
	if (itself(head.text) || SPEAK.has(name) || asks) return [{ ...step, speaks: true }]
	const steps: Step[] = [{ ...step, launches: LAUNCH.has(name) || SHELLS.has(name) || MORE.has(name), more: MORE.has(name) }]
	const inner = (text: string) => steps.push(...walk(text, itself, whole, depth + 1))
	const shell = words.some((word) => word.fixed && SHELLS.has(basename(word.text).toLowerCase()))
	for (const [index, word] of rest.entries()) {
		const before = rest[index - 1]
		const code = before?.fixed === true && RUNS.test(before.text)
		if (word.fixed && (shell || code)) {
			if (/[\s;|&$`'"\\]/.test(word.text)) inner(word.text)
		} else if (word.fixed) inner(/^--(?:exec|command|run|eval)=(.*)$/s.exec(word.text)?.[1] ?? "")
		else if (name === "eval" || (shell && code)) steps.push({ kind: "unclear" })
	}
	if (shell) for (const text of input) text === "\0" ? steps.push({ kind: "unclear" }) : inner(text)
	// A shell that is given nothing reads its commands from whatever runs before it.
	if (READERS.test(name) && input.length === 0 && rest.every((word) => word.fixed && /^-(?!\w*c)|^\+/.test(word.text) && !/^--(version|help)$/.test(word.text))) steps.push({ kind: "unclear" }, { kind: "code", text: whole })
	if (name === "alias") for (const word of rest) inner(word.text.replace(/^[^=]*=/, ""))
	if (CODE.test(name)) for (const text of [...rest.map((word) => word.text), ...input]) steps.push({ kind: "code", text })
	// Git runs what stands in some of its options and settings.
	if (name === "git") for (const word of rest) if (/^(!|(-c)?alias\.[^=]*=!?)/.test(word.text)) inner(word.text.replace(/^[^!=]*[!=]!?/, ""))
	return steps
}
