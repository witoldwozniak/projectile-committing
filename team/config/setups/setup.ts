// Reads what agents have to work with: setups.json, which only the window writes. The fields are explained in
// crates/types/src/setup.rs, and format/setups.json is an example. A file with a mistake in it is an error for everybody
// who asks, never an empty setup: then agents would have more rights than the user gave them.

import { readFileSync, statSync } from "node:fs"
import { homedir } from "node:os"
import { isAbsolute, join } from "node:path"
import type { Reach } from "./judge.ts"

export interface Setup {
	tools: Record<string, Reach>
	variables: Record<string, string>
	/** References to secrets, by the variable that gets the value. */
	secrets: Record<string, string>
	commands: Record<string, { about: string; run: string }>
	/** The general variables and secrets, and the general commands, that a project does without. */
	without_variables?: string[]
	without_commands?: string[]
	worktree_made?: string[]
	worktree_removed?: string[]
	servers: Record<string, boolean>
	skills: Record<string, boolean>
}

export interface Setups {
	/** Where the agents' own token for Proton Pass is. */
	agents_token: string
	general: Setup
	projects: Record<string, Setup>
}

/** Where that is when nobody says otherwise. `crates/types/src/setup.rs` has the same. */
export const AGENTS_TOKEN = "pass://Agents/projectile-committing-agents/token"

/** Something that the user has to know or do. It never holds a secret. */
export class Problem extends Error {}

/** Where the window keeps its files. */
export function configFolder() {
	const set = process.env.XDG_CONFIG_HOME
	return join(set && isAbsolute(set) ? set : join(homedir(), ".config"), "projectile-committing")
}

/** Where the programs keep theirs: the tracker's sign-in, and that of agents for Proton Pass. */
export const dataFolder = () => join(homedir(), ".local/share/projectile-committing")

const REACHES = ["freely", "look_only", "always_ask", "never"]
export const empty = (): Setup => ({ tools: {}, variables: {}, secrets: {}, commands: {}, servers: {}, skills: {} })

export class SetupFile {
	#read: { stamp: string; setups: Setups } | undefined

	constructor(readonly path = join(configFolder(), "setups.json")) {}

	/** What is in the file now. It is read again only when it changed. */
	setups(): Setups {
		const stat = statSync(this.path, { throwIfNoEntry: false })
		if (!stat) return { agents_token: AGENTS_TOKEN, general: empty(), projects: {} }
		const stamp = `${stat.ino} ${stat.mtimeMs} ${stat.size}`
		if (this.#read?.stamp !== stamp) this.#read = { stamp, setups: parse(readFileSync(this.path, "utf8"), this.path) }
		return this.#read.setups
	}

	of(home: string) {
		return holds(this.setups(), home)
	}
}

/** What holds in the project in the folder `home`, and what is its own. */
export function holds({ general: every, projects }: Setups, home: string): { all: Setup; own: Setup; general: Setup } {
	const own = Object.hasOwn(projects, home) ? projects[home]! : empty()
	const left = <T>(lines: Record<string, T>, without: string[] = []) => Object.fromEntries(Object.entries(lines).filter(([name]) => !without.includes(name)))
	const general: Setup = {
		...every,
		variables: left(every.variables, own.without_variables),
		secrets: left(every.secrets, own.without_variables),
		commands: left(every.commands, own.without_commands),
	}
	const variables = { ...general.variables, ...own.variables }
	const secrets = { ...general.secrets, ...own.secrets }
	// One variable has one source: the project's own, whichever kind it is.
	for (const name of Object.keys(own.secrets)) delete variables[name]
	for (const name of Object.keys(own.variables)) delete secrets[name]
	const all: Setup = {
		tools: { ...general.tools, ...own.tools },
		variables,
		secrets,
		commands: { ...general.commands, ...own.commands },
		servers: { ...general.servers, ...own.servers },
		skills: { ...general.skills, ...own.skills },
		worktree_made: own.worktree_made ?? general.worktree_made,
		worktree_removed: own.worktree_removed ?? general.worktree_removed,
	}
	return { all, own, general }
}

const mistake = (path: string, what: string) => new Problem(`${path} has a mistake in it: ${what}. Until it is put right, agents can't run commands.`)

export function parse(text: string, path: string): Setups {
	let root: unknown
	try {
		root = JSON.parse(text)
	} catch {
		// The parser's own words can repeat a part of the file.
		throw mistake(path, "it isn't JSON")
	}
	return understood(root, path)
}

/** `root` as a setup. `path` is where it stands. */
export function understood(root: unknown, path: string): Setups {
	const wrong = (what: string) => mistake(path, what)
	const map = (value: unknown, name: string): Record<string, unknown> => {
		if (value === undefined || value === null) return {}
		if (typeof value !== "object" || Array.isArray(value)) throw wrong(`\`${name}\` has to be an object`)
		return value as Record<string, unknown>
	}
	const each = <T>(value: unknown, name: string, fits: (line: unknown) => line is T, wanted: string) => {
		const lines = map(value, name)
		for (const [key, line] of Object.entries(lines)) if (!fits(line)) throw wrong(`\`${key}\` in \`${name}\` has to be ${wanted}`)
		return lines as Record<string, T>
	}
	const text_ = (value: unknown): value is string => typeof value === "string"
	const list = (value: unknown, name: string) => {
		if (value === undefined || value === null) return undefined
		if (!Array.isArray(value) || !value.every(text_)) throw wrong(`\`${name}\` has to be a list of texts`)
		return value
	}
	const setup = (value: unknown, name: string): Setup => {
		const from = map(value, name)
		const variables = each(from.variables, "variables", text_, "text")
		const secrets = each(from.secrets, "secrets", (line): line is string => text_(line) && isReference(line), "a reference: pass://vault/item/field")
		for (const key of [...Object.keys(variables), ...Object.keys(secrets)])
			if (!/^[A-Za-z_]\w*$/.test(key)) throw wrong("a variable's name has to be letters, digits and `_`")
		const flag = (line: unknown): line is boolean => typeof line === "boolean"
		return {
			tools: each(from.tools, "tools", (line): line is Reach => REACHES.includes(line as string), `one of ${REACHES.join(", ")}`),
			variables,
			secrets,
			commands: each(
				from.commands,
				"commands",
				(line): line is { about: string; run: string } => typeof line === "object" && line !== null && text_((line as any).about) && text_((line as any).run),
				"an object with `about` and `run`",
			),
			without_variables: list(from.without_variables, "without_variables"),
			without_commands: list(from.without_commands, "without_commands"),
			worktree_made: list(from.worktree_made, "worktree_made"),
			worktree_removed: list(from.worktree_removed, "worktree_removed"),
			servers: each(from.servers, "servers", flag, "true or false"),
			skills: each(from.skills, "skills", flag, "true or false"),
		}
	}
	const all = map(root, "the file")
	const projects = Object.entries(map(all.projects, "projects")).map(([home, own]) => [home, setup(own, home)] as const)
	const token = all.agents_token ?? AGENTS_TOKEN
	if (!text_(token) || !isReference(token)) throw wrong("`agents_token` has to be a reference: pass://vault/item/field")
	return { agents_token: token, general: setup(all.general, "general"), projects: Object.fromEntries(projects) }
}

export function isReference(text: string) {
	const path = text.startsWith("pass://") ? text.slice("pass://".length).split("/") : []
	return path.length === 3 && path.every((part) => part.length > 0)
}
