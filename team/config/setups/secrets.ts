// Reads secrets from Proton Pass, when a thread starts, and keeps them in memory only. Agents have a sign-in of their own
// there (https://protonpass.github.io/pass-cli/commands/agent/), so nothing here can use the user's. A value is never an
// argument of a program, because every user of the computer can read those.

import { mkdirSync } from "node:fs"
import { join } from "node:path"
import { type Env, hidden, run } from "./run.ts"
import { AGENTS_TOKEN, dataFolder, Problem } from "./setup.ts"

/** Holds the token that `pass-cli agent create` prints, in the surroundings of the server. No command of an agent gets it. */
export const TOKEN = "PROJECTILE_COMMITTING_PASS_TOKEN"
/** What Proton Pass writes into the log of the agent's reads. */
const REASON = "Projectile Committing starts a thread that needs it"
const LIMIT = 30_000

/** Where agents are signed in to Proton Pass, apart from the user. */
export const passFolder = () => join(dataFolder(), "proton-pass")

export class Secrets {
	readonly #known = new Map<string, Promise<string>>()
	readonly #values = new Set<string>()
	#signingIn: Promise<void> | undefined

	constructor(
		readonly env: () => Env = () => process.env,
		readonly folder = passFolder(),
		/** Where team/start.ts reads the token. */
		readonly kept: () => string = () => AGENTS_TOKEN,
	) {}

	/** The values, by the names of the variables. */
	async read(references: Record<string, string>): Promise<Record<string, string>> {
		const names = Object.keys(references)
		if (names.length === 0) return {}
		const values = await Promise.all(names.map((name) => this.#one(name, references[name]!)))
		return Object.fromEntries(names.map((name, index) => [name, values[index]!]))
	}

	/** Reads them again when they are needed next: a new thread begins, and they may have changed. */
	forget() {
		this.#known.clear()
	}

	/** Every value that was read, to hide it. */
	get values() {
		return [...this.#values]
	}

	#one(name: string, reference: string): Promise<string> {
		const known = this.#known.get(reference)
		if (known) return known
		const reading = this.#view(name, reference)
		this.#known.set(reference, reading)
		// One that couldn't be read is tried again the next time.
		reading.catch(() => this.#known.get(reference) === reading && this.#known.delete(reference))
		return reading
	}

	async #view(name: string, reference: string): Promise<string> {
		const signedIn = (this.#signingIn ??= this.#signIn())
		await signedIn.finally(() => (this.#signingIn = undefined))
		const read = await this.#pass(["item", "view", reference])
		if (read.exit !== 0) throw new Problem(`The secret for ${name} can't be read from ${reference}.${this.#said(read)}`)
		const value = read.out.replace(/\r?\n$/, "")
		if (value === "") throw new Problem(`The secret for ${name} at ${reference} is empty.`)
		this.#values.add(value)
		return value
	}

	async #signIn() {
		const program = Bun.which("pass-cli", { PATH: this.env().PATH ?? "" })
		if (!program) throw new Problem("Secrets are read with `pass-cli`, and that isn't installed.")
		mkdirSync(this.folder, { recursive: true, mode: 0o700 })
		if ((await this.#pass(["info"])).exit === 0) return
		const token = this.env()[TOKEN]?.replace(/^PROTON_PASS_PERSONAL_ACCESS_TOKEN=/, "")
		if (!token)
			throw new Problem(
				`Agents aren't signed in to Proton Pass. They need a token of their own, which \`pass-cli agent create\` makes for the vaults you pick, in the variable ${TOKEN} of the server. The team reads it at its start from ${this.kept()}.`,
			)
		this.#values.add(token)
		const login = await this.#pass(["login"], { PROTON_PASS_PERSONAL_ACCESS_TOKEN: token })
		if (login.exit !== 0) throw new Problem(`Proton Pass doesn't take the agents' token.${this.#said(login)}`)
	}

	#pass(words: string[], more: Env = {}) {
		const { [TOKEN]: _, ...env } = this.env()
		return run(["pass-cli", ...words], { cwd: this.folder, env: { ...env, ...own(this.folder), PROTON_PASS_AGENT_REASON: REASON, ...more }, limit: LIMIT })
	}

	/** What the program said about it. */
	#said({ errors, late }: { errors: string; late: boolean }) {
		if (late) return " It took too long."
		const said = hidden(errors, this.values).trim().slice(-500)
		return said && ` It says: ${said}`
	}
}

/** What makes `pass-cli` use the agents' sign-in and not the user's. */
export function own(folder = passFolder()): Env {
	return { PROTON_PASS_SESSION_DIR: folder, PROTON_PASS_PERSONAL_ACCESS_TOKEN: undefined }
}
