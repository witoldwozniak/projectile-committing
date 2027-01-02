// Reads what OpenCode's settings files deny, beside what OpenCode itself made of them. OpenCode leaves a file out that it
// can't read, such as one that is being saved, and takes in a changed one a moment later. In both cases a denial would be
// gone for a while. So the files are looked at before each action, and what each last said is kept, also over a restart.
//
// Which files count is what OpenCode does at e78283a2 (packages/core/src/config/discovery.ts, plugin/agent.ts).

import { readdirSync, readFileSync, statSync } from "node:fs"
import { homedir } from "node:os"
import { dirname, isAbsolute, join, relative, resolve } from "node:path"
import { type Asked, denied, type Rule } from "./denied.ts"
import { Paths } from "./guard.ts"
import { KNOWN, looks } from "./judge.ts"
import { type Allowed, allowed, around, type Where } from "./looking.ts"
import type { Word } from "./read.ts"
import reads from "./reads.json"
import { Budget, walk } from "./walk.ts"

/** What one file says about permissions. */
interface Said {
	/** For all agents. */
	all: Rule[]
	agents: Record<string, Rule[]>
	/** Where plugins are that it names by their folder. */
	plugins: string[]
}

export interface Memory {
	get(key: string): Promise<unknown>
	set(key: string, value: any): Promise<void>
	remove(key: string): Promise<void>
}

const NAMES = ["opencode.json", "opencode.jsonc"]
const FOLDERS = ["agent", "agents", "mode", "modes"]
/** What only looks, or asks the user. The rest waits while nobody knows what is denied. */
const HARMLESS = ["read", "glob", "grep", "list", "question", "skill", "canvas_look", "canvas_show"]
const READS = reads as Record<string, Allowed & { free?: boolean }>

interface Read {
	stamp: string
	/** `undefined`: it can't be read now. */
	said?: Said
}

export class Settings {
	readonly #read = new Map<string, Read>()
	/** The state of each file that is in the memory. */
	readonly #remembered = new Map<string, string>()

	constructor(
		readonly memory: Memory,
		readonly directory: string,
		readonly env: Record<string, string | undefined> = process.env,
	) {}

	/** The folder with the settings of the server. */
	get global() {
		if (this.env.OPENCODE_CONFIG_DIR) return this.env.OPENCODE_CONFIG_DIR
		const set = this.env.XDG_CONFIG_HOME
		return join(set && isAbsolute(set) ? set : join(this.env.HOME ?? homedir(), ".config"), "opencode")
	}

	/** Every folder with settings, and every file beside one, also those that aren't there. */
	places(): { folders: string[]; files: string[] } {
		const off = (value: string | undefined) => value !== undefined && ["1", "true"].includes(value.toLowerCase())
		const project = !off(this.env.OPENCODE_CONFIG_PROJECT_DISABLE ?? this.env.OPENCODE_DISABLE_PROJECT_CONFIG)
		const above: string[] = []
		if (project) for (let at = this.directory; ; at = dirname(at)) if ((above.push(at), dirname(at) === at)) break
		return {
			folders: ["/etc/opencode", this.global, ...above.map((folder) => join(folder, ".opencode"))],
			files: [...(this.env.OPENCODE_CONFIG ? [resolve(this.env.OPENCODE_CONFIG)] : []), ...above.flatMap((folder) => NAMES.map((name) => join(folder, name)))],
		}
	}

	/** Why the files deny it to `agent`, where OpenCode doesn't know it. `loaded` are the agent's rules as OpenCode has them. */
	async denied(agent: string, loaded: readonly Rule[], asked: Asked, command?: string, where?: Where): Promise<string | undefined> {
		const known = new Set(loaded.map(key))
		for (const file of this.#files()) {
			const now = this.#look(file)
			if (!now) continue
			const kept = now.said ? undefined : ((await this.memory.get(memoryOf(file))) as Said | undefined)
			const said = now.said ?? kept
			if (!said) {
				// A file about another agent says nothing about this one.
				if (file.endsWith(".md") && agentOf(file, this.places().folders) !== agent) continue
				if (HARMLESS.includes(asked.action) || (asked.action === "shell" && command !== undefined && onlyReads(command, where))) continue
				return `${file} can't be read, so nobody knows what it denies. Until it can, only what looks and changes nothing is allowed. Tell the user.`
			}
			const rules = [...said.all, ...(said.agents[agent] ?? [])]
			// What OpenCode has already, it judged itself, with what stands behind it in other files.
			if (now.said && rules.every((rule) => rule.effect !== "deny" || known.has(key(rule)))) continue
			const why = denied(rules, asked)
			if (why) return now.said ? why : `${file} can't be read now, so what it said last holds. ${why}`
		}
		return undefined
	}

	/** For the user: each file that can't be read now, and what holds until it can. */
	async problems(): Promise<string[]> {
		const said: string[] = []
		for (const file of this.#files()) {
			const now = this.#look(file)
			if (!now || now.said) continue
			const kept = (await this.memory.get(memoryOf(file))) !== undefined
			const agent = file.endsWith(".md") ? "its agent" : "agents"
			said.push(`${file} can't be read: it is empty, not finished or has a mistake in it. ${kept ? "What it denied last still holds, and nothing else in it does." : `Nobody knows what it denies, so ${agent} may only look.`} Put it right, and this goes away.`)
		}
		return said
	}

	/** Remembers what the files say now. */
	async remember() {
		for (const file of this.#files()) {
			const now = this.#look(file)
			if (!now?.said || this.#remembered.get(file) === now.stamp) continue
			await this.memory.set(memoryOf(file), now.said)
			this.#remembered.set(file, now.stamp)
		}
	}

	/** Every file and folder that says what agents may do: the settings, and the plugins that they name. */
	own(): string[] {
		const { folders, files } = this.places()
		const plugins = this.#files().flatMap((file) => this.#look(file)?.said?.plugins ?? [])
		return [...folders, ...files, ...plugins, import.meta.dir]
	}

	isOne(path: string) {
		return new Paths(this.own(), this.env.HOME ?? homedir()).has(path, false)
	}

	#files(): string[] {
		const { folders, files } = this.places()
		const inside = folders.flatMap((folder) => [...NAMES.map((name) => join(folder, name)), ...FOLDERS.flatMap((name) => markdown(join(folder, name)))])
		return [...inside, ...files]
	}

	#look(file: string): Read | undefined {
		const stat = statSync(file, { throwIfNoEntry: false })
		if (!stat?.isFile()) return void this.#read.delete(file)
		const stamp = `${stat.ino} ${stat.mtimeMs} ${stat.ctimeMs} ${stat.size}`
		const before = this.#read.get(file)
		if (before?.stamp === stamp) return before
		const now: Read = { stamp, said: read(file, this.places().folders, this.env.HOME ?? homedir()) }
		this.#read.set(file, now)
		return now
	}
}

const memoryOf = (file: string) => `settings:${file}`
const key = ({ action, resource, effect }: Rule) => JSON.stringify([action, resource, effect])

function markdown(folder: string): string[] {
	try {
		return readdirSync(folder, { recursive: true, encoding: "utf8" }).filter((name) => name.endsWith(".md")).map((name) => join(folder, name))
	} catch (problem) {
		if (["ENOENT", "ENOTDIR"].includes((problem as NodeJS.ErrnoException).code ?? "")) return []
		throw problem
	}
}

/** The name of the agent that a Markdown file is about, when the file doesn't say another. */
function agentOf(file: string, folders: string[]) {
	const folder = folders.find((folder) => !relative(folder, file).startsWith(".."))
	return relative(folder ?? dirname(file), file).replace(/^(agent|agents|mode|modes)\//, "").replace(/\.md$/, "")
}

function read(file: string, folders: string[], home: string): Said | undefined {
	try {
		const text = readFileSync(file, "utf8")
		if (file.endsWith(".md")) {
			const about = heading(text)
			if (!about) return undefined
			const name = typeof about.name === "string" ? about.name : agentOf(file, folders)
			return { all: [], agents: { [name]: rulesIn(about, home) }, plugins: [] }
		}
		const root = JSON.parse(strict(text)) as Record<string, unknown>
		if (!record(root)) return undefined
		const agents: Record<string, Rule[]> = {}
		for (const group of [root.mode, root.agent, root.agents])
			if (record(group)) for (const [name, agent] of Object.entries(group)) if (record(agent)) (agents[name] ??= []).push(...rulesIn(agent, home))
		const named = (Array.isArray(root.plugins) ? root.plugins : []).map((one) => (record(one) ? one.package : one))
		const plugins = named.filter((one): one is string => typeof one === "string" && /^(\.|\/|~\/)/.test(one)).map((one) => resolve(dirname(file), one.replace(/^~(?=\/)/, () => home)))
		return { all: rulesIn(root, home), agents, plugins }
	} catch {
		// Whatever is wrong with it, OpenCode leaves it out too.
		return undefined
	}
}

/** JSON out of JSON with comments and commas at the end, which is what OpenCode takes. Everything else stays in it, so that
 * `JSON.parse` refuses what OpenCode refuses: Bun's own reader for this forgives more. */
export function strict(text: string): string {
	const pieces = text.replace(/^\uFEFF/, "").match(/"(?:\\.|[^"\\])*"|\/\/[^\n\r]*|\/\*[\s\S]*?\*\/|[\s\S]/g) ?? []
	const left = pieces.map((piece) => (/^\/[/*]/.test(piece) ? " " : piece))
	const behind = (index: number) => {
		while (left[++index]?.trim() === "");
		return left[index]
	}
	return left.filter((piece, index) => piece !== "," || !["}", "]"].includes(behind(index) ?? "")).join("")
}

/** The part between the two `---` of a Markdown file. */
function heading(text: string): Record<string, unknown> | undefined {
	if (text.trim() === "") return undefined
	const found = /^---\r?\n([\s\S]*?)\r?\n---(\r?\n|$)/.exec(text)
	// Without one it is all instructions. One that isn't closed is a file that isn't finished.
	if (!found) return text.startsWith("---") ? undefined : {}
	const parse = (yaml: string) => {
		const value = Bun.YAML.parse(yaml) as unknown
		return record(value) ? value : value === null ? {} : undefined
	}
	try {
		return parse(found[1]!)
	} catch {
		// OpenCode forgives a colon in a description, so only what is about permissions has to be right.
		const lines = found[1]!.split(/\r?\n/)
		const blocks = lines.reduce<string[][]>((all, line) => (/^[A-Za-z_]/.test(line) || all.length === 0 ? [...all, [line]] : [...all.slice(0, -1), [...all.at(-1)!, line]]), [])
		return parse(blocks.filter(([first]) => /^(permissions?|name|tools):/.test(first!)).flat().join("\n") || "{}")
	}
}

const record = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value)
const EFFECTS = ["allow", "ask", "deny"]
/** The names that actions had in OpenCode's older settings. */
const OLD: Record<string, string> = { bash: "shell", write: "edit", patch: "edit", apply_patch: "edit", multiedit: "edit", task: "subagent" }

/** The rules in one place of the settings, in the form that OpenCode has now and in the one before. */
function rulesIn(from: Record<string, unknown>, home: string): Rule[] {
	const { permission, permissions, tools } = from
	if (permissions !== undefined && !Array.isArray(permissions)) throw new Error("permissions has to be a list")
	const old = typeof permission === "string" ? [["*", permission] as const] : record(permission) ? Object.entries(permission) : []
	const older = old.flatMap(([action, value]) => (record(value) ? Object.entries(value) : [["*", value] as const]).map(([resource, effect]) => ({ action: OLD[action] ?? action, resource, effect })))
	const switched = record(tools) ? Object.entries(tools).map(([action, on]) => ({ action: OLD[action] ?? action, resource: "*", effect: on === false ? "deny" : "allow" })) : []
	const rules = [...switched, ...older, ...((permissions ?? []) as unknown[])].filter((rule): rule is Rule => record(rule) && typeof rule.action === "string" && typeof rule.resource === "string" && EFFECTS.includes(rule.effect as string))
	return rules.map(({ action, resource, effect }) => ({ action, effect, resource: ["external_directory", "read", "edit"].includes(action) ? resource.replace(/^(~|\$HOME)(?=\/|$)/, () => home) : resource }))
}

/** Whether a command only looks, for the time in which nobody knows what is denied. Without `where`, nothing that depends on the folder
 * counts as looking, such as Git. */
export function onlyReads(command: string, where?: Where) {
	const steps = walk(command, { itself: () => false, whole: command, budget: new Budget() })
	const surroundings = around(command, steps, where)
	// What a variable or another command says would be worked out in some places, and that can run a command.
	if (!surroundings.plain || WORKS_OUT.test(command)) return false
	return steps.every((step) => {
		if (step.kind !== "command" || step.writes) return false
		const [head, ...rest] = step.words
		// Only a variable of the script's own.
		if (!head) return true
		if (!head.fixed || step.sets.length > 0) return false
		if (Object.hasOwn(READS, head.text)) return only(head.text, rest)
		return KNOWN.some(({ name }) => name === head.text) && looks(head.text, rest, surroundings, where)
	})
}

/** Arithmetic with more than numbers, and what stands behind the name in `${name[…]}`, `${name:…}` or `${!name}`. */
const WORKS_OUT = /\(\((?![\d\s+*/%<>()-]*\)\))|\$\[|\$\{([^\w}]|\w+(\[|@|=|:[^+?-]))/
/** The shell works out some words of these by itself, and would run a command that stands in one. */
const WORKED_OUT = /[[`]|\$\(/

function only(program: string, words: Word[]) {
	const { free, ...allows } = READS[program]!
	if (program === "printf") {
		const [format, ...rest] = words
		if (!format?.fixed || format.text.startsWith("-") || [format, ...rest].some(({ text }) => WORKED_OUT.test(text))) return false
		// The others make a number of what they are given.
		return !/%(?![%sbq]|-?\d*(\.\d+)?[sbq])/.test(format.text.replaceAll("%%", "")) || rest.every(({ text, fixed }) => fixed && /^[\w.+-]*$/.test(text))
	}
	if (program === "[" || program === "test") if (words.some(({ text }) => WORKED_OUT.test(text))) return false
	return free || allowed(words, allows)
}
