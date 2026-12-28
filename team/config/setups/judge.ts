// How far agents may go with each tool. A command is taken apart, and what it does with a tool that has a limit is
// allowed, asked for or refused. This stops accidents and isn't a wall: a program that starts the tool by itself isn't
// seen here. What can't be closed is written on the page (crates/tools).

import { basename } from "node:path"
import known from "./known.json"
import { read, type Simple, type Word } from "./read.ts"

export type Reach = "freely" | "look_only" | "always_ask" | "never"

/** Words that begin a command which only looks. */
export type Look =
	| string
	| {
			words: string
			/** Options with which it does more than look, or shows a secret. */
			without?: string[]
			/** The only options with which it looks. */
			only?: string[]
	  }

export interface Known {
	name: string
	/** Other names of the same program. */
	also?: string[]
	about: string
	/** How far agents may go until the user says otherwise. */
	start: Reach
	/** What it changes is the whole computer. */
	wide?: boolean
	version: string[]
	/** The oldest version that has what the app needs of it. */
	oldest?: string
	signed_in?: { run: string[]; yes: Sign; no: Sign; source: string }
	/** What the user runs to sign in. */
	sign_in?: string
	/** Options that stand between the words of a command and take the next word. */
	values?: string[]
	looks: Look[]
	/** Whether `--help` behind a command only explains it. */
	help?: boolean
	/** Where the above comes from. */
	sources: string[]
}

export type Sign = { exit?: number; says?: string }

export const KNOWN = known as Known[]

/** How far agents may go with each tool: what the setup says, and how the known ones start. */
export function reaches(tools: Record<string, Reach>): Map<string, Reach> {
	return new Map([...KNOWN.map((tool) => [tool.name, tool.start] as const), ...Object.entries(tools)])
}

export type Effect = "allow" | "ask" | "deny"

export interface Verdict {
	/** `undefined`: nothing in the command is about a tool with a limit, or what it does beside that isn't ours to allow. */
	effect?: Effect
	why?: string
}

/** Programs whose words are only words: they never run them. */
const SPEAK = new Set("echo printf grep egrep fgrep rg ack ag man info whatis apropos which whereis type cat ls ll head tail wc less more test [ mkdir touch".split(" "))
/** Programs that take a word as a command to read. */
const SHELLS = new Set("sh bash zsh dash ksh mksh ash fish busybox eval source . su runuser ssh watch parallel script env flock trap nu pwsh".split(" "))
const READERS = /^(ba|z|da|k|mk|a|fi)?sh$/
/** Programs that take code in another language. */
const CODE = /^(python|pypy|node|nodejs|bun|deno|perl|ruby|php|lua|luajit|awk|gawk|mawk|nawk|tclsh|osascript|Rscript)[\d.]*$/i
/** Programs that put more words behind the ones that stand there. */
const MORE = new Set(["xargs", "parallel", "find", "fd"])
/** Options whose next word is a command to read, in many programs. */
const RUNS = /^(-\w*[cexS]|--(exec|command|run|eval|split-string))$/
const DEPTH = 6

const RANK = { free: 0, none: 1, ask: 2, deny: 3 } as const
interface Found {
	rank: number
	why?: string
}
const NOTHING: Found = { rank: RANK.none }

export interface Question {
	/** The simple commands of the command, or all of it when it couldn't be taken apart. */
	parts: readonly string[]
	/** Why it couldn't be taken apart. */
	opaque?: string
	/** The whole command as the agent wrote it, when that is known. */
	whole?: string
	tools: Map<string, Reach>
	/** Follows a link to a program, so that another name for a tool doesn't hide it. */
	real?: (program: string) => string | undefined
}

export function judge(question: Question): Verdict {
	const { tools, parts, opaque, whole } = question
	const limited = [...tools].some(([, reach]) => reach !== "freely")
	const judges = new Judge(tools, question.real, whole ?? parts.join("\n"))
	const found = parts.map((part) => judges.script(part, 0))
	// Once more in one piece, so that nothing gets lost in how it was taken apart.
	if (whole !== undefined) found.push(judges.script(whole, 0))
	if (opaque?.startsWith("dynamic") && limited) found.push(judges.unclear())
	const worst = found.reduce((a, b) => (b.rank > a.rank ? b : a), { rank: RANK.free } as Found)
	if (worst.rank === RANK.deny) return { effect: "deny", why: worst.why }
	if (worst.rank === RANK.ask) return { effect: "ask", why: worst.why }
	// Allowed only when nothing else goes on. What OpenCode doesn't pass on as a part, such as `export`, is in `whole`.
	const plain = whole !== undefined && !opaque && !/(^|[\s;&|(){}`])(export|declare|typeset|local|readonly|set|alias|unalias|source|eval|trap|shopt|function|\.)(\s|$)|[A-Za-z_]\w*\+?=|\(\)/.test(outside(whole))
	return worst.rank === RANK.free && parts.length > 0 && plain ? { effect: "allow" } : {}
}

/** The command without what stands in single quotes, which can't set anything. */
function outside(command: string) {
	return command.replace(/'[^']*'/g, "''").replace(/\s--?[\w-]+=/g, " ")
}

class Judge {
	readonly #reaches = new Map<string, { tool: string; reach: Reach }>()

	constructor(
		tools: Map<string, Reach>,
		readonly real: (program: string) => string | undefined = () => undefined,
		/** All that the agent wrote, for what goes from one command into another. */
		readonly whole = "",
	) {
		for (const [tool, reach] of tools)
			for (const name of [tool, ...(KNOWN.find((one) => one.name === tool)?.also ?? [])]) this.#reaches.set(name.toLowerCase(), { tool, reach })
	}

	script(source: string, depth: number): Found {
		if (depth > DEPTH) return this.unclear()
		const { commands, broken } = read(source)
		const found = commands.map((command) => this.#command(command, depth))
		if (broken) found.push(this.#mention(source))
		return worst(found)
	}

	/** For a command that can't be read. */
	unclear(): Found {
		return { rank: RANK.ask, why: "It isn't clear from the text which program this starts. Name the program plainly, without variables or `eval`, and it doesn't have to be asked for." }
	}

	#command(command: Simple, depth: number): Found {
		const { words, input } = command
		const [head, ...rest] = words
		if (!head) return NOTHING
		if (!head.fixed) return worst([this.#limited ? this.unclear() : NOTHING, this.#within(rest, false)])
		const found = this.#tool(head.text, true)
		if (found) {
			const verdict = this.#reach(found, rest)
			return verdict.rank === RANK.free && (command.redirects || command.assigns) ? NOTHING : verdict
		}
		const name = basename(head.text).toLowerCase()
		if (SPEAK.has(name)) return NOTHING
		if (name === "command" && rest[0]?.fixed && /^-p?[vV]/.test(rest[0].text)) return NOTHING
		const all = [this.#within(rest, MORE.has(name))]
		const shell = [head, ...rest].some((word) => word.fixed && SHELLS.has(basename(word.text).toLowerCase()))
		for (const [index, word] of rest.entries()) {
			const before = rest[index - 1]
			const code = before?.fixed === true && RUNS.test(before.text)
			if (word.fixed && (shell || code)) all.push(/[\s;|&$`'"\\]/.test(word.text) ? this.script(word.text, depth + 1) : NOTHING)
			else if (word.fixed) all.push(this.script(/^--(?:exec|command|run|eval)=(.*)$/s.exec(word.text)?.[1] ?? "", depth + 1))
			else if (this.#limited && (name === "eval" || (shell && code))) all.push(this.unclear())
		}
		if (shell) for (const text of input) all.push(text !== "\0" ? this.script(text, depth + 1) : this.#limited ? this.unclear() : NOTHING)
		// A shell that is given nothing reads its commands from whatever runs before it.
		if (READERS.test(name) && input.length === 0 && this.#limited && rest.every((word) => word.fixed && /^-(?!\w*c)|^\+/.test(word.text) && !/^--(version|help)$/.test(word.text))) all.push(this.unclear(), this.#mention(this.whole))
		if (name === "alias") for (const word of rest) all.push(this.script(word.text.replace(/^[^=]*=/, ""), depth + 1))
		if (CODE.test(name)) for (const text of [...rest.map((word) => word.text), ...input]) all.push(this.#mention(text))
		// Git runs what stands in some of its options and settings.
		if (name === "git") for (const word of rest) if (/^(!|(-c)?alias\.[^=]*=!?)/.test(word.text)) all.push(this.script(word.text.replace(/^[^!=]*[!=]!?/, ""), depth + 1))
		const verdict = worst(all)
		// Another program runs it, so it isn't ours to allow.
		return verdict.rank === RANK.free ? NOTHING : verdict
	}

	get #limited() {
		return [...this.#reaches.values()].some(({ reach }) => reach !== "freely")
	}

	/** A tool among the words of another program, which may start it: `env gh …`, `xargs gh …`, `cp $(which gh) …`. */
	#within(words: Word[], more: boolean): Found {
		const found = words.map((word, index) => {
			const tool = word.fixed ? this.#tool(word.text.replace(/(?<=.)@[^/]*$/, ""), false) : undefined
			if (!tool) return NOTHING
			return this.#reach(tool, [...words.slice(index + 1), ...(more ? [{ text: "\0", fixed: false }] : [])])
		})
		const verdict = worst(found)
		return verdict.rank === RANK.free ? NOTHING : verdict
	}

	/** A limited tool that is named anywhere in a text. */
	#mention(text: string): Found {
		const found = [...this.#reaches].flatMap(([name, { tool, reach }]) => {
			if (reach === "freely") return []
			const named = new RegExp(`(^|[^\\w.-])${name.replace(/[.+*?^${}()|[\]\\]/g, "\\$&")}($|[^\\w-])`, "i").test(text)
			return named ? [{ rank: reach === "never" ? RANK.deny : RANK.ask, why: `This names \`${tool}\` in code that this app can't read. ${says(tool, reach)}` }] : []
		})
		return worst(found)
	}

	#tool(program: string, follow: boolean) {
		const named = this.#reaches.get(basename(program).toLowerCase())
		if (named || !follow) return named
		const real = this.real(program)
		return real === undefined ? undefined : this.#reaches.get(basename(real).toLowerCase())
	}

	#reach({ tool, reach }: { tool: string; reach: Reach }, words: Word[]): Found {
		if (reach === "freely") return { rank: RANK.free }
		if (reach === "never") return { rank: RANK.deny, why: says(tool, reach) }
		if (reach === "look_only" && looks(tool, words)) return { rank: RANK.free }
		return { rank: RANK.ask, why: says(tool, reach) }
	}
}

function worst(found: Found[]): Found {
	return found.reduce((a, b) => (b.rank > a.rank ? b : a), found[0] ?? NOTHING)
}

function says(tool: string, reach: Reach) {
	if (reach === "never") return `Agents may not use \`${tool}\` in this project. The user decides that on the page of the project's setup.`
	if (reach === "look_only") return `Agents may only look with \`${tool}\` without asking, and this isn't on the list of what only looks.`
	return `\`${tool}\` is always asked for in this project.`
}

/** Whether a tool that is given `words` only looks. */
export function looks(tool: string, words: Word[]): boolean {
	const about = KNOWN.find(({ name }) => name === tool)
	if (!about || words.length === 0) return false
	const last = words.at(-1)!
	if (about.help && last.fixed && last.text === "--help" && words.slice(0, -1).every((word) => word.fixed && !word.text.startsWith("-"))) return true
	const plain = withoutValues(words, about.values ?? [])
	return about.looks.some((look) => {
		const { words: start, without, only } = typeof look === "string" ? { words: look } : { without: undefined, only: undefined, ...look }
		const path = start.split(" ")
		if (!path.every((part, index) => plain[index]?.fixed && plain[index]!.text === part)) return false
		const rest = plain.slice(path.length)
		if (!without && !only) return true
		// What isn't known could be one of the options.
		if (!rest.every((word) => word.fixed)) return false
		return rest.every(({ text }) => !without?.some((option) => is(text, option)) && (!only || !text.startsWith("-") || only.some((option) => text === option || text.startsWith(`${option}=`))))
	})
}

/** Whether `word` gives `option`, also written together with others (`-at` for `-t`) or with its value. */
function is(word: string, option: string) {
	if (option.startsWith("--")) return word === option || word.startsWith(`${option}=`)
	return /^-[^-]/.test(word) && word.includes(option.slice(1))
}

function withoutValues(words: Word[], options: string[]): Word[] {
	const left: Word[] = []
	for (let index = 0; index < words.length; index++) {
		const { text, fixed } = words[index]!
		if (fixed && options.includes(text)) index++
		else if (!(fixed && options.some((option) => option.startsWith("--") && text.startsWith(`${option}=`)))) left.push(words[index]!)
	}
	return left
}
