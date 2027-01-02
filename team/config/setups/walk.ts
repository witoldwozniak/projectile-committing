// Finds every command that a command runs, as far as its text says: also those within `sh -c '…'`, behind `env` or
// `xargs`, and in what a shell is given as input. It runs nothing, and says where it can't tell.
//
// This is a help against mistakes and not a wall. It knows the ordinary ways in which one command runs another, and
// doesn't go after programs that hide what they do.

import { basename } from "node:path"
import { FED, HOLE, read, type Simple, type Word } from "./read.ts"

export type Step =
	| {
			kind: "command"
			/** None, when all it does is to set variables or to write to a file. */
			words: Word[]
			/** Its words are only words, or options of its own: no other command stands in them. */
			speaks: boolean
			/** The same for this use of a program that can also start others: `git push origin fix/gh`. */
			names: boolean
			/** It writes to a file, or reads one, beside what its words say. */
			writes: boolean
			/** The variables that are set in front. */
			sets: { name: string; value: Word }[]
			/** It puts more words behind the last one. */
			more: boolean
	  }
	/** What runs here is known only when it runs. */
	| { kind: "unclear" }
	/** Code in another language. */
	| { kind: "code"; text: string }
	/** The text has no end where it should have one. */
	| { kind: "broken"; text: string }

/** A command that would take too long to read. */
export class TooLong extends Error {}

/** How much work one command may be, counted in words that are looked at. */
export class Budget {
	#left = 200_000
	spend(work: number) {
		this.#left -= work
		if (this.#left < 0) throw new TooLong("This command is too long to be read.")
	}
}

/** Programs whose words are only words: they never run them. */
const SPEAK = new Set("echo printf grep egrep fgrep rg ack ag man info whatis apropos which whereis type cat ls ll head tail wc less more test [ [[ case for select mkdir touch".split(" "))
/** Git's commands whose words are branches, addresses and files. */
const NAMING = new Set("add blame branch checkout clone commit diff fetch log merge mv pull push restore rm show stash status switch tag".split(" "))
/** With these among the words, Git runs what stands there: options for a program, settings, and addresses that are commands. */
const RUNS = /pack|exec|config|::|^!/

function onlyNames(name: string | undefined, rest: Word[]) {
	if (name === "cd" || name === "curl") return true
	return name === "git" && NAMING.has(rest[0]?.text ?? "") && rest.every(({ text, sure }) => sure && !RUNS.test(text) && !(rest[0]!.text === "clone" && /^-\w*u/.test(text)))
}

/** Shells, which read their commands from a file, from a word or from what runs before them. */
const SHELL = /^((ba|z|da|k|mk|a|fi)?sh|nu|pwsh)$/
/** Programs that run the command that stands behind their own words. */
export const LAUNCH = new Set(
	"env sudo doas su runuser nohup timeout nice ionice chrt time stdbuf unbuffer setsid taskset numactl command exec builtin busybox chroot unshare nsenter strace ltrace systemd-run flock watch script firejail bwrap proot rtx mise asdf uv poetry pipenv nix npx bunx entr direnv pass-cli xargs parallel find fd".split(" "),
)
/** Programs that put more words behind the ones that stand there. */
const MORE = new Set(["xargs", "parallel", "find", "fd"])
/** Programs that take a whole command as one word, and the options in front of it, if it needs one. */
const TAKES: Record<string, RegExp | null> = { watch: null, ssh: null, parallel: null, trap: null, su: /^(-\w*c|--command)$/, runuser: /^(-\w*c|--command)$/, script: /^(-\w*c|--command)$/, flock: /^(-\w*c|--command)$/, env: /^(-\w*S|--split-string)$/, git: /^(-x|--exec)$/ }
/** Programs that take code in another language. */
const CODE = /^(python|pypy|node|nodejs|bun|deno|perl|ruby|php|lua|luajit|awk|gawk|mawk|nawk|tclsh|osascript|Rscript)[\d.]*$/i
/** The input of a command, as a file. */
const INPUT = /^(-|\/dev\/(stdin|fd\/\d+)|\/proc\/self\/fd\/\d+)$/
const DEPTH = 6

export interface Reading {
	/** Says of a program that no command stands in its words. */
	itself: (program: string) => boolean
	/** All that the agent wrote, for a shell that reads what another command writes. */
	whole: string
	budget: Budget
}

export function walk(source: string, reading: Reading, depth = 0): Step[] {
	if (depth > DEPTH) return [{ kind: "unclear" }]
	const { commands, broken } = read(source)
	const steps = commands.flatMap((command) => within(command, reading, depth))
	if (broken) steps.push({ kind: "broken", text: source })
	return steps
}

/** What a word names as a program, when that is certain. */
export const programOf = (word: Word) => (word.sure ? basename(word.text).toLowerCase() : undefined)

function within({ words, input, redirects, assigns, values, names }: Simple, reading: Reading, depth: number): Step[] {
	const [head, ...rest] = words
	const sets = names.map((name, index) => ({ name, value: values[index]! }))
	// Only variables, or a file that is emptied.
	if (!head) return sets.length > 0 || redirects ? [{ kind: "command", words: [], speaks: true, names: false, more: false, writes: redirects, sets }] : []
	reading.budget.spend(words.length)
	const name = programOf(head)
	const step = { kind: "command" as const, words, speaks: false, names: onlyNames(name, rest), more: false, writes: redirects, sets }
	if (name === undefined || name === "") return [{ kind: "unclear" }, step]
	const inner = (text: string) => walk(text, reading, depth + 1)
	// Which program it starts isn't known, but it may well be one that the whole command names.
	const unclear: Step[] = [{ kind: "unclear" }, { kind: "code", text: reading.whole }]
	if (name === "just") {
		const command = rest.findIndex(({ text }) => /^(-\w*c|--command)$/.test(text))
		const file = rest.some(({ text }, index) => (/^(-\w*f|--justfile)$/.test(text) && fromInput(rest[index + 1])) || /^--justfile=(-|\/dev\/)/.test(text))
		return [{ ...step, speaks: true }, ...(file ? unclear : []), ...(command < 0 ? [] : within({ words: rest.slice(command + 1), input, redirects, assigns, targets: [], values: [], names: [] }, reading, depth))]
	}
	const asks = name === "command" && /^-p?[vV]/.test(rest[0]?.text ?? "")
	// The command that is started stands behind these.
	const behind = name === "corepack" ? 0 : name === "git" && /\bbisect run\b/.test(rest.map(({ text }) => text).join(" ")) ? rest.findIndex(({ text }, index) => text === "run" && rest[index - 1]?.text === "bisect") + 1 : undefined
	if (behind !== undefined) return [{ ...step, speaks: true }, ...within({ words: rest.slice(behind), input, redirects, assigns, targets: [], values: [], names: [] }, reading, depth)]
	if (reading.itself(name) || SPEAK.has(name) || asks) return [{ ...step, speaks: true }]
	const steps: Step[] = [{ ...step, more: MORE.has(name) }]

	/** What `xargs -I` or `find` replaces, which can be anything. */
	const replaced = MORE.has(name) ? ["{}", ...rest.flatMap(({ text }, index) => /^(?:-I|--replace=)(.*)$/.exec(text)?.slice(1).map((mark) => mark || (rest[index + 1]?.text ?? "")) ?? [])].filter(Boolean) : []
	const given = (word: Word) => replaced.reduce((text, mark) => text.replaceAll(mark, HOLE), word.text)
	for (const [index, word] of words.entries()) {
		const program = index === 0 || LAUNCH.has(name) ? programOf(word) : undefined
		if (program && SHELL.test(program)) steps.push(...shell(words.slice(index + 1), input, given, inner, unclear))
	}
	if (name === "eval") steps.push(...inner(rest.map(({ text }) => text).join(" ")))
	if (name === "source" || name === ".") if (fromInput(rest[0])) steps.push(...(input.length > 0 ? input.flatMap(inner) : unclear))
	// `xargs env` runs what it is given.
	if (MORE.has(name) && rest.length > 0 && LAUNCH.has(programOf(rest.at(-1)!) ?? "")) steps.push(...unclear)
	const taking = Object.hasOwn(TAKES, name) ? TAKES[name] : undefined
	for (const [index, word] of rest.entries()) {
		const joined = /^--(?:exec|command|run|eval|split-string)=(.*)$/s.exec(word.text)?.[1]
		if (joined && !CODE.test(name)) steps.push(...inner(joined))
		if (taking === null ? /\s/.test(word.text) : taking?.test(rest[index - 1]?.text ?? "")) steps.push(...inner(given(word)))
	}
	if (name === "alias") for (const word of rest) steps.push(...inner(word.text.replace(/^[^=]*=/, "")))
	if (CODE.test(name)) for (const text of [...rest.map((word) => word.text), ...input]) steps.push({ kind: "code", text })
	// Git runs what stands in some of its settings.
	if (name === "git") for (const word of rest) if (/^(!|alias\.[^=]*=!?)/.test(word.text)) steps.push(...inner(word.text.replace(/^[^!=]*[!=]!?/, "")))
	return steps
}

const fromInput = (word: Word | undefined) => word !== undefined && (INPUT.test(word.text) || word.text.startsWith(FED))

/** What a shell runs that is given these words. Commands in a file are out of reach. */
function shell(words: Word[], input: string[], given: (word: Word) => string, inner: (text: string) => Step[], unclear: Step[]): Step[] {
	let [code, stdin] = [false, false]
	let at = 0
	for (; at < words.length; at++) {
		const { text } = words[at]!
		if (/^--(version|help)$/.test(text)) return []
		if (text === "--") {
			at++
			break
		}
		if (text === "-" || !/^[-+]/.test(text)) break
		if (/^-\w*c/.test(text)) code = true
		if (/^-\w*s/.test(text)) stdin = true
		if (/^([-+]\w*[oO]|--rcfile|--init-file)$/.test(text)) at++
	}
	const first = words[at]
	if (code) return first ? inner(given(first)) : unclear
	if (first && !stdin && !fromInput(first)) return []
	return input.length > 0 ? input.flatMap(inner) : unclear
}
