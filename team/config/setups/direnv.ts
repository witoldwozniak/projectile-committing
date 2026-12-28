// The variables of a folder's `.envrc`, as `direnv` gives them. It loads only files that the user allowed with
// `direnv allow`, and nothing here ever allows one.

import { existsSync, readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { type Env, json, PLENTY, run } from "./run.ts"
import { dataFolder, Problem } from "./setup.ts"

export type Envrc =
	/** There is none. */
	| { state: "none" }
	| { state: "loaded"; file: string; variables: Record<string, string | null> }
	/** The user hasn't allowed it, or not since it was changed. */
	| { state: "blocked"; file: string }
	/** `direnv` isn't installed. */
	| { state: "missing"; file: string }

const LIMIT = 60_000

export class Direnv {
	/** What was loaded for a file. `direnv` itself says when that is out of date, but counts in whole seconds. */
	readonly #loaded = new Map<string, { content: string; variables: Record<string, string | null> }>()

	async read(folder: string, env: Env): Promise<Envrc> {
		const file = find(folder)
		if (!file) return { state: "none" }
		if (!Bun.which("direnv", { PATH: env.PATH ?? "" })) return { state: "missing", file }
		const content = readFileSync(file, "utf8")
		const last = this.#loaded.get(file)
		const before = last?.content === content ? last.variables : {}
		const over = Object.fromEntries(Object.entries(before).map(([name, value]) => [name, value ?? undefined]))
		const said = await run(["direnv", "export", "json"], { cwd: dirname(file), env: { ...env, ...over, ...allowed(env) }, limit: LIMIT, most: PLENTY })
		if (/\.envrc is blocked/.test(said.errors)) {
			this.#loaded.delete(file)
			return { state: "blocked", file }
		}
		// What the file itself printed isn't repeated: it may hold one of its values.
		if (said.exit !== 0) {
			this.#loaded.delete(file)
			throw new Problem(`\`direnv\` can't load ${file}${said.late ? ": it took too long" : ""}. Run \`direnv reload\` in a terminal there to see why.`)
		}
		const changed = said.out.trim() === "" ? {} : json<Record<string, string | null>>(said)
		if (!changed) throw new Problem(`What \`direnv\` says about ${file} can't be read.`)
		const variables = { ...before, ...changed }
		this.#loaded.set(file, { content, variables })
		return { state: "loaded", file, variables }
	}
}

/** The server of the team keeps its data in a folder of its own (`XDG_DATA_HOME` in team/start.ts). What the user allows
 * in a terminal is in the usual one, so that is where `direnv` has to look. */
function allowed({ XDG_DATA_HOME: set }: Env): Env {
	return set?.startsWith(`${dataFolder()}/`) ? { XDG_DATA_HOME: undefined } : {}
}

function find(folder: string): string | undefined {
	for (let at = folder; ; at = dirname(at)) {
		const file = join(at, ".envrc")
		if (existsSync(file)) return file
		if (dirname(at) === at) return undefined
	}
}
