// Reads secrets from Proton Pass, when a thread starts, and keeps them in memory only. Agents have a sign-in of their own
// there (https://protonpass.github.io/pass-cli/commands/agent/), and a project's secrets are read with nothing else. A value is
// never an argument of a program, because every user of the computer can read those.
//
// The user's own sign-in is used at two moments only: at the start of the app (team/start.ts), and when the user clicks "Check" on
// the page (`check`). Never by itself, and never because an agent did something. Then it only looks, at what nothing else can tell:
// the agents' token at the place where the user saved it, and the days on which the tokens of agents end.

import { createHash } from "node:crypto"
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { homedir } from "node:os"
import { dirname, join } from "node:path"
import { clearTrials, KEY_IN_FOLDER, OPENS, readOpens, trialFolder } from "./opens.ts"
import { shared, TOKEN } from "./ours.ts"
import { type Env, hidden, run } from "./run.ts"
import { AGENTS_TOKEN, dataFolder, Problem } from "./setup.ts"
import { tokens } from "./tokens.ts"

/** What Proton Pass writes into the log of the agent's reads. */
const REASON = "Projectile Committing starts a thread that needs it"
const LIMIT = 30_000

/** Where agents are signed in to Proton Pass, apart from the user. */
export const passFolder = () => join(dataFolder(), "proton-pass")

/** Where the user finds out what to do. */
const PAGE = 'The page "Environment" of this project says under "Secrets" what to do.'
const DAY_MS = 24 * 60 * 60 * 1000
/** So long before the agents' token ends the user hears of it. */
const SOON_DAYS = 7

/** The agents' token, and until when it counts: one for all folders of the server. */
export interface Token {
	/** The newest one that was read since the server started. */
	value?: string
	/** Every one that was read, to hide them. */
	all: Set<string>
	/** What `pass-cli agent list` said at the start of the app, or at the user's last click. */
	agents?: string
	/** Whether the day was looked up in that. */
	learned?: boolean
	/** The sign-in is changed to another token just now, and how often it was. */
	changing?: Promise<void>
	changes?: number
}
const SHARED = shared<Token>("pass", () => ({ all: new Set() }))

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
	}

	/** How it is with the agents' sign-in. */
	async signIn(): Promise<SignIn> {
		try {
			await this.#signedIn()
			const ends = this.#ends()
			return { state: "works", ...(ends && { ends }) }
		} catch (problem) {
			if (!(problem instanceof NoSignIn)) throw problem
			const ends = this.#ends()
			return { state: problem.state, why: problem.message, ...(ends && { ends }) }
		}
	}

	/** Takes what team/start.ts read with the user's own sign-in. It is kept in memory only, for all folders of the server. */
	take(token: string, agents: string | undefined) {
		const value = bare(token)
		if (!value) throw new Problem("The agents' sign-in for Proton Pass is empty.")
		this.token.value = value
		this.token.all.add(value)
		this.token.agents = agents
		this.token.learned = false
		this.forget()
	}

	/** The user clicked: they saved a token. Takes the one that is there now, whatever was used before. Nothing else may call this,
	 * because it uses their own sign-in. */
	async check(): Promise<SignIn> {
		await this.#signingIn?.catch(() => {})
		this.#program()
		const { token, why } = await this.#saved()
		if (!token) throw new Problem(why!)
		// The one before may still work, and commands of other threads use it.
		const works = (await this.signIn()).state === "works"
		if (token !== this.#current() || !works) {
			const refused = await this.#tried(token)
			if (refused !== undefined) throw new Problem(`Proton Pass doesn't take the sign-in at ${this.kept()}.${refused}${works ? " The one before is still used." : ""}`)
			await this.#change(token)
		}
		this.token.agents = (await this.#asUser(["agent", "list", "--output", "human"])).out
		this.token.learned = false
		this.forget()
		return this.signIn()
	}

	/** Why Proton Pass doesn't take a token. It is tried in a folder of its own, which is gone afterwards. */
	async #tried(token: string): Promise<string | undefined> {
		const folder = trialFolder(dirname(this.folder))
		try {
			const refused = await this.#login(token, folder, KEY_IN_FOLDER)
			if (refused === undefined) await this.#pass(["logout"], KEY_IN_FOLDER, folder)
			return refused
		} finally {
			rmSync(folder, { recursive: true, force: true })
		}
	}

	/** Signs in with a token that is good. Whoever reads a secret meanwhile waits for it. */
	async #change(token: string) {
		await this.token.changing
		const change = async () => {
			this.token.value = token
			await this.#pass(["logout"])
			await this.#login(token)
		}
		this.token.changing = change().finally(() => {
			this.token.changing = undefined
			this.token.changes = (this.token.changes ?? 0) + 1
		})
		await this.token.changing
	}

	/** The day on which the token ends, when that is soon. */
	endsSoon(): string | undefined {
		const ends = this.#ends()
		const left = ends === undefined ? Infinity : (Date.parse(ends) - Date.parse(today())) / DAY_MS
		return left >= 0 && left <= SOON_DAYS ? ends : undefined
	}

	/** What is known about the sign-in without asking Proton Pass. `opens` are the items, each as `pass://vault/item`, when it was
	 * made on the page "Set up". */
	get told(): { token: boolean; ends: string | null; opens: string[] | null } {
		const token = this.#current()
		const opens = readOpens(join(dirname(this.folder), OPENS))
		const isAbout = opens !== undefined && opens.mark === (token === undefined ? "none" : this.#mark())
		return { token: token !== undefined, ends: this.#ends() ?? null, opens: isAbout || opens?.mark === "none" ? opens!.items : null }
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
		const changes = this.token.changes
		let read = await this.#pass(["item", "view", reference])
		if (read.exit !== 0 && (this.token.changing || changes !== this.token.changes)) {
			// It fell into the moment between two sign-ins.
			await this.#signedIn()
			read = await this.#pass(["item", "view", reference])
		}
		if (read.exit !== 0) throw new Problem(`${stops(name)} Look whether ${reference} is there, and whether the agents' sign-in opens that vault. ${PAGE}${this.#said(read)}`)
		const value = read.out.replace(/\r?\n$/, "")
		if (value === "") throw new Problem(`${stops(name)} ${reference} is empty.`)
		this.#values.add(value)
		return value
	}

	async #signedIn() {
		await this.token.changing
		const signedIn = (this.#signingIn ??= this.#signIn())
		return signedIn.finally(() => (this.#signingIn = undefined))
	}

	#program() {
		if (!Bun.which("pass-cli", { PATH: this.env().PATH ?? "" })) throw new NoSignIn("no_program", "Secrets are read with `pass-cli`, and that isn't installed.")
		mkdirSync(this.folder, { recursive: true, mode: 0o700 })
		clearTrials(dirname(this.folder))
	}

	#current() {
		return this.token.value ?? bare(this.env()[TOKEN])
	}

	async #signIn(): Promise<void> {
		this.#program()
		if ((await this.#pass(["info"])).exit === 0) return this.#learn()
		const token = this.#current()
		const refused = token === undefined ? undefined : await this.#login(token)
		if (token !== undefined && refused === undefined) return this.#learn()
		// The user has just checked another one.
		if (token !== this.#current()) return this.#signIn()
		if (refused === undefined && tokens().expected("pass")) throw new NoSignIn("missing", "Proton Pass hasn't given the agents' sign-in yet. It may be locked, or you are signed out there: unlock it or sign in, then press \"Try again\" in the line on top of the window.")
		if (refused === undefined) throw new NoSignIn("missing", `Agents aren't signed in to Proton Pass. The app found no sign-in for them at ${this.kept()} when it started, or when you last pressed "Check".`)
		const ends = this.#ends()
		if (ends !== undefined && ends < today()) throw new NoSignIn("ended", `The agents' sign-in at Proton Pass ended on ${ends}.`)
		const perhaps = ends === undefined ? " It may have ended: each counts only for the time that it was made for." : ends === today() ? " Today is its last day, so it may have ended." : ""
		throw new NoSignIn("refused", `Proton Pass doesn't take the agents' sign-in.${perhaps}${refused}`)
	}

	/** Why it isn't taken. */
	async #login(token: string, folder = this.folder, more: Env = {}): Promise<string | undefined> {
		this.token.all.add(token)
		const login = await this.#pass(["login"], { ...more, PROTON_PASS_PERSONAL_ACCESS_TOKEN: token }, folder)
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

	/** Finds the day on which the token ends, in what was listed at the start or at the click. */
	async #learn() {
		const listed = this.token.agents
		if (this.token.learned || !listed) return
		this.token.learned = true
		const name = /Personal Access Token: *(.+)/i.exec((await this.#pass(["info"])).out)?.[1]?.trim()
		const days = listed.split("\n").flatMap((line) => {
			const [, one, ends] = /^\s*- \[[^\]]*\]: (.+) \(expires: (\d{4}-\d\d-\d\d)\b[^)]*\)\s*$/.exec(line) ?? []
			return one === name ? [ends!] : []
		})
		// Two with the same name can't be told apart, so the first that ends counts.
		this.#keepEnd(days.sort()[0])
	}

	get #endFile() {
		return join(dirname(this.folder), "proton-pass-ends")
	}

	/** Kept over a restart, with a mark of the token that it is about. */
	#keepEnd(ends: string | undefined) {
		writeFileSync(this.#endFile, `${this.#mark()} ${ends ?? ""}`, { mode: 0o600 })
	}

	#mark() {
		return createHash("sha256").update(this.#current() ?? "").digest("hex")
	}

	#ends(): string | undefined {
		try {
			const [mark, ends] = readFileSync(this.#endFile, "utf8").split(" ")
			return mark === this.#mark() && /^\d{4}-\d\d-\d\d$/.test(ends ?? "") ? ends : undefined
		} catch (problem) {
			if ((problem as NodeJS.ErrnoException).code === "ENOENT") return undefined
			throw problem
		}
	}

	#asUser(words: string[]) {
		const { [TOKEN]: _, ...env } = this.env()
		return run(["pass-cli", ...words], { cwd: homedir(), env: { ...env, PROTON_PASS_SESSION_DIR: undefined, PROTON_PASS_PERSONAL_ACCESS_TOKEN: undefined }, limit: LIMIT })
	}

	#pass(words: string[], more: Env = {}, folder = this.folder) {
		const { [TOKEN]: _, ...env } = this.env()
		return run(["pass-cli", ...words], { cwd: folder, env: { ...env, ...own(folder), PROTON_PASS_AGENT_REASON: REASON, ...more }, limit: LIMIT })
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
