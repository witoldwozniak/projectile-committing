// Reads secrets from Proton Pass, when a thread starts, and keeps them in memory only. Agents have a sign-in of their own
// there (https://protonpass.github.io/pass-cli/commands/agent/), and a project's secrets are read with nothing else. A value is
// never an argument of a program, because every user of the computer can read those.
//
// The user's own sign-in is used for two things that only it can tell, and only to look: the agents' token at the place where the
// user saved it, as team/start.ts does, and the day on which that token ends.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs"
import { homedir } from "node:os"
import { dirname, join } from "node:path"
import { type Env, hidden, run } from "./run.ts"
import { AGENTS_TOKEN, dataFolder, Problem } from "./setup.ts"

/** Holds the token that `pass-cli agent create` prints, in the surroundings of the server. No command of an agent gets it. */
export const TOKEN = "PROJECTILE_COMMITTING_PASS_TOKEN"
/** What Proton Pass writes into the log of the agent's reads. */
const REASON = "Projectile Committing starts a thread that needs it"
const LIMIT = 30_000

/** Where agents are signed in to Proton Pass, apart from the user. */
export const passFolder = () => join(dataFolder(), "proton-pass")

/** Where the user finds out what to do. */
const PAGE = 'The page "What agents have to work with" of this project says under "Secrets" what to do.'
const DAY_MS = 24 * 60 * 60 * 1000
/** So long before the agents' token ends the user hears of it. */
const SOON_DAYS = 7

/** The agents' token, and until when it counts: one for all folders of the server. */
export interface Token {
	/** The newest one that was read since the server started. */
	value?: string
	/** Every one that was read, to hide them. */
	all: Set<string>
	/** The day on which the user's sign-in was last asked for the end. */
	asked?: string
}
const SHARED: Token = { all: new Set() }

/** How it is with the agents' sign-in, for the page. */
export interface SignIn {
	state: "works" | "no_program" | "missing" | "refused" | "ended"
	/** Such as "2027-03-29". Nothing when it isn't known. */
	ends?: string
	why?: string
}

class NoSignIn extends Problem {
	constructor(
		readonly state: Exclude<SignIn["state"], "works">,
		why: string,
	) {
		super(why)
	}
}

const today = () => new Date().toISOString().slice(0, 10)

export class Secrets {
	readonly #known = new Map<string, Promise<string>>()
	readonly #values = new Set<string>()
	#signingIn: Promise<void> | undefined

	constructor(
		readonly env: () => Env = () => process.env,
		readonly folder = passFolder(),
		/** Where team/start.ts reads the token. */
		readonly kept: () => string = () => AGENTS_TOKEN,
		readonly token = SHARED,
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
		this.#mayLook = true
	}

	/** The user may have saved a token since the last look. It is looked for once in each new thread, and when they click. */
	#mayLook = true

	/** How it is with the agents' sign-in. */
	async signIn(): Promise<SignIn> {
		try {
			await this.#signedIn()
			await this.#learning
			const ends = this.#ends()
			return { state: "works", ...(ends && { ends }) }
		} catch (problem) {
			if (!(problem instanceof NoSignIn)) throw problem
			const ends = this.#ends()
			return { state: problem.state, why: problem.message, ...(ends && { ends }) }
		}
	}

	/** The user says that they saved a token. Takes the one that is there now, whatever was used before. */
	async check(): Promise<SignIn> {
		await this.#signingIn?.catch(() => {})
		this.#program()
		const { token, why } = await this.#saved()
		if (!token) throw new Problem(why!)
		if (token !== this.#current()) await this.#pass(["logout"])
		this.token.value = token
		this.token.asked = undefined
		this.forget()
		this.#mayLook = false
		return this.signIn()
	}

	/** The day on which the token ends, when that is soon. */
	endsSoon(): string | undefined {
		const ends = this.#ends()
		const left = ends === undefined ? Infinity : (Date.parse(ends) - Date.parse(today())) / DAY_MS
		return left >= 0 && left <= SOON_DAYS ? ends : undefined
	}

	/** Every value that was read, to hide it. */
	get values() {
		return [...this.#values, ...this.token.all]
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
		await this.#signedIn().catch((problem) => {
			throw problem instanceof Problem ? new Problem(`${stops(name)} ${problem.message} ${PAGE}`) : problem
		})
		const read = await this.#pass(["item", "view", reference])
		if (read.exit !== 0) throw new Problem(`${stops(name)} Look whether ${reference} is there, and whether the agents' token opens that vault. ${PAGE}${this.#said(read)}`)
		const value = read.out.replace(/\r?\n$/, "")
		if (value === "") throw new Problem(`${stops(name)} ${reference} is empty.`)
		this.#values.add(value)
		return value
	}

	#signedIn() {
		const signedIn = (this.#signingIn ??= this.#signIn())
		return signedIn.finally(() => (this.#signingIn = undefined))
	}

	#program() {
		if (!Bun.which("pass-cli", { PATH: this.env().PATH ?? "" })) throw new NoSignIn("no_program", "Secrets are read with `pass-cli`, and that isn't installed.")
		mkdirSync(this.folder, { recursive: true, mode: 0o700 })
	}

	#current() {
		return this.token.value ?? bare(this.env()[TOKEN])
	}

	async #signIn() {
		this.#program()
		if ((await this.#pass(["info"])).exit === 0) return this.#learns()
		const token = this.#current()
		const refused = token === undefined ? undefined : await this.#login(token)
		if (token !== undefined && refused === undefined) return this.#learns()
		if (this.#mayLook) {
			this.#mayLook = false
			const { token: saved } = await this.#saved()
			if (saved && saved !== token && (await this.#login(saved)) === undefined) {
				this.token.value = saved
				return this.#learns()
			}
		}
		if (refused === undefined) throw new NoSignIn("missing", `Agents aren't signed in to Proton Pass, because their token isn't at ${this.kept()}.`)
		const ends = this.#ends()
		if (ends !== undefined && ends <= today()) throw new NoSignIn("ended", `The agents' token for Proton Pass ended on ${ends}.`)
		throw new NoSignIn("refused", `Proton Pass doesn't take the agents' token.${ends === undefined ? " It may have ended: each counts only for the time that it was made for." : ""}${refused}`)
	}

	/** Why it isn't taken. */
	async #login(token: string): Promise<string | undefined> {
		this.token.all.add(token)
		const login = await this.#pass(["login"], { PROTON_PASS_PERSONAL_ACCESS_TOKEN: token })
		return login.exit === 0 ? undefined : this.#said(login)
	}

	// What only the user's sign-in can tell

	/** The token that the user saved. What else is there is never shown. */
	async #saved(): Promise<{ token?: string; why?: string }> {
		const place = this.kept()
		const read = await this.#asUser(["item", "view", place])
		if (read.exit !== 0) return { why: `Your own sign-in at Proton Pass can't read ${place}.${this.#said(read)}` }
		const token = bare(read.out.trim())
		if (!token || !/^pst_\S+$/.test(token)) return { why: `${place} doesn't hold a token of \`pass-cli agent create\`. It begins with pst_ or with PROTON_PASS_PERSONAL_ACCESS_TOKEN=.` }
		this.token.all.add(token)
		return { token }
	}

	#learning: Promise<void> | undefined

	/** No secret waits for it: the user's sign-in may take its time, or ask them something. */
	#learns() {
		this.#learning = this.#learn().catch((problem) => console.error("setups: the end of the agents' token isn't known:", problem instanceof Error ? problem.message : problem))
	}

	/** Asks once a day until when the token counts. Nothing depends on it, so what goes wrong here leaves the day unknown. */
	async #learn() {
		if (this.token.asked === today()) return
		this.token.asked = today()
		const name = /Personal Access Token: *(.+)/i.exec((await this.#pass(["info"])).out)?.[1]?.trim()
		if (!name) return this.#keepEnd(undefined)
		const { out } = await this.#asUser(["agent", "list", "--output", "human"])
		const days = out.split("\n").flatMap((line) => {
			const [, one, ends] = /^\s*- \[[^\]]*\]: (.+) \(expires: (\d{4}-\d\d-\d\d)\b[^)]*\)\s*$/.exec(line) ?? []
			return one === name ? [ends!] : []
		})
		// Two with the same name can't be told apart, so the first that ends counts.
		this.#keepEnd(days.sort()[0])
	}

	get #endFile() {
		return join(dirname(this.folder), "proton-pass-ends")
	}

	/** Kept over a restart: when the token has ended, nobody can ask for its name any more. */
	#keepEnd(ends: string | undefined) {
		writeFileSync(this.#endFile, ends ?? "", { mode: 0o600 })
	}

	#ends(): string | undefined {
		try {
			return /^\d{4}-\d\d-\d\d$/.exec(readFileSync(this.#endFile, "utf8"))?.[0]
		} catch (problem) {
			if ((problem as NodeJS.ErrnoException).code === "ENOENT") return undefined
			throw problem
		}
	}

	#asUser(words: string[]) {
		const { [TOKEN]: _, ...env } = this.env()
		return run(["pass-cli", ...words], { cwd: homedir(), env: { ...env, PROTON_PASS_SESSION_DIR: undefined, PROTON_PASS_PERSONAL_ACCESS_TOKEN: undefined }, limit: LIMIT })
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

/** As `pass-cli agent create` prints it, it can have the name of its variable in front. */
const bare = (token: string | undefined) => token?.replace(/^PROTON_PASS_PERSONAL_ACCESS_TOKEN=/, "") || undefined

const stops = (name: string) => `No command of an agent runs in this project now, because the secret for ${name} can't be read.`

/** What makes `pass-cli` use the agents' sign-in and not the user's. */
export function own(folder = passFolder()): Env {
	return { PROTON_PASS_SESSION_DIR: folder, PROTON_PASS_PERSONAL_ACCESS_TOKEN: undefined }
}
