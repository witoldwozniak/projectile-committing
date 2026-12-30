// The variables of a folder's `.envrc`, as `direnv` gives them. It loads only files that the user allowed in the window with just
// this content (kept.ts). What `direnv` itself remembers isn't enough, because any program can write that.

import { existsSync, readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { type Env, json, PLENTY, run } from "./run.ts"
import { markOf } from "./kept.ts"
import { dataFolder, Problem } from "./setup.ts"

export type Envrc =
	/** There is none. */
	| { state: "none" }
	| { state: "loaded"; file: string; variables: Record<string, string | null> }
	/** The user hasn't allowed it in the window, or not since it was changed. */
	| { state: "blocked"; file: string }
	/** `direnv` isn't installed. */
	| { state: "missing"; file: string }

const LIMIT = 60_000

/** A longer file isn't shown in the window. */
const LONG = 20_000

/** What the user reads before they allow it, and the mark of just that. */
export function shown(file: string): { text?: string; mark?: string } {
	const content = readFileSync(file)
	const text = content.toString("utf8")
	return content.length > LONG || !Buffer.from(text).equals(content) ? {} : { text, mark: markOf(content) }
}

export class Direnv {
	/** What was loaded for a file. `direnv` itself says when that is out of date, but counts in whole seconds. */
	readonly #loaded = new Map<string, { content: string; variables: Record<string, string | null> }>()

	/** `allows`: whether the user allowed a file with this content. */
	constructor(readonly allows: (file: string, content: Buffer) => boolean) {}

	/** Tells `direnv` that the user allowed the file that holds in `folder`, if it is still the one that they saw. */
	async allow(folder: string, file: string, mark: string, env: Env) {
		if (find(folder) !== file || shown(file).mark !== mark) throw new Problem(`${file} was changed since it was shown, so it is NOT allowed. Read it again.`)
		if (!Bun.which("direnv", { PATH: env.PATH ?? "" })) throw new Problem("`direnv` isn't installed.")
		const said = await run(["direnv", "allow", file], { cwd: dirname(file), env: { ...env, ...allowed(env) }, limit: LIMIT })
		if (said.exit !== 0) throw new Problem(`\`direnv\` can't allow ${file}: ${said.errors.trim().slice(-300) || "it doesn't say why"}`)
	}

	async read(folder: string, env: Env): Promise<Envrc> {
		const file = find(folder)
		if (!file) return { state: "none" }
		if (!Bun.which("direnv", { PATH: env.PATH ?? "" })) return { state: "missing", file }
		const bytes = readFileSync(file)
		if (!this.allows(file, bytes)) {
			this.#loaded.delete(file)
			return { state: "blocked", file }
		}
		const content = bytes.toString("latin1")
		const last = this.#loaded.get(file)
		const before = last?.content === content ? last.variables : {}
		const over = Object.fromEntries(Object.entries(before).map(([name, value]) => [name, value ?? undefined]))
		const said = await run(["direnv", "export", "json"], { cwd: dirname(file), env: { ...env, ...over, ...allowed(env) }, limit: LIMIT, most: PLENTY })
		if (/\.envrc is blocked/.test(said.errors)) {
			this.#loaded.delete(file)
			return { state: "blocked", file }
		}
		if (!readFileSync(file).equals(bytes)) throw new Problem(`${file} was changed while it was read. The next command tries again.`)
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
