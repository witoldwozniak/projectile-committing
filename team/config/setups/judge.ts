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
	/** What is asked for however far agents may go: it reaches outside the project and can't be taken back, or it changes
	 * what the tool may do. */
	always?: (string | { words: string; /** Unless the next word fits this. */ unless: string })[]
	/** The same in words, for the page. */
	always_says?: string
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

export interface Verdict {
	/** `undefined`: nothing here limits it. It is never a yes: where another rule or the thread's mode asks, that holds. */
	effect?: "ask" | "deny"
	why?: string
}

/** Programs whose words are only words: they never run them. */
const SPEAK = new Set("echo printf grep egrep fgrep rg ack ag man info whatis apropos which whereis type cat ls ll head tail wc less more test [ [[ case for select mkdir touch".split(" "))
/** Programs that take a word as a command to read. */
const SHELLS = new Set("sh bash zsh dash ksh mksh ash fish busybox eval source . su runuser ssh watch parallel script env flock trap nu pwsh".split(" "))
/** Known tools that start other programs. */
const START = new Set(["git", "direnv", "pass-cli", "chezmoi"])
/** Shells that read from what runs before them. */
const READERS = /^(ba|z|da|k|mk|a|fi)?sh$/
/** Programs that take code in another language. */
const CODE = /^(python|pypy|node|nodejs|bun|deno|perl|ruby|php|lua|luajit|awk|gawk|mawk|nawk|tclsh|osascript|Rscript)[\d.]*$/i
/** Programs that put more words behind the ones that stand there. */
const MORE = new Set(["xargs", "parallel", "find", "fd"])
/** Options whose next word is a command to read, in many programs. */
const RUNS = /^(-\w*[cexS]|--(exec|command|run|eval|split-string))$/
const DEPTH = 6

interface Found {
	/** The higher, the stricter. */
	rank: 0 | 1 | 2
	why?: string
}
const [NOTHING, ASK, DENY] = [0, 1, 2] as const
const FREE: Found = { rank: NOTHING }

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
	const judges = new Judge(tools, question.real, whole ?? parts.join("\n"))
	const found = parts.map((part) => judges.script(part, 0))
	// Once more in one piece, so that nothing gets lost in how it was taken apart.
	if (whole !== undefined) found.push(judges.script(whole, 0))
	if (opaque?.startsWith("dynamic") && judges.limited) found.push(judges.unclear())
	const { rank, why } = worst(found)
	return rank === NOTHING ? {} : { effect: rank === ASK ? "ask" : "deny", why }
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
		return { rank: ASK, why: "It isn't clear from the text which program this starts. Name the program plainly, without variables or `eval`, and it doesn't have to be asked for." }
	}

	#command(command: Simple, depth: number): Found {
		const { words, input } = command
		const [head, ...rest] = words
		if (!head) return FREE
		if (!head.fixed) return worst([this.limited ? this.unclear() : FREE, this.#within(rest, false)])
		const found = this.#tool(head.text, true)
		const own = found ? this.#reach(found, rest) : FREE
		if (found && !START.has(found.tool)) return own
		const name = basename(head.text).toLowerCase()
		if (SPEAK.has(name)) return FREE
		if (name === "command" && rest[0]?.fixed && /^-p?[vV]/.test(rest[0].text)) return FREE
		const all = [own, this.#within(rest, MORE.has(name))]
		const shell = [head, ...rest].some((word) => word.fixed && SHELLS.has(basename(word.text).toLowerCase()))
		for (const [index, word] of rest.entries()) {
			const before = rest[index - 1]
			const code = before?.fixed === true && RUNS.test(before.text)
			if (word.fixed && (shell || code)) all.push(/[\s;|&$`'"\\]/.test(word.text) ? this.script(word.text, depth + 1) : FREE)
			else if (word.fixed) all.push(this.script(/^--(?:exec|command|run|eval)=(.*)$/s.exec(word.text)?.[1] ?? "", depth + 1))
			else if (this.limited && (name === "eval" || (shell && code))) all.push(this.unclear())
		}
		if (shell) for (const text of input) all.push(text !== "\0" ? this.script(text, depth + 1) : this.limited ? this.unclear() : FREE)
		// A shell that is given nothing reads its commands from whatever runs before it.
		if (READERS.test(name) && input.length === 0 && this.limited && rest.every((word) => word.fixed && /^-(?!\w*c)|^\+/.test(word.text) && !/^--(version|help)$/.test(word.text))) all.push(this.unclear(), this.#mention(this.whole))
		if (name === "alias") for (const word of rest) all.push(this.script(word.text.replace(/^[^=]*=/, ""), depth + 1))
		if (CODE.test(name)) for (const text of [...rest.map((word) => word.text), ...input]) all.push(this.#mention(text))
		// Git runs what stands in some of its options and settings.
		if (name === "git") for (const word of rest) if (/^(!|(-c)?alias\.[^=]*=!?)/.test(word.text)) all.push(this.script(word.text.replace(/^[^!=]*[!=]!?/, ""), depth + 1))
		return worst(all)
	}

	/** Whether any tool here has a limit that the user or the app set. What always asks doesn't count: then every
	 * command that can't be read would have to be asked for. */
	get limited() {
		return [...this.#reaches.values()].some(({ reach }) => reach !== "freely")
	}

	/** A tool among the words of another program, which may start it: `env gh …`, `xargs gh …`, `cp $(which gh) …`. */
	#within(words: Word[], more: boolean): Found {
		const found = words.map((word, index) => {
			const tool = word.fixed ? this.#tool(word.text.replace(/(?<=.)@[^/]*$/, ""), false) : undefined
			if (!tool) return FREE
			return this.#reach(tool, [...words.slice(index + 1), ...(more ? [{ text: "\0", fixed: false }] : [])])
		})
		return worst(found)
	}

	/** A limited tool that is named anywhere in a text. */
	#mention(text: string): Found {
		const found = [...this.#reaches].flatMap(([name, { tool, reach }]) => {
			if (reach === "freely") return []
			const named = new RegExp(`(^|[^\\w.-])${name.replace(/[.+*?^${}()|[\]\\]/g, "\\$&")}($|[^\\w-])`, "i").test(text)
			return named ? [{ rank: reach === "never" ? DENY : ASK, why: `This names \`${tool}\` in code that this app can't read. ${says(tool, reach)}` }] : []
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
		if (reach === "never") return { rank: DENY, why: says(tool, reach) }
		if (reach === "freely") return always(tool, words) ? { rank: ASK, why: `This is always asked for, however far agents may go with \`${tool}\`.` } : FREE
		if (reach === "look_only" && looks(tool, words)) return FREE
		return { rank: ASK, why: says(tool, reach) }
	}
}

function worst(found: Found[]): Found {
	return found.reduce((a, b) => (b.rank > a.rank ? b : a), found[0] ?? FREE)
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

/** Whether it is one of the few things that are asked for even with a tool that is free. */
export function always(tool: string, words: Word[]): boolean {
	const about = KNOWN.find(({ name }) => name === tool)
	if (!about?.always || looks(tool, words)) return false
	const plain = withoutValues(words, about.values ?? [])
	const maybe = (word: Word | undefined, part: string) => word !== undefined && (word.text === part || (!word.fixed && word.text.startsWith("\0")))
	return about.always.some((one) => {
		const { words: start, unless } = typeof one === "string" ? { words: one, unless: undefined } : one
		const [first, second] = start.split(" ")
		const named = plain.filter(({ text }) => !text.startsWith("-"))
		if (!maybe(named[0], first!)) return false
		if (second !== undefined && !maybe(named[1], second)) {
			// An option in between may take the next word, so it can stand further back.
			const at = plain.findIndex((word, index) => index > 0 && word.text === second)
			if (at < 0 || !plain.slice(0, at).some(({ text }) => text.startsWith("-"))) return false
		}
		if (unless === undefined) return true
		const rest = named.slice(second === undefined ? 1 : 2)
		const fits = ({ text }: Word) => new RegExp(unless).test(text) && !text.includes("..")
		return rest.some((word) => word.text.startsWith("\0") || (ADDRESS.test(word.text) && !fits(word))) || !rest.some(fits)
	})
}

/** The addresses of GitHub's interface, as `gh api` takes them. */
const ADDRESS = /^(https?:|\/?(repos|repositories|orgs|organizations|users?|teams|gists|enterprises|graphql|apps?|installations?|notifications|applications|authorizations)\b)/

/** Whether `word` gives `option`, also written together with others (`-at` for `-t`) or with its value. */
function is(word: string, option: string) {
	// Some programs take the beginning of an option for all of it.
	const [name] = word.split("=")
	if (option.startsWith("--")) return name!.length > 2 && option.startsWith(name!)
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
