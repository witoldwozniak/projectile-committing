// Starts the team: an OpenCode server of its own, with the roles and tools in ./config, and the window on it.
// How to set it up and use it is in README.md.

import { closeSync, existsSync, fstatSync, lstatSync, mkdirSync, openSync, readdirSync, readFileSync, readlinkSync, readSync, realpathSync, renameSync, rmSync, writeFileSync, writeSync } from "node:fs"
import { connect as reach, createServer } from "node:net"
import { join } from "node:path"
import { given as forTests, setApart } from "./apart.ts"
import { marked, PLAIN, temporary } from "./config/setups/ours.ts"
import { Problem as SetupProblem, SetupFile } from "./config/setups/setup.ts"
import { asksFor, busy, claim, ended, place, send, works, type Request, type Work } from "./control.ts"
import { inFront, started } from "./front/front.ts"
import { HOME as home, moveOldHome, narrow, OLD_HOME, ownTemporary } from "./home.ts"
import { endCommands } from "./left.ts"
import { Problem } from "./problem.ts"
import { REPOSITORY } from "./repository.ts"
import { inWords, room, SOME } from "./room.ts"
import { watchRules, type Rules } from "./rules.ts"
import { author as readAuthor } from "./setup/git.ts"
import { lacks } from "./setup/rows.ts"
import { here } from "./setup/run.ts"
import { Starting } from "./starting.ts"
import { endsTerminals, inTerminals } from "./terminals.ts"
import { endFirstStart, finishChange, intoMenu, isInstalled, lives, places, putInPlace, readNote, startsAnew, WATCHED, writeNote, type Returned } from "./versions.ts"

/** Where Proton Pass keeps the GitHub token of the team. The item has the program's old name, because whoever set the
 * team up made it. */
const TOKEN = "pass://Agents/command-center-github/token"
/** OpenCode's own service uses 4096. The tests set another port, because the team may be the one that runs them. */
const PORT = Number(process.env.PROJECTILE_COMMITTING_PORT ?? 4097)
/** They hold `review_pull` and `merge_pull`, the canvas, the projects' setups, tasks, and what agents do with messages and the tracker.
 * OpenCode keeps what the first two store under these names, so they have the program's old one. */
const PLUGINS = ["command-center.pull-requests", "command-center.canvas", "projectile-committing.setups", "projectile-committing.tasks", "projectile-committing.messages"]
const ROLES = ["coordinator", "builder", "reviewer"]
/** What Ctrl+C, signing out and closing the terminal send. */
const ENDS: NodeJS.Signals[] = ["SIGINT", "SIGTERM", "SIGHUP"]
const USAGE = `bun start           opens the start screen, with the team's project in the taskbar
bun start --new     starts a new conversation with the coordinator
bun start stop      stops the team
bun start connect   connects a model provider, such as OpenCode Console or Claude Agent`

const project = join(home, "project")
const log = join(home, "server.log")
const deliveryLog = join(home, "delivery.log")
/** After so many starts that ended soon, one of the programs beside the window is said to be broken. */
const SOON_ENDS = 3
/** So many ends of OpenCode's server within this time, and it isn't started again unless the user wants that. */
const SERVER_ENDS = 3
const SERVER_ENDS_MS = 5 * 60_000
/** What the user set up for the phone (`crates/phone-server`). Without it that program isn't started. */
const PHONE = join(home, "phone-serve.json")
/** The window says more. */
const NO_TRACKER = `The part that keeps tasks isn't running yet. The app works without it, but reactions, tasks and reminders aren't saved. The reason is in ${deliveryLog} or in ${join(home, "tracker.log")}`
const control = join(home, "control.sock")
const url = `http://127.0.0.1:${PORT}`
const opencode = join(import.meta.dir, "node_modules/@opencode/cli-linux-x64/bin/opencode")

/** Started from the app menu: there is no terminal to read or to type in. */
const DESKTOP = "--desktop"
const desktop = process.argv.includes(DESKTOP)
/** From the app menu, the team ends when it's had no window and no work for this long. The tests don't wait as long. */
const QUIET_MS = Number(process.env.PROJECTILE_COMMITTING_QUIET_MS ?? 15_000)
/** How long the server may leave open whether agents work, before the user is told. The tests don't wait as long. */
const SILENT_MS = Number(process.env.PROJECTILE_COMMITTING_SILENT_MS ?? 60_000)
/** A window that closes is gone after this long. It may still save something (`crates/app/src/closing.rs`). */
const LEAVES_MS = 15_000
/** How the window that asks whether to stop ends when the user says yes (`crates/app/src/stopping.rs`). Closing it is 0. */
const STOPS = 10
/** How a window ends when the user wants the app to start again, such as in a new version. */
const RESTARTS = 12
/** How the window with a problem ends when the user chose "Try again" (`crates/app/src/notice.rs`). */
const TRIES = 13
/** A window that is open for so long has started. */
const STAYS_MS = 3000
/** How long the user has to stop the team without a question, when that can't be asked. */
const SURE_MS = 60_000
/** How long the server may take to say what is at work, before the question comes without that. */
const TELLS_MS = 3000
/** How long Proton Pass may take from the app menu, for both of what is asked there. It may ask to unlock the wallet. The tests
 * don't wait as long. */
const PASS_MS = Number(process.env.PROJECTILE_COMMITTING_PASS_MS ?? 120_000)
/** How long it takes at most to find out whether GitHub can be reached. */
const REACH_MS = 10_000
/** A connection that brings nothing for so many seconds is given up. */
const STALLS_S = 30
/** How long the start waits for the day on which the agents' token ends. Only the page needs it. */
const DAY_MS = 5000
/** How long the server may take for an answer while it starts. */
const ANSWER_MS = 10_000
/** How long a program may take to end when it is asked to. The program that delivers gives the tracker five seconds. */
const END_MS = 8000
/** How long the server waits for the tracker. The tests don't wait as long. */
const TRACKER_MS = Number(process.env.PROJECTILE_COMMITTING_TRACKER_MS ?? 5000)
/** Where a window hears that it is asked to close: the number of the file that it reads that from (`crates/app/src/team.rs`). */
const ASKS = 3
/** After this long, the user hears that a window still asks before it closes. */
const ASKS_MS = 1500
/** How many windows' logs are kept, that of the newest among them. */
const WINDOW_LOGS = 5
/** How much of a program's error output a message holds. */
const ERRORS = 2000

/** This is the installed app, which can have a new version waiting. */
const installed = desktop && isInstalled(import.meta.dir)
/** Somebody watches whether this version starts, and brings the one before back when it doesn't. */
let first = installed && process.env[WATCHED] !== undefined
const watched = first ? lives() : undefined
/** The first start can bring the data along to a new layout, which takes longer with much of it. */
const READY_MS = first ? 15 * 60_000 : 60_000
/** After this long, the user hears that the first start goes on. */
const FIRST_SAYS_MS = 10_000
delete process.env[WATCHED]

/** Before anything is started: the server, the windows and the programs beside them all get what is left. */
const leftOut = setApart()
if (leftOut.length > 0) console.error(`These variables are for another OpenCode, so the team doesn't get them: ${leftOut.join(", ")}.`)

type Env = Record<string, string | undefined>

async function main(args: string[]) {
	const [command, ...rest] = args.filter((arg) => arg !== DESKTOP)
	if (rest.length > 0 || (command !== undefined && !["--new", "stop", "connect"].includes(command))) throw new Problem(USAGE)
	if (command === "stop") {
		// The second is a team from before the program got its name.
		// In a terminal, somebody types the word themselves, and nobody asks them whether they mean it.
		const asked = { kind: "stop", asks: desktop, token: process.env.XDG_ACTIVATION_TOKEN } as const
		if ((await send(control, asked)) || (await send(join(OLD_HOME, "control.sock"), { kind: "stop" }))) {
			if (!desktop && (await asksFor(control, ASKS_MS))) console.log("A window asks before it closes. `bun start stop` again stops the team at once.")
			return
		}
		throw new Problem((await busy(control)) ? "The team is already stopping." : "The team isn't running.")
	}
	await moveOldHome()
	leads(home)
	mkdirSync(home, { recursive: true, mode: 0o700 })
	if (command === "connect") await connect()
	else await team({ kind: "open", fresh: command === "--new", token: process.env.XDG_ACTIVATION_TOKEN })
}

/** What stopping the team costs. */
const LOSES: Record<Work, string> = {
	works: " Agents are at work, and what they do right now is cut off.",
	unknown: " It can't be read whether agents are at work. What they do right now would be cut off.",
	rests: "",
}

/** Connects a model provider. */
async function connect() {
	const work = await works(control)
	if (work !== undefined) {
		// Its server has another password, which nobody else gets.
		if (!confirm(`The team runs, and has to stop for this. Its windows close.${LOSES[work]} Stop it?`)) return
		await send(control, { kind: "stop" })
		await ended(control)
	}
	try {
		writable()
		const { launch, env, password } = await start()
			const server = launch()
		try {
			await ready(server, password)
			await run([opencode, "auth", "login", "--server", url], { cwd: project, env: { ...env, OPENCODE_PASSWORD: password } })
		} finally {
			await end(server)
		}
	} finally {
		// Also when something went wrong after the team was stopped.
		if (work !== undefined) console.log("The team is stopped. Open Projectile Committing again.")
	}
}

/** Where the rules of the agents are, and what holds them to those (`rules.ts`). */
const RULES = [join(import.meta.dir, "config"), join(import.meta.dir, "front"), join(import.meta.dir, "../crates/delivery/plugin")]

/** What says to a window what setting up needs, and does it (`setup/run.ts`). */
const setup = JSON.stringify([process.execPath, ...PLAIN, join(import.meta.dir, "setup/run.ts")])

/** Starts the server for the team, or for connecting a provider. `signal` ends what the start is doing, and `before` is done
 * right before the server can start. `launch` starts one, also in the place of one that ended. */
async function start(signal?: AbortSignal, before?: (password: string) => Promise<void>, starting?: Starting) {
	needOpenCode()
	need("git", "Install it with `sudo dnf install git`.")
	need("gh", "Install it with `sudo dnf install gh`.")
	const author = await gitAuthor()
	const password = crypto.randomUUID()
	const patience = new Patience(signal, starting?.step("Proton Pass is asked for what the agents sign in with. It may be waiting for you to unlock it.", true, "Go on without it"))
	const { found: gitHubToken, says: noGitHub } = await token(patience)
	const env = await environment(gitHubToken, password, author)
	const narrowed = narrow()
	if (narrowed) console.error(narrowed)
	const { found: agentsPass, agents, says: missing } = await passToken(patience)
	const says = [narrowed, missing].filter(Boolean).join(" ") || undefined
	leads(project)
	if (!existsSync(project)) {
		console.log(`Getting a working copy of ${REPOSITORY} for the team`)
		starting?.step("The app gets its first project from GitHub. That needs the internet, and happens once.", true)
		// Under its own name only when it's complete.
		const partial = `${project}.new`
		rmSync(partial, { recursive: true, force: true })
		await clone(partial, env, signal)
		renameSync(partial, project)
	}
	starting?.step("The agents get ready.", false)
	await free(signal)
	await before?.(password)
	const pass = agentsPass === undefined ? undefined : { token: agentsPass, ...(agents !== undefined && { agents }) }
	const launch = (again = false) => serve({ ...env, ...temporary(ownTemporary()) }, again)
	return { launch, env, password, says, noGitHub, pass }
}

/** How long Proton Pass is waited for. `signal`: the start is over. `without`: the user goes on without it. */
class Patience {
	readonly signal: AbortSignal
	constructor(
		readonly over?: AbortSignal,
		readonly without?: AbortSignal,
	) {
		this.signal = AbortSignal.any([over, without, desktop ? AbortSignal.timeout(PASS_MS) : undefined].filter((one) => one !== undefined))
	}

	/** Why nothing came. A `problem` that has nothing to do with it goes on. */
	why(problem: unknown) {
		if (this.over?.aborted) throw problem
		if (this.without?.aborted) return "you went on without Proton Pass."
		if (this.signal.aborted) return "Proton Pass didn't answer in time. It may be locked."
		if (problem instanceof Problem || problem instanceof SetupProblem) return problem.message
		throw problem
	}
}

/** Gets the first project. Git itself says nothing for minutes when there is no connection. */
async function clone(into: string, env: Env, signal?: AbortSignal) {
	const address = `https://github.com/${REPOSITORY}.git`
	const away = new AbortController()
	/** Set when GitHub can't be reached, which is what is wrong then, whatever Git says. */
	let why: Problem | undefined
	const reach = fetch("https://github.com", { method: "HEAD", signal: AbortSignal.timeout(REACH_MS) }).catch(() => {
		why = new Problem("The first start needs the internet once, to get a project from GitHub, and github.com can't be reached. Connect this computer, then try again. After that, the app also opens without the internet.")
		away.abort()
	})
	try {
		await run(["git", "clone", "--quiet", address, into], {
			env: { ...env, OPENCODE_SERVER_PASSWORD: undefined, GIT_HTTP_LOW_SPEED_LIMIT: "1", GIT_HTTP_LOW_SPEED_TIME: String(STALLS_S) },
			signal: AbortSignal.any([away.signal, ...(signal ? [signal] : [])]),
			group: true,
		})
	} catch (problem) {
		if (signal?.aborted) throw problem
		await reach
		throw why ?? problem
	}
}

/** Opens a window of the team that runs already, or starts the team and stays until it's stopped. */
async function team(request: Request) {
	need("projectile-committing", "Install it with `cargo install --path . --locked` in the folder above.")
	need("projectile-committing-delivery", "Install it with `cargo install --path crates/delivery --locked` in the folder above.")
	const running = new Team()
	/** Ctrl+C is the user's. The others come when the system ends the session or closes the terminal, and there is no time to ask. */
	const stop = (signal: NodeJS.Signals) => (signal === "SIGINT" ? running.leave() : running.stop())
	const claimed = await claim(control, request, (request) => running.take(request), () => running.works(), (window) => running.endsWith(window), () => running.waits())
	if (!claimed) {
		console.log("The team runs already. Its window opens.")
		return
	}
	let released = false
	const release = () => {
		if (released) return
		released = true
		claimed.close()
		claimed.release()
	}
	/** Whether the new version that waits, or the one before, runs now instead of this one. */
	const makesWay = async (args: string[]) => {
		if (!installed || !existsSync(places().next)) return false
		const why = await putInPlace(args, release)
		if (why === undefined) return true
		running.say(why)
		return false
	}
	const args = request.kind === "open" && request.fresh ? ["--new"] : []
	try {
		// One that didn't start isn't tried a second time: it is gone from there.
		if (installed && !first && finishChange()) {
			release()
			return startsAnew(args)
		}
		if (!first && (await makesWay(args))) return
		for (const signal of ENDS) process.on(signal, stop)
		if (first) {
			const late = setTimeout(() => first && void notify("The new version starts", "The first time can take a few minutes, because it may have to bring your data along."), FIRST_SAYS_MS)
			late.unref()
		}
		const back = returned()
		if (back) running.say(back)
		running.take(request)
		await running.run(() => claimed.close())
		if (!running.restarts || (await makesWay([]))) return
		release()
		startsAnew()
	} finally {
		// Before a problem is shown, so that the next start doesn't wait for that window, and a signal ends that one.
		release()
		for (const signal of ENDS) process.off(signal, stop)
	}
}

/** This version runs, so the one before isn't needed any more. */
function hasStarted() {
	if (!first) return
	first = false
	watched?.()
	endFirstStart()
	try {
		intoMenu(places().app)
	} catch (problem) {
		console.error(`The entry in the app menu can't be changed: ${(problem as Error).message}`)
	}
}

/** Why the version before this one is back, to be said once. */
function returned() {
	const file = places().returned
	const found = installed ? readNote<Returned>(file) : undefined
	if (!found || found.said) return
	writeNote(file, { ...found, said: true } satisfies Returned)
	return `The new version of the app didn't start, so the one before is back. ${found.restored ? "The new one had changed how your data is kept, so that is as it was before, and what agents did in between is gone from their conversations. " : ""}What it said: ${found.why}`
}

/** For the programs beside the server: the password comes as the first line of their input (`crates/opencode/src/server.rs`). Every
 * program of the user can read the variables that another one was started with, and so could what an agent runs. */
const BY_INPUT = { PROJECTILE_COMMITTING_PASSWORD_BY_INPUT: "1" }

/** Tells `program` the password. It isn't given as a `Blob`: Bun may put that into memory which stays open as the input. */
function tellPassword(program: Bun.Subprocess<"pipe", any, any>, password: string) {
	program.stdin.write(`${password}\n`)
	// It may have ended at once. Then its end says so.
	void Promise.resolve(program.stdin.end()).catch(() => {})
}

/** The server and its windows. The agents keep working while no window is open. */
class Team {
	readonly #end = Promise.withResolvers<void>()
	readonly #windows = new Set<Bun.Subprocess>()
	/** When a window was told that it isn't the last one, and closes. */
	readonly #leaving = new WeakMap<Bun.Subprocess, number>()
	/** The window that was asked for before the server was ready. However often that was, it is one. */
	#early: (Request & { kind: "open" }) | undefined
	/** Says what the start waits for. */
	#starting: Starting | undefined
	/** The window that sets up what is missing. */
	#setup: Bun.Subprocess<"pipe", "ignore", "inherit"> | undefined
	#server: Bun.Subprocess | undefined
	#rules: Rules | undefined
	/** The server isn't started again until the user wants that. */
	#gaveUp: { again(): void; show(token?: string): void } | undefined
	/** The window that says why, and asks for it. */
	#asksAgain: Bun.Subprocess | undefined
	/** The programs beside the window, by their logs. */
	readonly #beside = new Map<string, Bun.Subprocess>()
	/** Set when the server is ready. */
	#password: string | undefined
	/** What the next window has to say. */
	#says: string | undefined
	/** Why agents can't push or merge, as long as they can't. Each window says it. */
	#noGitHub: string | undefined
	/** That there is no place for the windows' logs was said. */
	#logless = false
	#ending = false
	/** The window that asks whether the team may stop. */
	#question: Bun.Subprocess | undefined
	/** Until then, a stop doesn't ask: that didn't work. */
	#stopsUntil = 0
	/** Nobody can type Enter anymore. */
	#inputEnded = false
	/** The windows were asked to close, because the team stops then. `terminals`: the user was asked about what runs in terminals,
	 * or a window does that. */
	#leaves: { terminals: boolean } | undefined
	/** Nothing calls the stop off any more. */
	#stopped = false

	/** The window that asked for it, and is still open. */
	#restarter: Bun.Subprocess | undefined
	/** A window asked for the app to start again. */
	restarts = false

	/** At once. The windows end without a question. */
	stop() {
		this.#stopped = true
		this.#end.resolve()
	}

	/** Stops the team once each window has closed, as if the user had closed it: it asks before something is lost. When they keep
	 * one open, the team goes on. The second time, it stops at once. */
	leave(terminals = false) {
		if (this.#leaves || this.#windows.size === 0) return this.stop()
		const leaves = (this.#leaves = { terminals })
		for (const window of this.#windows) this.#tells(window, "close")
		const says = setTimeout(() => {
			if (this.#stopped || this.#leaves !== leaves) return
			if (desktop) void notify("The app waits for your answer", `A window asks before it closes. To end it without an answer, choose "Stop the team" again.`)
			else console.log("A window asks before it closes. Ctrl+C again stops the team at once.")
		}, ASKS_MS)
		says.unref()
	}

	#tells(window: Bun.Subprocess, what: "close" | "goes on") {
		// Bun closes its end by itself, some time after the window has ended, and the number can mean another file then.
		if (window.exitCode !== null || window.signalCode !== null) return
		try {
			writeSync(window.stdio[ASKS] as unknown as number, `${what}\n`)
		} catch (problem) {
			// It is just ending.
			if ((problem as NodeJS.ErrnoException).code !== "EPIPE") throw problem
		}
	}

	/** Whether the team is stopping, and perhaps waits for its windows. */
	waits() {
		return this.#stopped || this.#leaves !== undefined
	}

	/** The user wants a window. */
	#goesOn() {
		if (!this.#leaves) return
		this.#leaves = undefined
		if (this.restarts) console.error("The app doesn't start again, because a window stayed open.")
		this.restarts = false
		if (this.#restarter && this.#windows.has(this.#restarter)) this.#tells(this.#restarter, "goes on")
		this.#restarter = undefined
		if (!desktop) console.log("The team goes on.")
	}

	take(request: Request) {
		if (request.kind === "open") this.#goesOn()
		if (request.kind === "stop") {
			if (request.asks) void this.#asksToStop(request.token)
			else this.leave()
		}
		else if (request.kind === "stays" || request.kind === "restart") {
			const window = [...this.#windows].find(({ pid }) => pid === request.window)
			if (window && request.kind === "stays") this.#goesOn()
			// One that is stopped already stays so.
			else if (window && !this.waits()) {
				this.restarts = true
				this.#restarter = window
				this.leave(true)
			}
		}
		// Nobody needs an answer once the server is there.
		else if (request.kind !== "open") request.kind === "again" ? this.#gaveUp?.again() : this.#gaveUp?.show()
		else if (this.#setup) front(this.#setup)
		else if (this.#password === undefined) {
			this.#early = { ...request, fresh: request.fresh || this.#early?.fresh === true }
			this.#starting?.front()
		}
		// Without a server, a new window would show nothing.
		else if (this.#gaveUp) this.#gaveUp.show(request.token)
		else this.#window(request, this.#password).catch(this.#end.reject)
	}

	/** `ending` is called when no more requests can be taken. */
	async run(ending: () => void) {
		const abort = new AbortController()
		const started = this.#start(abort.signal)
		try {
			await Promise.race([started, this.#end.promise])
			await this.#end.promise
		} finally {
			ending()
			abort.abort()
			// Before their terminals are gone, because nothing leads to them after that.
			const endTerminals = endsTerminals(home)
			this.#server?.kill()
			// What a start was doing ends with it. The problem that this causes isn't one, and another was thrown already.
			await started.catch(() => {})
			this.#rules?.end()
			const open = [...this.#windows]
			this.#windows.clear()
			for (const window of open) window.kill()
			this.#question?.kill()
			this.#asksAgain?.kill()
			this.#starting?.end()
			// The end of the one that delivers is the tracker's end too, so it comes after the last window's.
			this.#ending = true
			await Promise.all([end(this.#server), ...[...this.#beside.values()].map(end)])
			await endTerminals()
		}
	}

	/** From the app menu, a start that takes long says so. */
	#starts(signal: AbortSignal) {
		if (!desktop || signal.aborted) return
		const closed = () => {
			// A new version that is stopped in its first start would count as one that doesn't work.
			if (!first) this.stop()
		}
		this.#starting = new Starting(closed, (says) => void notify("Projectile Committing starts", says))
	}

	/** The user sets up what is missing in a window, before anything starts. Returns whether the team goes on. */
	async #setUp(signal: AbortSignal) {
		if (!(await lacks(here))) return true
		this.#starting?.end()
		// This window says nothing about whether the team starts, so a new version hasn't started yet.
		let code: number | string
		try {
			this.#setup = Bun.spawn(["projectile-committing", "--setup"], { stdio: ["pipe", "ignore", "inherit"], signal, env: { ...process.env, PROJECTILE_COMMITTING_SETUP: setup } })
			code = await this.#setup.exited
		} catch (problem) {
			code = (problem as Error).message
		} finally {
			this.#setup = undefined
		}
		this.#starts(signal)
		// 0: the user closed it. It ends otherwise when they start the team there (`crates/app/src/setting_up.rs`), and also when it
		// can't open. Then the start says in its own words what is missing.
		return code !== 0
	}

	async #start(signal: AbortSignal) {
		writable()
		this.#starts(signal)
		if (!(await this.#setUp(signal))) return this.stop()
		needOpenCode()
		// One for as long as the team runs, from before its first server reads them.
		this.#rules = watchRules(RULES, [opencode], (path) => this.#withoutRules(path))
		const { launch, password, says, noGitHub, pass } = await start(signal, async (password) => {
			void this.#keep(["projectile-committing-delivery"], deliveryLog, password, true).catch(this.#end.reject)
			if (!(await tracked(signal))) console.error(NO_TRACKER)
		}, this.#starting)
		const get = async (server: Bun.Subprocess) => {
			this.#server = server
			const works = ready(server, password, signal).then(() => pass && handOver(pass, password, signal))
			// Whatever else goes wrong when it ends comes from that.
			await Promise.race([works.catch((problem) => soon(server.exited).then(() => Promise.reject(problem))), server.exited.then(() => Promise.reject(stopped()))])
			return server
		}
		const server = await get(launch())
		if (says) this.say(says)
		this.#noGitHub = noGitHub
		// After the server, because it looks for that at once. The system ends it when this process is killed.
		if (existsSync(PHONE)) {
			if (Bun.which("projectile-committing-phone")) void this.#keep(["setpriv", "--pdeathsig", "TERM", "projectile-committing-phone", "serve"], join(home, "phone.log"), password, false).catch(this.#end.reject)
			else this.say("The phone can't connect, because its program isn't installed. `bun run install-app --phone` installs it.")
		}
		this.#password = password
		if (this.#early) this.take(this.#early)
		this.#early = undefined
		if (!desktop) this.#typed().catch(this.#end.reject)
		const again = async () => {
			await free(signal)
			// Whoever changed something may have ended the server right after it, to get one without the rules.
			const changed = this.#rules?.changed()
			if (changed !== undefined) throw this.#withoutRules(changed)
			await get(launch(true))
			void renew(password, signal)
		}
		void this.#guard(server, again, signal).catch(this.#end.reject)
	}

	/** The team ends, and no server runs without the rules of its agents. */
	#withoutRules(path: string) {
		// At once, and not as it would like to end: every moment counts in which it could go on without its rules.
		this.#server?.kill("SIGKILL")
		const problem = new Problem(`The team was stopped, because ${path} changed or went away while it ran. The rules of the agents are there, and without them an agent could do everything. If that was you, such as with \`git pull\`, open the app again. If not, look what an agent ran last before you do.`)
		this.#end.reject(problem)
		return problem
	}

	/** Starts the server again when it ends by itself, such as when the memory was full or an agent ended it by accident. The
	 * windows and the programs beside them stay, and find the next one under the same address and password. */
	async #guard(server: Bun.Subprocess, again: () => Promise<void>, signal: AbortSignal) {
		let ends: number[] = []
		/** The user wants another try, which isn't one more end. */
		let wanted = false
		await server.exited
		while (!signal.aborted) {
			if (this.#server) await endCommands(this.#server.pid)
			if (signal.aborted) return
			// The version before this one comes back then.
			if (first) throw stopped()
			ends = wanted ? [] : [...ends.filter((at) => Date.now() - at < SERVER_ENDS_MS), Date.now()]
			wanted = false
			let state: "given_up" | "fails" = "given_up"
			let why = `The agents can't work right now: the part of the app that runs them stopped ${SERVER_ENDS} times within a few minutes. The computer may be short of memory, or something ends that part.`
			if (ends.length < SERVER_ENDS) {
				console.error("OpenCode's server ended by itself. It is started again.")
				await sayServer("ended")
				try {
					await again()
					await sayServer("back")
					await this.#server!.exited
					continue
				} catch (problem) {
					// Also when the files with the rules changed, which ended the team already.
					if (signal.aborted || this.#rules?.changed() !== undefined) return
					// It ended before it was ready, which counts too.
					if (problem instanceof Stopped) continue
					if (!(problem instanceof Problem)) throw problem
					await end(this.#server)
					state = "fails"
					why = `The agents can't work right now: the part of the app that runs them stopped and doesn't start again.\n\n${problem.message}`
				}
			}
			await sayServer(state)
			if (!(await this.#wantsAgain(why))) return this.stop()
			wanted = true
		}
	}

	/** Says why there is no server, until the user wants another try. False: nothing is open any more, so the team ends. */
	async #wantsAgain(why: string) {
		console.error(why)
		// One that the system ended says nothing itself.
		const said = [`It ended with ${this.#server?.signalCode ?? this.#server?.exitCode}.`, lastLines(log)].join("\n\n")
		const answer = Promise.withResolvers<boolean>()
		const show = async (token?: string) => {
			// It may be behind other windows.
			this.#asksAgain?.kill()
			const command = ["projectile-committing", "--problem", why, "--again", "--more", said]
			const window = Bun.spawn(command, {
				env: { ...process.env, PROJECTILE_COMMITTING_GITHUB_TOKEN: undefined, PROJECTILE_COMMITTING_PASS_TOKEN: undefined, XDG_ACTIVATION_TOKEN: token },
				stdio: ["ignore", "ignore", "inherit"],
			})
			this.#asksAgain = window
			const code = await window.exited
			if (this.#asksAgain !== window) return
			this.#asksAgain = undefined
			if (code === TRIES) answer.resolve(true)
			// The other windows ask it too.
			else if (this.#windows.size > 0) return
			else if (code === 0) answer.resolve(false)
			else answer.reject(new Problem(why))
		}
		this.#gaveUp = { again: () => answer.resolve(true), show: (token) => void show(token).catch(answer.reject) }
		try {
			if (this.#windows.size === 0) this.#gaveUp.show()
			return await answer.promise
		} finally {
			this.#gaveUp = undefined
			const window = this.#asksAgain
			this.#asksAgain = undefined
			window?.kill()
		}
	}

	/** Runs a program beside the window, and starts it again when it ends by itself. `crates/delivery` starts the tracker,
	 * tells agents what is done with their messages, and tells the user what waits for them. `crates/phone-server` lets the
	 * user's phone in. Without a program that is `needed` the team ends. Another one is tried again. */
	async #keep(command: string[], log: string, password: string, needed: boolean) {
		const name = command.find((word) => word.startsWith("projectile"))
		let output: number | undefined
		let said = false
		/** How often in a row it ended soon after its start. */
		let ended = 0
		let wait = 1000
		while (!this.#ending) {
			const started = Date.now()
			let program: Bun.Subprocess<"pipe", number, number>
			try {
				output ??= openSync(log, "w", 0o600)
				program = Bun.spawn(command, {
					env: {
						...process.env,
						PROJECTILE_COMMITTING_GITHUB_TOKEN: undefined,
						PROJECTILE_COMMITTING_PASS_TOKEN: undefined,
						OPENCODE_SERVER_URL: url,
						...BY_INPUT,
						PROJECTILE_COMMITTING_CONTROL: control,
						// It ends when this process does, however that ends.
						PROJECTILE_COMMITTING_TEAM: String(process.pid),
					},
					stdio: ["pipe", output, output],
					detached: true,
				})
				tellPassword(program, password)
			} catch (problem) {
				if (needed) throw problem
				if (!said) this.say(`\`${name}\` can't be started: ${(problem as Error).message}`)
				said = true
				await Bun.sleep(wait)
				wait = Math.min(wait * 2, 30_000)
				continue
			}
			this.#beside.set(log, program)
			await program.exited
			// One that ends at once each time would fill the log. After a good while it was a single crash.
			if (Date.now() - started >= 60_000) [wait, ended] = [1000, 0]
			// The window notices by itself when the one that delivers is missing.
			if (++ended === SOON_ENDS && !needed && !said && !this.#ending) {
				this.say(`\`${name}\` ends right after its start. The reason is in ${log}.`)
				said = true
			}
			if (!this.#ending) await Bun.sleep(wait)
			wait = Math.min(wait * 2, 30_000)
		}
	}

	/** Enter in the terminal opens the window again, and Ctrl+D there stops the team once the window is closed. */
	async #typed() {
		for await (const _ of console) if (this.#windows.size === 0) this.take({ kind: "open", fresh: false })
		this.#inputEnded = true
		if (this.#windows.size === 0) this.stop()
	}

	/** One window, until it's closed. Whatever goes wrong with it is said, and ends neither the other windows nor the team. */
	async #window(request: Request & { kind: "open" }, password: string) {
		try {
			if (!(await this.#show(request, password))) return
		} catch (problem) {
			await tell(`A window can't be opened.\n\n${(problem as Error).message}`)
		}
		if (this.#ending || this.#windows.size > 0) return
		if (this.#leaves) return this.stop()
		if (desktop) return this.#untilQuiet()
		await costs(password).catch((problem) => console.error(`What the conversations cost can't be read: ${problem.message}`))
		if (this.#inputEnded) return this.stop()
		console.log("The team keeps working. Enter opens the window again, Ctrl+C stops the team.")
	}

	/** Shows a window until it's closed, and says it when it crashed. False when it was closed because the team ends. */
	async #show(request: Request & { kind: "open" }, password: string) {
		// The user may have given the team a token since (`setup/accounts.ts`).
		if (this.#noGitHub && (await hasGitHub(password))) this.#noGitHub = undefined
		const written = this.#log()
		const says = this.#says
		const output = written ?? "ignore"
		let child: Bun.Subprocess<"pipe", number | "ignore", number | "ignore">
		let code: number
		let errors: string
		try {
			child = Bun.spawn(["projectile-committing", ...(request.fresh ? ["--new"] : []), project], {
				env: {
					...process.env,
					PROJECTILE_COMMITTING_GITHUB_TOKEN: undefined,
					PROJECTILE_COMMITTING_PASS_TOKEN: undefined,
					OPENCODE_SERVER_URL: url,
					...BY_INPUT,
					XDG_ACTIVATION_TOKEN: request.token,
					// With these it knows when this process is gone, and whether there is another team.
					PROJECTILE_COMMITTING_TEAM: String(process.pid),
					PROJECTILE_COMMITTING_CONTROL: control,
					PROJECTILE_COMMITTING_SAYS: says,
					PROJECTILE_COMMITTING_NO_GITHUB: this.#noGitHub,
					PROJECTILE_COMMITTING_SETUP: setup,
					PROJECTILE_COMMITTING_ASKS: String(ASKS),
				},
				// Not a pipe: that ends with this process, and a window that can't write then would end too, with what was written in it.
				// The last is one: the team asks the window to close there.
				stdio: ["pipe", output, output, "pipe"],
				detached: true,
			})
			tellPassword(child, password)
			this.#says = undefined
			this.#windows.add(child)
			this.#starting?.end()
			const stays = setTimeout(hasStarted, STAYS_MS)
			code = await child.exited
			clearTimeout(stays)
			if (code === 0 || code === RESTARTS) hasStarted()
			errors = written === undefined ? "" : lastWords(written)
		} finally {
			if (written !== undefined) closeSync(written)
		}
		if (errors) console.error(errors)
		// Closed by `run`, because the team ends.
		if (!this.#windows.delete(child)) return false
		if (code === RESTARTS) {
			this.restarts = true
			// It asked about terminals itself. The others may be asked already.
			if (!this.#leaves || this.#windows.size === 0) this.leave(true)
			return false
		}
		// A window that crashed doesn't end the work of the agents. Signing out ends a window too, maybe before this process.
		const ended = child.signalCode !== null && ENDS.includes(child.signalCode)
		if (code !== 0 && !ended && first) {
			// The version before comes back, and says it.
			this.#end.reject(new Problem("Its window stopped with an error."))
			return false
		}
		if (code !== 0 && !ended) await tell(`The window stopped with an error.${desktop ? `\n\n${errors}` : ""}`)
		return true
	}

	/** Has the next window say this too. */
	say(what: string) {
		this.#says = [this.#says, what].filter(Boolean).join(" ")
	}

	/** A file for what a window writes. Without one the window opens too, and the first one says it. */
	#log() {
		try {
			return windowLog()
		} catch (problem) {
			const why = `What a window writes when it crashes can't be kept: ${(problem as Error).message}`
			if (!this.#logless) {
				console.error(why)
				this.say(why)
			}
			this.#logless = true
		}
	}

	/** Stops a team without a window when its agents and the commands they left running are done, because nothing on the
	 * screen shows that it runs. */
	async #untilQuiet() {
		if ((await this.works()) === "works") await notify("The team keeps working", "Open Projectile Committing again to see it.")
		/** Since when the agents rest, and since when the server doesn't say whether they do. */
		let rest = Date.now()
		let silent: number | undefined
		let told = false
		while (this.#windows.size === 0) {
			// The user is asked something.
			if (this.#asksAgain) rest = Date.now()
			if (Date.now() - rest >= QUIET_MS) return this.stop()
			await Bun.sleep(1000)
			const works = await this.works()
			// They may work, so the team stays. When the server is gone, the team ends for that reason.
			if (works !== "rests") rest = Date.now()
			silent = works === "unknown" ? (silent ?? Date.now()) : undefined
			if (silent === undefined || told || Date.now() - silent < SILENT_MS || this.#windows.size > 0) continue
			told = true
			await notify("The team's server doesn't answer", "So it isn't known whether agents still work, and the team keeps running. Open Projectile Committing to look, or stop the team with `bun start stop` in its folder.", "--urgency=critical")
		}
	}

	/** Stops the team, unless something is at work and the user wants it to go on. */
	async #asksToStop(token?: string) {
		// The second time.
		if (this.waits()) return this.stop()
		const password = this.#password
		// The server isn't ready, so nobody can have begun.
		if (password === undefined || this.#gaveUp || Date.now() < this.#stopsUntil) return this.leave()
		let works: string[]
		try {
			works = await atWork(password)
		} catch (problem) {
			console.error(`What is at work can't be read: ${(problem as Error).message}`)
			works = ["Something may be at work, but the server doesn't say what"]
		}
		if (works.length === 0) return this.leave()
		// One that is open already may be behind other windows.
		this.#question?.kill()
		let question: Bun.Subprocess
		let code: number | string
		try {
			question = Bun.spawn(["projectile-committing", "--stop", ...works], {
				env: { ...process.env, PROJECTILE_COMMITTING_GITHUB_TOKEN: undefined, PROJECTILE_COMMITTING_PASS_TOKEN: undefined, XDG_ACTIVATION_TOKEN: token },
				stdio: ["ignore", "ignore", "inherit"],
			})
			this.#question = question
			code = await question.exited
			// Another one asks now, or the team ends.
			if (this.#question !== question || this.#ending) return
			this.#question = undefined
			// Ctrl+C ended it.
			if (this.waits()) return
		} catch (problem) {
			code = (problem as Error).message
		}
		if (code === STOPS) return this.leave(true)
		if (code === 0) return
		console.error(`The question whether to stop ended with ${code}.`)
		this.#stopsUntil = Date.now() + SURE_MS
		await notify("The team keeps working", `Something is at work, and the window that asks about it doesn't open. To stop the team all the same, choose "Stop the team" again within a minute.`, "--urgency=critical")
	}

	/** Whether the team ends some time after the window with the process `asks` is closed. When it doesn't, that window closes
	 * now. Another one that is closed at the same moment is the last one then, although the first is still there. */
	endsWith(asks: number) {
		if (this.#leaves) {
			// One window asks about what runs in terminals, not each of them.
			const asked = this.#leaves.terminals
			this.#leaves.terminals = true
			return !asked
		}
		if (!desktop && !this.#inputEnded) return false
		const stays = (window: Bun.Subprocess) => window.pid !== asks && Date.now() - (this.#leaving.get(window) ?? 0) >= LEAVES_MS
		if (![...this.#windows].some(stays)) return true
		for (const window of this.#windows) if (window.pid === asks) this.#leaving.set(window, Date.now())
		return false
	}

	/** What the agents and the commands that they left running are at. */
	async works(): Promise<Work> {
		const password = this.#password
		// The server isn't ready, so nobody can have begun.
		if (password === undefined || this.#gaveUp) return "rests"
		try {
			// First the commands: one that ends in between wakes its agent.
			const commands = await ask<unknown[]>("shell", password, AbortSignal.timeout(ANSWER_MS))
			const agents = await ask<Record<string, unknown>>("session/active", password, AbortSignal.timeout(ANSWER_MS))
			return commands.length > 0 || Object.keys(agents).length > 0 ? "works" : "rests"
		} catch (problem) {
			console.error(`Whether the agents work can't be read: ${(problem as Error).message}`)
			return "unknown"
		}
	}
}

/** A file for what a window writes, such as why it crashed. Those of the last windows stay, and those of windows that are
 * open, also when their team is gone. */
function windowLog() {
	mkdirSync(join(home, "logs"), { recursive: true, mode: 0o700 })
	// As the system names it, also when the home folder is reached through a link.
	const folder = realpathSync(join(home, "logs"))
	const before = readdirSync(folder).filter((name) => name.startsWith("window-")).sort()
	const old = before.slice(0, -(WINDOW_LOGS - 1)).map((name) => join(folder, name))
	if (old.length > 0) {
		const open = outputs()
		for (const path of old) if (!open.has(path)) rmSync(path, { force: true })
	}
	// The time first, so that the names are in order. It is read from here too, so that it doesn't matter who deletes it.
	return openSync(join(folder, `window-${new Date().toISOString().replace(/[:.]/g, "-")}-${crypto.randomUUID().slice(0, 4)}.log`), "wx+", 0o600)
}

/** Where the programs of this user write to. */
function outputs() {
	const found = new Set<string>()
	for (const pid of readdirSync("/proc")) {
		if (!/^\d+$/.test(pid)) continue
		try {
			found.add(readlinkSync(`/proc/${pid}/fd/1`))
		} catch {
			// It just ended, or is another user's.
		}
	}
	return found
}

/** The end of a log, or nothing when it can't be read: whoever takes the log away still has to hear what went wrong. */
function lastLines(path: string) {
	try {
		const file = openSync(path, "r")
		try {
			return lastWords(file)
		} finally {
			closeSync(file)
		}
	} catch {
		return ""
	}
}

/** The end of what a window wrote, or why that can't be read. */
function lastWords(file: number) {
	try {
		const end = Buffer.alloc(ERRORS)
		const length = readSync(file, end, 0, ERRORS, Math.max(0, fstatSync(file).size - ERRORS))
		return Bun.stripANSI(end.toString("utf8", 0, length)).trim()
	} catch (problem) {
		return `What it wrote can't be read: ${(problem as Error).message}`
	}
}

function needOpenCode() {
	if (!existsSync(opencode)) throw new Problem("OpenCode isn't installed here. Run `bun install` in this folder first.")
}

/** Brings a window to the front that hears on its input that the user clicked on the icon again. */
function front(window: Bun.Subprocess<"pipe", "ignore", "inherit">) {
	window.stdin.write('"front"\n')
	window.stdin.flush()
}

/** A link to a disk that isn't connected looks like nothing, and nothing could be put there. */
function leads(path: string) {
	if (!existsSync(path) && lstatSync(path, { throwIfNoEntry: false })?.isSymbolicLink())
		throw new Problem(`${path} leads to ${readlinkSync(path)}, and that isn't there. Connect its disk, then try again.`)
}

/** Fails in words when nothing can be written where the app and its server write. */
function writable(bytes?: number) {
	room(home, bytes)
	room(ownTemporary(), bytes)
}

function need(program: string, advice: string) {
	if (!Bun.which(program)) throw new Problem(`\`${program}\` isn't installed. ${advice}`)
}

/** The team's own GitHub token, never the one that `gh` is signed in with. Without one the team works, and nobody can push or merge. */
async function token(patience: Patience): Promise<{ found?: string; says?: string }> {
	const given = process.env.PROJECTILE_COMMITTING_GITHUB_TOKEN
	if (given) return { found: given }
	const without = (why: string) => {
		const says = `Agents can't push or merge yet: ${why} Everything else works. The page "Set up" of the app gets one.`
		console.error(says)
		return { says }
	}
	if (!Bun.which("pass-cli")) return without("the token for GitHub is read from Proton Pass with `pass-cli`, and that isn't installed.")
	try {
		const found = (await run(["pass-cli", "item", "view", TOKEN], { capture: true, signal: patience.signal })).trim()
		return /^(github_pat|ghp|ghs)_\w+$/.test(found) ? { found } : without(`${TOKEN} doesn't hold a GitHub token.`)
	} catch (problem) {
		return without(`the token for GitHub can't be read. ${patience.why(problem)}`)
	}
}

/** The agents' own token for Proton Pass, with which they read the secrets of projects and only those. It is for the plugin in config/setups, which keeps it from every command. Without one
 * the team works, and a project with secrets says what is missing (config/setups/secrets.ts). `agents` is what Proton Pass lists of
 * all agents, with the days on which their tokens end: only the user's own sign-in can ask for that, and it is used for nothing
 * else than what stands here and in `Secrets.check`. */
async function passToken(patience: Patience): Promise<{ found?: string; agents?: string; says?: string }> {
	const given = process.env.PROJECTILE_COMMITTING_PASS_TOKEN
	if (given) return { found: given }
	if (!Bun.which("pass-cli")) return {}
	let needed = true
	/** Says it in the window too, but only when a project has secrets: without any, nothing is missing. */
	const without = (why: string) => {
		const says = `Projects can't use secrets: ${why} The page "Environment" says under "Secrets" what to do.`
		console.error(says)
		return needed ? { says } : {}
	}
	try {
		const { agents_token: place, general, projects } = new SetupFile().setups()
		needed = [general, ...Object.values(projects)].some(({ secrets }) => Object.keys(secrets).length > 0)
		// The page for all projects says where it is.
		const found = (await run(["pass-cli", "item", "view", place], { capture: true, signal: patience.signal })).trim()
		if (/^(PROTON_PASS_PERSONAL_ACCESS_TOKEN=)?pst_\S+$/.test(found)) {
			const agents = await run(["pass-cli", "agent", "list", "--output", "human"], { capture: true, limit: DAY_MS, signal: patience.signal }).catch((problem) => {
				if (patience.over?.aborted) throw problem
				// Only the page needs it, and says when the day isn't known.
				return undefined
			})
			return { found, agents }
		}
		return without(`${place} doesn't hold a token of \`pass-cli agent create\`.`)
	} catch (problem) {
		return without(`their token for Proton Pass can't be read. ${patience.why(problem)}`)
	}
}

/** The user's name and email address, which the team's commits carry. */
async function gitAuthor() {
	const author = await readAuthor(here)
	const missing = [
		...(author.name ? [] : [{ what: "name", command: 'git config --global user.name "Your name"' }]),
		...(author.email ? [] : [{ what: "email address", command: "git config --global user.email you@example.com" }]),
	]
	if (missing.length > 0) {
		const [what, commands] = [missing.map(({ what }) => what).join(" and "), missing.map(({ command }) => command).join("\n")]
		throw new Problem(`Git doesn't know your ${what} yet, and the team's commits carry it. Run this in a terminal with your own values, then open the app again:\n\n${commands}`)
	}
	return author
}

/** What the server and the commands of its agents get. */
async function environment(token: string | undefined, password: string, author: { name: string; email: string }): Promise<Env> {
	// The team's git signs in with the token only, so it can't use the SSH keys and saved sign-ins of this computer.
	const gitconfig = join(home, "gitconfig")
	writeFileSync(
		gitconfig,
		`[user]\n\tname = ${JSON.stringify(author.name)}\n\temail = ${JSON.stringify(author.email)}\n` +
			"[credential]\n\thelper =\n\thelper = !gh auth git-credential\n" +
			'[url "https://github.com/"]\n\tinsteadOf = git@github.com:\n',
	)
	const given = marked({
		OPENCODE_CONFIG_DIR: join(import.meta.dir, "config"),
		// The working copy holds what a builder wrote. A config file in it could hand a role the tools of another one.
		OPENCODE_CONFIG_PROJECT_DISABLE: "1",
		// Apart from the OpenCode that is used for other things here: its own conversations, sign-ins and settings.
		XDG_DATA_HOME: join(home, "data"),
		XDG_STATE_HOME: join(home, "state"),
		OPENCODE_SERVER_PASSWORD: password,
		// Work goes only to the providers that were connected on purpose.
		OPENCODE_DISABLE_FREE_MODELS: "1",
		GH_TOKEN: token,
		GH_CONFIG_DIR: join(home, "gh"),
		GH_PROMPT_DISABLED: "1",
		GIT_CONFIG_GLOBAL: gitconfig,
		GIT_TERMINAL_PROMPT: "0",
		PROJECTILE_COMMITTING_GITHUB_TOKEN: undefined,
		PROJECTILE_COMMITTING_PASS_TOKEN: undefined,
		GITHUB_TOKEN: undefined,
		SSH_AUTH_SOCK: undefined,
		// With a key here, Claude Code would bill the key instead of the subscription.
		ANTHROPIC_API_KEY: undefined,
	})
	return { ...process.env, ...forTests(), ...given }
}

const TAKEN = `Something already runs on ${url}. If a team or \`bun start connect\` is open in a terminal, end it there with Ctrl+C. After a crash, \`fuser -k ${PORT}/tcp\` ends the server that it left behind.`

class Stopped extends Problem {}

/** Why the server ended by itself. Somebody can have taken the port right before it did. */
function stopped() {
	return new Stopped(lastLines(log).includes(`Is port ${PORT} in use?`) ? TAKEN : `The server stopped. Its log is in ${log}`)
}

/** Waits for it, but not for long. */
const soon = (what: Promise<unknown>) => Promise.race([what, Bun.sleep(500)])

/** Tells the program that delivers how the server is, and that one tells the windows (`crates/delivery/src/windows.rs`). */
async function sayServer(server: "ended" | "back" | "given_up" | "fails") {
	const { near, close } = place(join(home, "delivery.sock"))
	const socket = reach(near)
	const said = new Promise<void>((resolve, reject) => {
		socket.on("error", reject)
		socket.end(`${JSON.stringify({ server })}\n`, resolve)
	})
	try {
		await Promise.race([said, Bun.sleep(1000).then(() => Promise.reject(new Error("no answer")))])
	} catch (problem) {
		// The windows say themselves that nobody answers.
		console.error(`The windows can't be told about the server: ${(problem as Error).message}`)
	} finally {
		socket.destroy()
		close()
	}
}

/** Gives a server that was started again the tokens that the user saved since the start. */
async function renew(password: string, signal: AbortSignal) {
	try {
		const patience = new Patience(signal)
		const { found: github } = await token(patience)
		if (github) await giveToken("take_github_token", { token: github }, password, signal)
		const { found, agents } = await passToken(patience)
		if (found) await handOver({ token: found, ...(agents !== undefined && { agents }) }, password, signal)
	} catch (problem) {
		if (!signal.aborted) console.error(`Tokens that were saved since the start may be missing: ${(problem as Error).message}`)
	}
}

/** How long the server of a team that was just killed may take to end. */
const PORT_MS = 5000

/** Makes sure that no other program has the port. It isn't asked anything, because it may never answer. */
async function free(signal?: AbortSignal) {
	for (const end = Date.now() + PORT_MS; !(await isFree()); await Bun.sleep(100)) {
		signal?.throwIfAborted()
		if (Date.now() > end) throw new Problem(TAKEN)
	}
	signal?.throwIfAborted()
}

function isFree(): Promise<boolean> {
	return new Promise((resolve, reject) => {
		const server = createServer()
		server.on("error", (problem: NodeJS.ErrnoException) => (problem.code === "EADDRINUSE" ? resolve(false) : reject(problem)))
		server.listen(PORT, "127.0.0.1", () => server.close(() => resolve(true)))
	})
}

/** Waits a moment for the tracker, so that agents have its tools from their first message on. Whether it came. Without it the
 * team works too: the window says what doesn't, and the agents get the tools when it comes. */
async function tracked(signal: AbortSignal) {
	if (!Bun.which("projectile-committing-tracker")) return false
	const end = Date.now() + TRACKER_MS
	while (Date.now() < end) {
		signal.throwIfAborted()
		try {
			const access = JSON.parse(readFileSync(join(home, "tracker.json"), "utf8")) as { url: string }
			const patience = AbortSignal.any([AbortSignal.timeout(ANSWER_MS), signal])
			const health = (await (await fetch(`${access.url}/v1/health`, { signal: patience })).json()) as { program?: string }
			if (health.program === "projectile-committing-tracker") return true
		} catch {
			// It isn't there yet. Whatever else is wrong is in the log.
		}
		await Bun.sleep(50)
	}
	return false
}

/** Asks a program to end, and makes it end when it doesn't, such as a server on a full disk. */
async function end(program: Bun.Subprocess | undefined) {
	if (!program) return
	program.kill()
	const late = setTimeout(() => program.kill("SIGKILL"), END_MS)
	await program.exited
	clearTimeout(late)
}

/** `again`: what the one before said stays. */
function serve(env: Env, again: boolean) {
	const output = openSync(log, again ? "a" : "w", 0o600)
	// When this process is killed, the system ends the server too. Nobody else knows its password, and it would be in the
	// way of the next team. `setpriv` comes with util-linux, so with every Linux that has a desktop.
	need("setpriv", "Install it with `sudo dnf install util-linux`.")
	return Bun.spawn(["setpriv", "--pdeathsig", "TERM", ...started([opencode, "serve", "--print-logs", "--hostname", "127.0.0.1", "--port", String(PORT)])], {
		cwd: project,
		env: inFront(env),
		stdin: "ignore",
		stdout: output,
		stderr: output,
		detached: true,
	})
}

/** What a stop would cut off, in words for the user: where agents work, where they left commands running, and what the user
 * runs in terminals. No command stands there whole, because it can hold a password. */
async function atWork(password: string) {
	const patience = AbortSignal.timeout(TELLS_MS)
	const commands = await ask<{ metadata: { sessionID?: string } }[]>("shell", password, patience)
	const active = Object.keys(await ask<Record<string, unknown>>("session/active", password, patience))
	const of = async (words: string, session?: string) => (session === undefined ? words : `${words}, in #${await nameOf(session, password, patience)}`)
	const lines = await Promise.all([
		...active.map((session) => of("An agent", session)),
		...commands.map(({ metadata }) => of("A command that an agent left running", metadata.sessionID)),
	])
	// The threads of a conversation have its name.
	return [...new Set(lines), ...inTerminals(home).map((program) => `${program}, in a terminal`)]
}

/** The name of the conversation that `session` belongs to: a thread has it from the one that started it. */
async function nameOf(session: string, password: string, signal: AbortSignal) {
	let info: { title: string; parentID?: string }
	do info = await ask(`session/${session}`, password, signal)
	while (info.parentID !== undefined && (session = info.parentID))
	// More than this no window shows, and a program takes only so much.
	return info.title.trim().slice(0, 200) || "New conversation"
}

async function ask<T>(path: string, password: string, signal?: AbortSignal): Promise<T> {
	const query = new URLSearchParams({ "location[directory]": project })
	const response = await fetch(`${url}/api/${path}?${query}`, {
		signal,
		headers: { authorization: `Basic ${btoa(`opencode:${password}`)}` },
	})
	if (!response.ok) throw new Error(`The server answered ${response.status} to ${path}: ${await response.text()}`)
	return ((await response.json()) as { data: T }).data
}

/** Gives the plugin for setups the agents' token for Proton Pass. Not in the server's surroundings, which every MCP server gets
 * too, and in no file. The plugin keeps it in memory. */
function handOver(input: { token: string; agents?: string }, password: string, signal: AbortSignal) {
	return giveToken("take_sign_in", input, password, signal)
}

/** Gives the plugin for setups a token by one of its methods. */
async function giveToken(method: "take_sign_in" | "take_github_token", input: object, password: string, signal: AbortSignal) {
	const query = new URLSearchParams({ "location[directory]": project })
	const end = Date.now() + ANSWER_MS
	let response: Response
	do {
		response = await fetch(`${url}/api/rpc/projectile-committing.setups/${method}?${query}`, {
			method: "POST",
			signal: AbortSignal.any([AbortSignal.timeout(ANSWER_MS), signal]),
			headers: { authorization: `Basic ${btoa(`opencode:${password}`)}`, "content-type": "application/json" },
			body: JSON.stringify({ input }),
		})
		if (response.ok) return
		// The plugin still starts in this folder.
		if (((await response.json().catch(() => ({}))) as { type?: string }).type !== "rpc.unavailable") break
		await Bun.sleep(100)
	} while (Date.now() < end)
	const what = method === "take_sign_in" ? "agents' token for Proton Pass" : "token for GitHub"
	throw new Problem(`The server didn't take the ${what}. It answered ${response.status}. Its log is in ${log}`)
}

/** Whether the server has a token for GitHub now. When it doesn't say so, it is taken for not. */
async function hasGitHub(password: string) {
	const query = new URLSearchParams({ "location[directory]": project })
	try {
		const response = await fetch(`${url}/api/rpc/projectile-committing.setups/version?${query}`, {
			method: "POST",
			signal: AbortSignal.timeout(ANSWER_MS),
			headers: { authorization: `Basic ${btoa(`opencode:${password}`)}`, "content-type": "application/json" },
			body: JSON.stringify({ input: {} }),
		})
		return ((await response.json()) as { output?: { github?: boolean } }).output?.github === true
	} catch {
		return false
	}
}

/** Waits for the server, and makes sure that it has the roles and their tools. OpenCode itself starts without them. */
async function ready(server: Bun.Subprocess, password: string, signal?: AbortSignal) {
	const end = Date.now() + READY_MS
	let last: unknown
	let looked = Date.now()
	while (Date.now() < end) {
		signal?.throwIfAborted()
		if (Date.now() - looked > 2000) {
			// It would never be, and only its log would say why.
			writable(SOME)
			looked = Date.now()
		}
		const patience = AbortSignal.any([AbortSignal.timeout(ANSWER_MS), ...(signal ? [signal] : [])])
		if (server.exitCode !== null) throw stopped()
		try {
			const agents = await ask<{ id: string }[]>("agent", password, patience)
			const roles = ROLES.filter((role) => !agents.some((agent) => agent.id === role))
			const plugins = await ask<{ id?: string; state: { status: string; error?: string } }[]>("plugin", password, patience)
			const failed = plugins.find((plugin) => plugin.state.status === "failed")
			if (failed) throw new Problem(`A plugin of the team doesn't load: ${failed.state.error}\nThe log is in ${log}`)
			const tools = PLUGINS.filter((id) => !plugins.some((plugin) => plugin.id === id))
			if (roles.length === 0 && tools.length === 0) return
			last = `These roles and plugins aren't loaded: ${[...roles, ...tools].join(", ")}.`
		} catch (problem) {
			if (problem instanceof Problem) throw problem
			last = problem
		}
		await Bun.sleep(250)
	}
	throw new Problem(`The server isn't ready after ${READY_MS / 60_000} minutes. ${last}\nIts log is in ${log}`)
}

/** What each conversation has cost. A subscription shows as 0. */
async function costs(password: string) {
	const sessions = await ask<{ agent?: string; title?: string; cost: number }[]>("session", password)
	for (const session of sessions)
		console.log(`$${session.cost.toFixed(2).padStart(6)}  ${(session.agent ?? "").padEnd(12)} ${session.title ?? ""}`)
}

interface RunOptions {
	cwd?: string
	env?: Env
	capture?: boolean
	limit?: number
	signal?: AbortSignal
	/** The program starts others, and `signal` ends them too. It can't ask anything in the terminal then. */
	group?: boolean
}

async function run(command: string[], options: RunOptions) {
	options.signal?.throwIfAborted()
	// Without a signal, Ctrl+C in the terminal has to reach the program.
	const group = options.group === true && options.signal !== undefined
	const child = Bun.spawn(command, {
		cwd: options.cwd,
		signal: group ? undefined : options.signal,
		detached: group,
		env: options.env ?? process.env,
		stdin: "inherit",
		stdout: options.capture ? "pipe" : "inherit",
		stderr: desktop ? "pipe" : "inherit",
		timeout: options.limit,
	})
	if (group) options.signal?.addEventListener("abort", () => child.exitCode ?? child.signalCode ?? process.kill(-child.pid))
	const [found, errors] = await Promise.all([
		child.stdout ? new Response(child.stdout).text() : "",
		child.stderr ? output(child.stderr) : "",
	])
	if ((await child.exited) === 0) return found
	const name = `\`${command.slice(0, 3).join(" ")}\``
	const what = child.signalCode === "SIGTERM" ? `${name} took too long.` : `${name} failed.`
	const signIn = command[0] === "pass-cli" ? "\nIf Proton Pass is signed out, run `pass-cli login` in a terminal and try again." : ""
	throw new Problem(`${what}${signIn}${errors && `\n\n${errors}`}`)
}

/** Passes a program's error output on, and returns the end of it. */
async function output(stream: ReadableStream<Uint8Array>) {
	const decoder = new TextDecoder()
	let end = ""
	for await (const part of stream) {
		process.stderr.write(part)
		end = (end + decoder.decode(part, { stream: true })).slice(-ERRORS)
	}
	return Bun.stripANSI(end).trim()
}

/** Shows a message where the person looks: in the terminal, or in a window of its own. With `again`, that one has a button to try
 * it again. Returns whether the user wants that. */
async function tell(message: string, again = false) {
	console.error(message)
	// The version before says it, and nobody waits for a window here.
	if (!desktop || first) return false
	const code = await codeOf(["projectile-committing", "--problem", message, ...(again ? ["--again"] : [])])
	if (again && code === TRIES) return true
	// What keeps the team's window from opening may keep this one from opening too.
	if (code !== 0) await notify("Projectile Committing has a problem", message, "--urgency=critical")
	return false
}

async function notify(title: string, text: string, ...options: string[]) {
	const command = ["notify-send", "--app-name=Projectile Committing", "--icon=dev.witoldwozniak.projectile-committing", ...options, "--", title, text]
	const code = await codeOf(command)
	if (code !== 0) console.error(`notify-send failed with ${code}: ${title}. ${text}`)
}

/** How a program that shows a message ended, or why it didn't start: a message that can't be shown ends nothing. */
async function codeOf(command: string[], signal?: AbortSignal) {
	try {
		return await Bun.spawn(command, { stdout: "ignore", signal, env: { ...process.env, PROJECTILE_COMMITTING_SETUP: setup } }).exited
	} catch (problem) {
		return (problem as Error).message
	}
}

while (true) {
	try {
		await main(process.argv.slice(2))
		process.exit(0)
	} catch (problem) {
		const words = inWords(problem, home) ?? (problem instanceof Problem ? problem.message : undefined)
		if (words === undefined && !desktop) throw problem
		const asksToOpen = !["stop", "connect"].some((command) => process.argv.includes(command))
		if (!(await tell(words ?? `Something went wrong that this app didn't expect.\n\n${(problem as Error).stack ?? problem}`, asksToOpen))) process.exit(1)
	}
}
