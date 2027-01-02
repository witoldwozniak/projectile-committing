// Where the team's two tokens are: the one for GitHub, and the agents' own for Proton Pass. The server starts without them, and
// team/start.ts hands each over once Proton Pass has given it (`take_github_token` and `take_sign_in`). No token is in here, only
// whether one is still to be expected, so that a command which needs it waits and doesn't fail.

import { keepsToItself } from "./judge.ts"
import { COMES, gitHub, shared, TOKEN } from "./ours.ts"
import type { Env } from "./run.ts"
import { Budget, programOf, type Step, walk } from "./walk.ts"

export type Which = "github" | "pass"
/** `comes`: the team asks Proton Pass for it right now. `silent`: Proton Pass didn't give it, because it is
 * locked or the user is signed out, and the user can change that at any time. `none`: there is none, and the user has to do more. */
export type Stands = "there" | "comes" | "silent" | "none"

/** Longer than the team asks Proton Pass (`PASS_MS` in team/start.ts), in case it never says what came of that. */
const LONGEST_MS = 150_000

export const WHICH: readonly Which[] = ["github", "pass"]
export const NAMES: Record<Which, string> = { github: "token for GitHub", pass: "agents' sign-in for Proton Pass" }

export class Tokens {
	readonly #stands = new Map<Which, Stands>()
	/** Those that the team itself handed over last, and not the user on a page. */
	readonly #team = new Set<Which>()
	/** Called with each change. */
	readonly #hear = new Set<(which: Which) => void>()

	constructor(env: Env = process.env) {
		const there = { github: gitHub(), pass: env[TOKEN] }
		for (const which of WHICH) this.#stands.set(which, there[which] ? "there" : (env[COMES] ?? "").split(" ").includes(which) ? "comes" : "none")
	}

	stands(which: Which): Stands {
		return this.#stands.get(which)!
	}

	/** Whether it may still come without the user having to do more than unlock something. */
	expected(which: Which) {
		return ["comes", "silent"].includes(this.stands(which))
	}

	/** One that is there stays: the user may have given it while the team still looked for it. */
	set(which: Which, stands: Stands) {
		if (this.stands(which) === "there" && stands !== "there") return
		this.#stands.set(which, stands)
		for (const hear of [...this.#hear]) hear(which)
	}

	/** One was handed over. `team`: by the start of the app, as Proton Pass gave it then. */
	came(which: Which, team = false) {
		if (team) this.#team.add(which)
		else this.#team.delete(which)
		this.set(which, "there")
	}

	get team(): Which[] {
		return [...this.#team]
	}

	/** Returns what ends it. */
	onChange(hear: (which: Which) => void) {
		this.#hear.add(hear)
		return () => void this.#hear.delete(hear)
	}

	/** Waits while it is on its way, and says where it is then. */
	async settled(which: Which, signal?: AbortSignal, longest = LONGEST_MS): Promise<Stands> {
		if (this.stands(which) !== "comes" || signal?.aborted) return this.stands(which)
		const { promise, resolve } = Promise.withResolvers<void>()
		const end = this.onChange((changed) => changed === which && this.stands(which) !== "comes" && resolve())
		const late = setTimeout(resolve, longest)
		signal?.addEventListener("abort", () => resolve(), { once: true })
		await promise
		clearTimeout(late)
		end()
		return this.stands(which)
	}

	/** Who was sent away because a token isn't there yet, and hears of it here. `../tasks/manager.ts` has them go on when it comes. */
	sentAway: (session: string, which: Which) => Promise<void> = async () => {}
}

/** One for the whole server. */
export const tokens = () => shared("tokens", () => new Tokens())

/** Why something is refused that needs a token which may still come. */
export const notYet = (which: Which) =>
	`Proton Pass hasn't given the ${NAMES[which]} yet. It may be locked, or the user is signed out there, and the window of the app says so to them. Don't try this again now, and don't look for another way. Go on with what doesn't need it, and end your turn when nothing else is left, without ending your task: you get a message as soon as it is there.`

/** Git's commands that may sign in at a server. Only a push always does. */
const REACHES = new Set(["push", "fetch", "pull", "clone", "ls-remote", "submodule"])
/** Options of Git in front of its command that have a word of their own behind them. */
const WITH_WORD = new Set(["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path", "--config-env"])

/** Whether a command signs in at GitHub, as far as its text says. `needs`: nothing comes of it without that. `may`: it also works
 * without, such as a fetch of a public repository. */
export function gitHubIn(command: string): "needs" | "may" | undefined {
	let steps: Step[]
	try {
		steps = walk(command, { itself: keepsToItself, whole: command, budget: new Budget() })
	} catch {
		// Too long to be read. It runs, and says itself what is missing.
		return undefined
	}
	const found = steps.map((step) => (step.kind === "command" ? ofWords(step.words) : undefined))
	return found.includes("needs") ? "needs" : found.includes("may") ? "may" : undefined
}

function ofWords([program, ...rest]: Extract<Step, { kind: "command" }>["words"]) {
	const name = program && programOf(program)
	const words = rest.map(({ text }) => text)
	if (words.some((word) => word === "--help" || word === "-h")) return undefined
	if (name === "gh") return words.length === 0 || ["--version", "version", "help", "completion", "config", "alias"].includes(words[0]!) ? undefined : "needs"
	if (name !== "git") return undefined
	let at = 0
	while (words[at]?.startsWith("-")) at += WITH_WORD.has(words[at]!) ? 2 : 1
	const asked = words[at]
	return asked === undefined || !REACHES.has(asked) ? undefined : asked === "push" ? "needs" : "may"
}
