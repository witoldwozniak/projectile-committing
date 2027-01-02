// The team's two tokens: its own for GitHub, and the agents' own for Proton Pass. Both are kept in Proton Pass, which may be locked,
// signed out or missing, so nothing waits for them: the server and the window are there first, and each token is handed to the
// server when it comes. What needs one until then waits for it there (config/setups/tokens.ts).
//
// A token goes from `pass-cli` into the memory of this process, and from there to the plugin for setups in the body of a request that
// needs the server's password. It is in no file, no log and no variable. Whoever asks from outside can only have Proton Pass
// asked again (`again`): that takes no token and gives none.

import { realpathSync, statSync } from "node:fs"
import { SetupFile } from "./config/setups/setup.ts"
import { Problem } from "./problem.ts"

/** Where Proton Pass keeps the GitHub token of the team. The item has the program's old name, because whoever set the
 * team up made it. */
const TOKEN = "pass://Agents/command-center-github/token"
/** How long Proton Pass may take for all that is asked at once. It may ask to unlock the wallet. The tests don't wait as long. */
const PASS_MS = Number(process.env.PROJECTILE_COMMITTING_PASS_MS ?? 120_000)
/** How long the day on which the agents' token ends may take. Only the page needs it. */
const DAY_MS = 5000
/** After this long without an answer the user hears of it: in a normal start nobody does. */
const SLOW_MS = Number(process.env.PROJECTILE_COMMITTING_PASS_SLOW_MS ?? 4000)
/** How often the server is asked whether it got a token elsewhere, such as on the page "Set up", while one is missing. */
const LOOK_MS = 3000
/** So soon after the last time, nobody has it asked again. */
const AGAIN_MS = 1000

export type Which = "github" | "pass"
const BOTH = ["github", "pass"] as const

/** What the windows show while a token is missing (`format/tokens.json`, `crates/app/src/tokens.rs`). */
export interface Line {
	says: string
	/** It is just tried again, and the user has nothing to do. */
	trying: boolean
	/** It can be tried again. */
	again: boolean
	/** The page "Set up" gets the one for GitHub. */
	set_up: boolean
	/** The user may live with it, so the line can be put away. */
	hides: boolean
}

/** `comes`: Proton Pass is asked. `silent`: it didn't answer, or the user has to sign in again, which `signedOut` says. `none`: the
 * user has to do more than that. */
type Missing = { stands: "comes" } | { stands: "silent"; signedOut?: string } | { stands: "none"; says?: string; again: boolean }
type Read = { found: Found } | Exclude<Missing, { stands: "comes" }>
interface Found {
	token: string
	agents?: string
}

interface Around {
	/** Calls the plugin for setups, with the server's password. Throws when that doesn't take it. */
	call(method: "take_sign_in" | "take_github_token" | "expect_token" | "token_place" | "version", input: object): Promise<unknown>
	/** Runs a program without input, and returns what it says. */
	run(command: string[], options: { program: string; limit?: number; signal: AbortSignal }): Promise<string>
	/** What the windows show changed. */
	changed(): void
	/** The team ends. */
	signal: AbortSignal
}

export class Tokens {
	readonly #found: Partial<Record<Which, Found>> = {}
	readonly #missing = new Map<Which, Missing>()
	readonly #program = new Program()
	/** Ends what is asked now. */
	#asking: AbortController | undefined
	#asked = 0
	/** Proton Pass takes long. */
	#slow = false
	/** The user wanted it tried again. */
	#wanted = false
	/** There is a server to hand them to. */
	#serves = false

	constructor(readonly around: Around) {
		const given = { github: process.env.PROJECTILE_COMMITTING_GITHUB_TOKEN, pass: process.env.PROJECTILE_COMMITTING_PASS_TOKEN }
		for (const which of BOTH) {
			if (given[which]) this.#found[which] = { token: given[which] }
			else this.#missing.set(which, this.#program.path ? { stands: "comes" } : this.#notInstalled(which))
		}
		const look = setInterval(() => void this.look(), LOOK_MS)
		look.unref()
		around.signal.addEventListener("abort", () => clearInterval(look), { once: true })
	}

	/** Those that the server can wait for from its start on. */
	get comes(): Which[] {
		return BOTH.filter((which) => this.#found[which] || this.#missing.get(which)?.stands === "comes")
	}

	/** A server is ready. It gets what is known already, and Proton Pass is asked for the rest, which nobody waits for. `again`: it is in
	 * the place of one that ended, and the user may have saved others since. */
	async serves(again: boolean) {
		this.#serves = true
		for (const which of BOTH) {
			const found = this.#found[which]
			if (!found) {
				// The user gave the last server one on a page. Only that server had it, so it is looked for again.
				if (!this.#missing.has(which)) this.#missing.set(which, this.#program.path ? { stands: "comes" } : this.#notInstalled(which))
				await this.#expect(which)
			}
			else {
				try {
					await this.#give(which, found)
					this.#missing.delete(which)
				} catch (problem) {
					if (this.around.signal.aborted) throw problem
					// Neither a wrong one, such as in the variable for it, nor a server that is slow keeps the team from its start.
					await this.#set(which, { stands: "none", says: WITHOUT[which](words(problem)), again: true })
				}
			}
		}
		this.around.changed()
		this.#begin(BOTH.filter((which) => again || this.#missing.get(which)?.stands === "comes"))
	}

	/** The server ended. */
	gone() {
		this.#serves = false
	}

	/** Somebody wants it tried again. It may be anybody who can reach the team, so nothing comes in or goes out with it. */
	again() {
		if (!this.#serves || this.#missing.size === 0 || Date.now() - this.#asked < AGAIN_MS) return
		this.#wanted = true
		this.#begin([...this.#missing.keys()])
	}

	/** Nobody waits for this, so nothing that goes wrong in it may end the team. */
	#begin(wanted: readonly Which[]) {
		this.#ask(wanted).catch((problem) => console.error("Proton Pass can't be asked for the tokens:", problem))
	}

	/** Looks whether the server got what is missing elsewhere. */
	async look() {
		if (!this.#serves || this.#missing.size === 0) return
		const there = await this.#has()
		const came = there.filter((which) => this.#missing.delete(which))
		if (came.length > 0) this.around.changed()
	}

	/** What the windows show now, or null for nothing. Not known while Proton Pass is asked and may still answer at once: then what
	 * they show stays. */
	get line(): Line | null | undefined {
		const missing = [...this.#missing].filter(([which]) => which === "github" || needsSecrets())
		const waits = missing.filter(([, { stands }]) => stands === "comes" || stands === "silent").map(([which]) => which)
		const signedOut = missing.map(([, one]) => (one.stands === "silent" ? one.signedOut : undefined)).find(Boolean)
		const asks = missing.some(([, { stands }]) => stands === "comes")
		if (asks && !this.#slow) return this.#wanted ? { says: "Proton Pass is asked again.", trying: true, again: false, set_up: false, hides: false } : undefined
		const none = missing.flatMap(([which, one]) => (one.stands === "none" && one.says ? [{ which, says: one.says, again: one.again }] : []))
		const lacks = [waits.includes("github") && "agents can't push or merge", waits.includes("pass") && "projects can't use secrets"].filter(Boolean).join(", and ")
		const says = [
			...(signedOut && !asks ? [`${signedOut} Sign in again: until then, ${lacks}.`] : lacks ? [`Proton Pass ${asks ? "hasn't answered yet" : "didn't answer"} and may be locked. Unlock it${asks ? "" : " and try again"}: until then, ${lacks}.`] : []),
			...none.map(({ says }) => says),
		]
		if (says.length === 0) return null
		return { says: says.join(" "), trying: false, again: lacks !== "" || none.some(({ again }) => again), set_up: signedOut !== undefined || none.some(({ which }) => which === "github"), hides: lacks === "" || (signedOut !== undefined && !asks) }
	}

	async #ask(wanted: readonly Which[]) {
		const { signal } = this.around
		if (signal.aborted) return
		this.#asking?.abort()
		const asking = (this.#asking = new AbortController())
		this.#asked = Date.now()
		this.#slow = false
		const isOver = () => signal.aborted || asking.signal.aborted
		const slow = setTimeout(() => {
			if (isOver()) return
			this.#slow = true
			this.around.changed()
		}, SLOW_MS)
		slow.unref()
		try {
			if (this.#program.path) for (const which of wanted) if (this.#missing.has(which)) await this.#set(which, { stands: "comes" })
			this.around.changed()
			// One after the other: two at once would ask the user twice to unlock it.
			const patience = AbortSignal.any([signal, asking.signal, AbortSignal.timeout(PASS_MS)])
			for (const which of wanted) {
				const read = await this.#read(which, patience)
				if (isOver()) return
				// The other one would only hear the same, in other words.
				if ("signedOut" in read && read.signedOut) {
					for (const other of wanted) if (this.#missing.has(other)) await this.#set(other, read)
					const says = this.line?.says
					if (says) console.error(says)
					this.around.changed()
					return
				}
				if ("found" in read) {
					try {
						await this.#took(which, read.found)
					} catch (problem) {
						if (isOver()) return
						console.error(`What Proton Pass keeps can't be handed over: ${problem}`)
						// The next one is still asked for.
						if (this.#missing.has(which)) await this.#set(which, { stands: "none", says: WITHOUT[which](words(problem)), again: true })
					}
				}
				// The one that counted before still does.
				else if (this.#missing.has(which)) {
					await this.#set(which, read)
					const says = this.line?.says
					if (says) console.error(says)
				}
				this.around.changed()
			}
		} finally {
			clearTimeout(slow)
			if (this.#asking === asking) {
				this.#asking = undefined
				this.#wanted = false
			}
		}
	}

	async #took(which: Which, found: Found) {
		// The user may have saved a newer one on a page while this one was read.
		const newer = this.#missing.has(which) && (await this.#has(true)).includes(which)
		this.#found[which] = found
		// The next one gets it as soon as it is ready.
		if (!this.#serves) return
		try {
			if (!newer) await this.#give(which, found)
			this.#missing.delete(which)
		} catch (problem) {
			if (this.#serves) throw problem
		}
	}

	#give(which: Which, { token, agents }: Found) {
		return which === "github" ? this.around.call("take_github_token", { token, team: true }) : this.around.call("take_sign_in", { token, team: true, ...(agents !== undefined && { agents }) })
	}

	async #set(which: Which, missing: Missing) {
		this.#missing.set(which, missing)
		await this.#expect(which)
	}

	/** Tells the server whether its agents can wait for a token. */
	async #expect(which: Which) {
		const stands = this.#missing.get(which)?.stands
		if (!stands || !this.#serves) return
		await this.around.call("expect_token", { which, stands }).catch((problem) => {
			if (this.#serves && !this.around.signal.aborted) console.error(`The server doesn't hear where the tokens are: ${(problem as Error).message}`)
		})
	}

	/** Those that the server has. When it doesn't say so, it is taken for none. `saved`: only what the user saved on a page. The server can
	 * also have taken one from here, and answered too late. */
	async #has(saved = false): Promise<Which[]> {
		try {
			const { output } = (await this.around.call("version", {})) as { output?: { github?: boolean; agents?: { token?: boolean }; team?: Which[] } }
			const there = BOTH.filter((which) => (which === "github" ? output?.github === true : output?.agents?.token === true))
			return saved ? there.filter((which) => !output?.team?.includes(which)) : there
		} catch {
			return []
		}
	}

	#notInstalled(which: Which): Missing {
		const says = which === "github" ? WITHOUT.github("the token for GitHub is read from Proton Pass with `pass-cli`, and that isn't installed.") : undefined
		return { stands: "none", ...(says && { says }), again: false }
	}

	async #read(which: Which, signal: AbortSignal): Promise<Read> {
		if (!this.#program.path) return this.#notInstalled(which) as Read
		try {
			return await (which === "github" ? this.#gitHub(signal) : this.#pass(signal))
		} catch (problem) {
			if (signal.aborted) return { stands: "silent" }
			const signedOut = problem instanceof Problem && SIGNED_OUT.find(([says]) => problem.message.includes(says))?.[1]
			if (signedOut) return { stands: "silent", signedOut }
			const what = which === "github" ? "the token for GitHub" : "their token for Proton Pass"
			return { stands: "none", says: WITHOUT[which](`${what} can't be read. ${words(problem)}`), again: true }
		}
	}

	#passCli(words: string[], signal: AbortSignal, limit?: number) {
		return this.around.run(["pass-cli", ...words], { program: this.#program.same(), signal, ...(limit && { limit }) })
	}

	/** The team's own GitHub token, never the one that `gh` is signed in with. Without one the team works, and nobody can push or merge. */
	async #gitHub(signal: AbortSignal): Promise<Read> {
		const token = (await this.#passCli(["item", "view", TOKEN], signal)).trim()
		return /^(github_pat|ghp|ghs)_\w+$/.test(token) ? { found: { token } } : { stands: "none", says: WITHOUT.github(`${TOKEN} doesn't hold a GitHub token.`), again: true }
	}

	/** The agents' own token for Proton Pass, with which they read the secrets of projects and only those. It is for the plugin in
	 * config/setups, which keeps it from every command. Without one the team works, and a project with secrets says what is missing
	 * (config/setups/secrets.ts). `agents` is what Proton Pass lists of all agents, with the days on which their tokens end: only the
	 * user's own sign-in can ask for that, and it is used for nothing else than what stands here and in `Secrets.check`. */
	async #pass(signal: AbortSignal): Promise<Read> {
		// From the server, which keeps the setup that counts.
		const { output } = (await this.around.call("token_place", {})) as { output: { place: string } }
		const { place } = output
		const token = (await this.#passCli(["item", "view", place], signal)).trim()
		if (!/^(PROTON_PASS_PERSONAL_ACCESS_TOKEN=)?pst_\S+$/.test(token)) return { stands: "none", says: WITHOUT.pass(`${place} doesn't hold a token of \`pass-cli agent create\`.`), again: true }
		// Only the page needs it, and says when the day isn't known.
		const agents = await this.#passCli(["agent", "list", "--output", "human"], signal, DAY_MS).catch(() => undefined)
		return { found: { token, ...(agents !== undefined && { agents }) } }
	}
}

/** What `pass-cli` says when nobody is signed in. It keeps the key to its sign-in in the memory of the system, which a restart of the
 * computer clears. The first command after that says so and signs out, and each later one says the second. Asking again never
 * helps then, only the user's sign-in. */
const SIGNED_OUT = [
	["Local encryption key not found", "Proton Pass signed you out, as it does after a restart of the computer."],
	["requires an authenticated client", "You are signed out of Proton Pass."],
] as const

const WITHOUT: Record<Which, (why: string) => string> = {
	github: (why) => `Agents can't push or merge yet: ${why} Everything else works. The page "Set up" of the app gets one.`,
	pass: (why) => `Projects can't use secrets: ${why} The page "Environment" says under "Secrets" what to do.`,
}

/** For the user. Whatever it is, it ends here: the team goes on without the token. */
const words = (problem: unknown) => (problem instanceof Error ? problem.message : String(problem))

/** Without a project that has secrets, nothing is missing without the agents' token. */
function needsSecrets() {
	try {
		const { general, projects } = new SetupFile().setups()
		return [general, ...Object.values(projects)].some(({ secrets }) => Object.keys(secrets).length > 0)
	} catch {
		// What is wrong with the file is said where the token is read.
		return true
	}
}

/** `pass-cli` as it was when the app started. An agent may be able to put another program in its place later, and that one could give
 * the team a token of its own. */
class Program {
	readonly path = Bun.which("pass-cli", { PATH: process.env.PATH ?? "" }) ?? undefined
	readonly #mark = this.path && markOf(this.path)

	/** Where it is, when it is still the same. */
	same(): string {
		const now = Bun.which("pass-cli", { PATH: process.env.PATH ?? "" })
		if (!this.path || now !== this.path || markOf(now) !== this.#mark) throw new Problem("`pass-cli` isn't the same program any more as when the app started, so it isn't used. If you updated it, close the app and open it again.")
		return this.path
	}
}

function markOf(path: string) {
	try {
		const real = realpathSync(path)
		const { ino, size, ctimeMs } = statSync(real)
		return `${real} ${ino} ${size} ${ctimeMs}`
	} catch {
		return undefined
	}
}
