// How far agents may go with each tool. A command is taken apart, and what it does with a tool that has a limit is
// allowed, asked for or refused. This stops accidents and isn't a wall: a program that starts the tool by itself isn't
// seen here. What can't be closed is written on the page (crates/tools).

import { basename } from "node:path"
import known from "./known.json"
import { startsItself, WHY as ITSELF } from "./itself.ts"
import { HOLE, type Word } from "./read.ts"
import { Budget, TooLong, walk } from "./walk.ts"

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
	/** Variables that hold a token, or lead to a sign-in of the agents' own. With one, the tool ignores the user's. */
	token?: { variables: string[]; renew: string; source: string }
	signed_in?: { run: string[]; yes: Sign; no: Sign; source: string }
	/** What the user runs to sign in. */
	sign_in?: string
	/** Other names of a word in its commands, by the one that is used here. */
	same?: Record<string, string[]>
	/** Options in front of its commands that take the next word. */
	before?: string[]
	/** Options that stand between the words of a command and take the next word. */
	values?: string[]
	looks: Look[]
	/** What is asked for however far agents may go: it reaches outside the project and can't be taken back, or it changes
	 * what the tool may do. */
	always?: (string | { words: string; /** Unless the next word fits this. */ unless: string })[]
	/** The same in words, for the page. */
	always_says?: string
	/** Why it has to be called by its name alone, in a command that leaves its surroundings as they are. Then our own program stands in
	 * front of it (shims.ts). */
	by_name?: string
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

/** Known tools that start other programs. */
const START = new Set(["git", "direnv", "pass-cli", "chezmoi"])
/** Whether the words of a known tool are its own, and no command stands in them. */
export const keepsToItself = (name: string) => !START.has(name) && KNOWN.some((tool) => tool.name === name || tool.also?.includes(name))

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
	try {
		const found = parts.map((part) => judges.script(part))
		// Once more in one piece, so that nothing gets lost in how it was taken apart.
		if (whole !== undefined) found.push(judges.script(whole))
		if (opaque?.startsWith("dynamic") && judges.limited) found.push(judges.unclear())
		const { rank, why } = worst(found)
		return rank === NOTHING ? {} : { effect: rank === ASK ? "ask" : "deny", why }
	} catch (problem) {
		if (problem instanceof TooLong) return { effect: "ask", why: `${problem.message} Split it up, and it doesn't have to be asked for.` }
		throw problem
	}
}

/** What can give a program another `PATH` or other variables, or find it elsewhere, in the text of a command. */
const SURROUNDINGS = new RegExp(
	[
		String.raw`\bPATH\+?=|\$\{!|\bBASH_ENV\b`,
		String.raw`\benv\s+-(?!-help|-version)|--ignore-environment|\bexec\s+-|\bcommand\s+-\w*p|-(exec|ok)(dir)?\b`,
		String.raw`(^|[\s;&|({])(source|\.|unset|hash|alias)\s`,
		String.raw`\b(ba|z|k|mk|da|fi|c|tc)?sh\s([^;|&\n]*\s)?(-\w*l\w*|--login)\b`,
	].join("|"),
	"m",
)

/** The variables that say whose sign-in it is. In the one that is left out, an agent has to say why it reads an item
 * (https://protonpass.github.io/pass-cli/commands/agent/). */
const VARIABLES = /PROTON_PASS(?!_AGENT_REASON\b)/

class Judge {
	readonly #reaches = new Map<string, { tool: string; reach: Reach }>()
	readonly #budget = new Budget()

	constructor(
		tools: Map<string, Reach>,
		readonly real: (program: string) => string | undefined = () => undefined,
		/** All that the agent wrote, for what goes from one command into another. */
		readonly whole = "",
	) {
		for (const [tool, reach] of tools)
			for (const name of [tool, ...(KNOWN.find((one) => one.name === tool)?.also ?? [])]) this.#reaches.set(name.toLowerCase(), { tool, reach })
	}

	/** All words of all commands, without their quotes. */
	#plain = ""

	script(source: string): Found {
		const itself = (program: string) => {
			const found = this.#reaches.get(program)
			return found !== undefined && !START.has(found.tool)
		}
		const steps = walk(source, { itself, whole: this.whole, budget: this.#budget })
		this.#plain = steps.map((step) => (step.kind === "command" ? step.words.map(({ text }) => text).join(" ") : step.kind === "unclear" ? "" : step.text)).join("\n")
		return worst(
			steps.map((step) => {
				if (startsItself(step, this.real)) return { rank: DENY, why: ITSELF }
				if (step.kind === "unclear") return this.limited ? this.unclear() : FREE
				if (step.kind !== "command") return this.#mention(step.text)
				const [head, ...rest] = step.words
				const found = head!.sure ? this.#tool(head!.text, true) : undefined
				const own = found ? this.#reach(found, rest, head!.text, true) : FREE
				return step.speaks || step.names ? own : worst([own, this.#within(rest, step.more)])
			}),
		)
	}

	/** For a command that can't be read. */
	unclear(): Found {
		return { rank: ASK, why: "It isn't clear from the text which program this starts. Name the program plainly, without variables or `eval`, and it doesn't have to be asked for." }
	}

	/** Whether any tool here has a limit that the user or the app set. What always asks doesn't count: then every
	 * command that can't be read would have to be asked for. */
	get limited() {
		return [...this.#reaches.values()].some(({ reach }) => reach !== "freely")
	}

	/** A tool among the words of another program, which may start it: `env gh …`, `xargs gh …`, `cp $(which gh) …`. */
	#within(words: Word[], more: boolean): Found {
		const found = words.map((word, index) => {
			// A path can be a link to one. Following every word would take too long, and one without a path has the name of the tool.
			const tool = word.sure ? this.#tool(word.text.replace(/(?<=.)@[^/]*$/, ""), word.text.includes("/")) : undefined
			if (!tool) return FREE
			this.#budget.spend(words.length)
			return this.#reach(tool, [...words.slice(index + 1), ...(more ? [{ text: HOLE, fixed: false, sure: false }] : [])], word.text, false)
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

	/** `program` is how it is called, and `head` that it is the command itself, and not a word of another one. */
	#reach({ tool, reach }: { tool: string; reach: Reach }, words: Word[], program: string, head: boolean): Found {
		if (reach === "never") return { rank: DENY, why: says(tool, reach) }
		const { by_name } = KNOWN.find((one) => one.name === tool) ?? {}
		if (by_name) {
			// By its path, by a link to it, or without the variable it would go around the program in front.
			const text = `${this.whole}\n${this.#plain}`
			if (program === tool ? VARIABLES.test(text) : head || this.real(program) !== undefined) return { rank: DENY, why: by_name }
			// Here it may, and there are good reasons for a clean shell.
			if (SURROUNDINGS.test(text)) return { rank: ASK, why: `This also changes what surrounds \`${tool}\`, so it could run with your own sign-in and not with the agents'. ${by_name}` }
		}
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
	const plain = named(about, withoutValues(words, about.values ?? []))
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
	const plain = named(about, withoutValues(words, about.values ?? []))
	const maybe = (word: Word | undefined, part: string) => word !== undefined && (word.text === part || (!word.fixed && word.text.startsWith("\0")))
	return about.always.some((one) => {
		const { words: start, unless } = typeof one === "string" ? { words: one, unless: undefined } : one
		const [first, second] = start.split(" ")
		const spoken = plain.filter(({ text }) => !text.startsWith("-"))
		if (!maybe(spoken[0], first!)) return false
		if (second !== undefined && !maybe(spoken[1], second)) {
			// An option in between may take the next word, so it can stand further back.
			const at = plain.findIndex((word, index) => index > 0 && word.text === second)
			if (at < 0 || !plain.slice(0, at).some(({ text }) => text.startsWith("-"))) return false
		}
		if (unless === undefined) return true
		const rest = spoken.slice(second === undefined ? 1 : 2)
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

/** The words with the names that are used here: `gh pr ls` is `gh pr list`. */
function named({ same = {} }: Known, words: Word[]): Word[] {
	const other = (text: string) => Object.entries(same).find(([, others]) => others.includes(text))?.[0]
	let spoken = 0
	return words.map((word) => {
		if (word.text.startsWith("-") || ++spoken > 2) return word
		const name = other(word.text)
		return name === undefined ? word : { ...word, text: name }
	})
}

export function withoutValues(words: Word[], options: string[]): Word[] {
	const left: Word[] = []
	for (let index = 0; index < words.length; index++) {
		const { text, fixed } = words[index]!
		if (fixed && options.includes(text)) index++
		else if (!(fixed && options.some((option) => option.startsWith("--") && text.startsWith(`${option}=`)))) left.push(words[index]!)
	}
	return left
}
