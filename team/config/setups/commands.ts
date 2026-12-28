// The project's own commands: the recipes of its `justfile`, and those that are set on its page. They stand among the
// slash commands, and agents are told of them.

import { existsSync, readdirSync } from "node:fs"
import { join } from "node:path"
import { type Env, json, PLENTY, run } from "./run.ts"
import { Problem, type Setup } from "./setup.ts"

export interface ProjectCommand {
	/** After the slash. */
	name: string
	about: string
	/** What it runs in a shell. What stands behind the name goes to it as `"$@"`. */
	run: string
	from: "justfile" | "setup"
}

interface Recipe {
	name: string
	doc?: string | null
	private?: boolean
	/** `[private]` stands only here. */
	attributes?: unknown[]
	parameters?: { name: string; default: unknown; kind: string }[]
}

const LIMIT = 10_000

export async function commandsOf(folder: string, setup: Setup, env: Env): Promise<ProjectCommand[]> {
	const set = Object.entries(setup.commands).map(([name, { about, run }]): ProjectCommand => ({ name, about, run: `${run} "$@"`, from: "setup" }))
	const recipes = await recipesOf(folder, env)
	// A command that the user set wins over a recipe with its name.
	return [...set, ...recipes.filter((recipe) => !set.some(({ name }) => name === recipe.name))].sort((a, b) => a.name.localeCompare(b.name))
}

async function recipesOf(folder: string, env: Env): Promise<ProjectCommand[]> {
	const file = existsSync(folder) ? readdirSync(folder).find((name) => /^\.?justfile$/i.test(name)) : undefined
	const just = Bun.which("just", { PATH: env.PATH ?? "" })
	if (!file || !just) return []
	// Only reads the file: `--dump` runs nothing of it.
	const said = await run([just, "--justfile", join(folder, file), "--dump", "--dump-format", "json"], { cwd: folder, env, limit: LIMIT, most: PLENTY })
	if (said.exit !== 0) throw new Problem(`\`just\` can't read ${join(folder, file)}: ${said.errors.trim().slice(0, 500)}`)
	const dump = json<{ recipes?: Record<string, Recipe> }>(said)
	if (!dump?.recipes) throw new Problem(`What \`just\` says about ${join(folder, file)} can't be read, so its recipes aren't among the commands.`)
	return Object.values(dump.recipes)
		.filter((recipe) => !recipe.private && !recipe.attributes?.includes("private") && !recipe.name.startsWith("_"))
		.map(({ name, doc, parameters }) => {
			const wants = (parameters ?? []).map((one) => (one.kind === "star" ? `[${one.name}…]` : one.kind === "plus" ? `${one.name}…` : one.default === null ? one.name : `[${one.name}]`))
			return { name, about: [doc ?? `Runs \`just ${name}\``, ...(wants.length > 0 ? [`(${wants.join(" ")})`] : [])].join(" "), run: `just ${name} "$@"`, from: "justfile" }
		})
}

/** The words behind a slash command. Quotes keep some together, and nothing in them is run. */
export function wordsOf(text: string): string[] {
	const words: string[] = []
	for (const match of text.matchAll(/(?:"([^"]*)"|'([^']*)'|([^\s"']+))+/g))
		words.push([...match[0].matchAll(/"([^"]*)"|'([^']*)'|([^\s"']+)/g)].map((part) => part[1] ?? part[2] ?? part[3]).join(""))
	return words
}
