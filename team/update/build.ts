// Builds an update with the installer of the new version, beside the app that is in use.

import { closeSync, existsSync, lstatSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync, writeSync } from "node:fs"
import { dirname, join } from "node:path"
import { PLAIN } from "../config/setups/ours.ts"
import { missing, plan, type Computer } from "../needs.ts"
import { Problem } from "../problem.ts"
import { built, places } from "../versions.ts"
import { isCommit, mustHavePassed, type GitHub } from "./github.ts"
import { fetchSource, GIT, type Run } from "./source.ts"
import { getTools, tidyTools, toolVariables, type Sources } from "./tools.ts"

/** How far it is. */
export interface Step {
	step: number
	of: number
	/** What it does. */
	says: string
	/** So many of the parts of this step are done. */
	done?: number
	total?: number
}

/** What everything of an update needs from outside. The tests have their own. */
export interface World {
	home: string
	computer: Computer
	env: Record<string, string | undefined>
	github: GitHub
	/** Another place to fetch from, other installers and other programs of the system, only for the tests. */
	address?: string
	sources?: Sources
	system?: string
}

export const folders = (home: string) => ({
	source: join(home, "update/source"),
	log: join(home, "update/update.log"),
	took: join(home, "update/took.json"),
})

/** What a build needs of the user's variables. Any other could have it build something else, such as a wrapper of Cargo. The home,
 * and with it all settings, is one of its own (`tools.ts`). */
const TAKES = ["USER", "LOGNAME", "LANG", "LC_ALL", "http_proxy", "https_proxy", "no_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "ALL_PROXY", "SSL_CERT_FILE", "SSL_CERT_DIR", "NODE_EXTRA_CA_CERTS"]

/** So much of what a program wrote is looked through when it failed. */
const LAST = 20_000
/** What one build leaves is under 2 GB, and the next one writes over most of it. Only what other versions of its libraries leave
 * adds up, and beyond this all of it goes. */
const MOST = 5e9
/** How long a program may take to end when the user stops the build. */
const END_MS = 5000

/** One build. */
export class Build {
	#child: Bun.Subprocess | undefined
	#stopped = false
	/** Variables that are known only once the source is there. */
	#more: Record<string, string> = {}

	constructor(
		readonly world: World,
		readonly most = MOST,
	) {}

	/** Ends it. What was built is kept, and the next build goes on from there. */
	async stop() {
		this.#stopped = true
		const child = this.#child
		if (!child || child.exitCode !== null || child.signalCode !== null) return
		const end = (signal: NodeJS.Signals) => {
			try {
				process.kill(-child.pid, signal)
			} catch {
				// Its last program has just ended.
			}
		}
		end("SIGTERM")
		const late = setTimeout(() => end("SIGKILL"), END_MS)
		await child.exited
		clearTimeout(late)
	}

	/** Leaves the version `commit` waiting for the next start of the app. Throws a {@link Problem} with what to say. */
	async run(commit: string, say: (step: Step) => void) {
		const { home, computer, github, address } = this.world
		if (!isCommit(commit)) throw new Problem("That is no commit.")
		const { source, log, took } = folders(home)
		mkdirSync(join(home, "update"), { recursive: true, mode: 0o700 })
		const file = openSync(log, "w", 0o600)
		const began = Date.now()
		try {
			const lacks = missing(computer, false)
			if (lacks) throw new Problem(lacks)
			const { tooLittle } = plan(computer, join(source, "target"), hasPhone(home), true)
			if (tooLittle) throw new Problem(`The disk is too full. ${tooLittle}`)
			const first = !existsSync(join(source, "target/release/projectile-committing"))
			// Those of the installer, and this one.
			let step: Step = { step: 1, of: hasPhone(home) ? 6 : 5, says: "Getting the new version from GitHub" }
			say(step)
			// What was found may be a while ago.
			await mustHavePassed(commit, github)
			const run: Run = (command, cwd) => this.#start(command, cwd, file, () => {})
			await fetchSource(source, commit, built(places(home).app)?.commit, run, address)
			say((step = { ...step, step: 2, says: "Getting what it is built with" }))
			this.#more = await getTools(join(home, "update"), source, computer, run, this.world.sources)
			const { code } = await this.#start([process.execPath, ...PLAIN, join(source, "team/install.ts"), "--next"], "/", file, (line) => {
				const next = progress(line, step)
				if (next) say((step = next))
			})
			if (code !== 0) throw new Problem(reason(readFileSync(log, "utf8").slice(-LAST)))
			if (built(places(home).next)?.commit !== commit) throw new Problem("The build ended well, but the new version isn't there.")
			this.#tidies(join(source, "target"))
			tidyTools(join(home, "update"), this.#more.RUSTUP_TOOLCHAIN!)
			writeFileSync(took, JSON.stringify({ ...tookBefore(home), [first ? "first" : "again"]: Date.now() - began }))
		} catch (problem) {
			if (this.#stopped) throw new Problem("Stopped. What was built is kept, so the next time goes on from there.")
			if (!(problem instanceof Problem)) throw problem
			writeSync(file, `\n${problem.message}\n`)
			throw problem
		} finally {
			closeSync(file)
		}
	}

	/** Removes what was built, when that is too much. The next build says that it takes as long as the first one. */
	#tidies(target: string) {
		// A link would lead to somebody else's files.
		if (!lstatSync(target, { throwIfNoEntry: false })?.isDirectory()) return
		const { exitCode, stdout } = Bun.spawnSync(["du", "--summarize", "--bytes", target], { stdio: ["ignore", "pipe", "ignore"] })
		if (exitCode === 0 && Number.parseInt(stdout.toString()) > this.most) rmSync(target, { recursive: true, force: true })
	}

	/** Runs a program and all that it starts behind everything else that the computer does. */
	async #start(command: string[], cwd: string, log: number, hear: (line: string) => void) {
		if (this.#stopped) throw new Problem("Stopped.")
		const { home, env: users, system } = this.world
		const env = { ...Object.fromEntries(TAKES.map((name) => [name, users[name]])), ...GIT, ...toolVariables(join(home, "update"), dirname(dirname(dirname(home))), system), ...this.#more }
		// The last one ends it with this process, which a crash of the window can end.
		const child = Bun.spawn(["nice", "-n", "19", "ionice", "-c", "3", "setpriv", "--pdeathsig", "TERM", ...command], { cwd, env, stdio: ["ignore", "pipe", "pipe"], detached: true })
		this.#child = child
		const read = async (stream: ReadableStream<Uint8Array>) => {
			const decoder = new TextDecoder()
			let [all, line] = ["", ""]
			for await (const part of stream) {
				const text = decoder.decode(part, { stream: true })
				all += text
				const lines = (line + text).split(/\r\n|\n|\r/)
				line = lines.pop()!
				for (const each of lines.map((line) => Bun.stripANSI(line))) {
					hear(each)
					// Cargo says how far it is many times a second.
					if (!GOES_ON.test(each)) writeSync(log, `${each}\n`)
				}
			}
			if (line) writeSync(log, `${Bun.stripANSI(line)}\n`)
			return all
		}
		const [out, errors] = await Promise.all([read(child.stdout), read(child.stderr)])
		return { code: await child.exited, out, errors }
	}
}

export const hasPhone = (home: string) => existsSync(join(places(home).app, "bin/projectile-committing-phone"))

export function tookBefore(home: string): { first?: number; again?: number } {
	const { took } = folders(home)
	return existsSync(took) ? JSON.parse(readFileSync(took, "utf8")) : {}
}

/** How long the next build takes, as far as that is known. */
export function takes({ home }: World): string {
	const { source } = folders(home)
	const minutes = (ms: number) => Math.max(1, Math.round(ms / 60_000))
	const { again } = tookBefore(home)
	if (!existsSync(join(source, "target/release/projectile-committing"))) return "The first update builds everything, which takes 15 minutes to an hour. Later ones are quicker."
	return again === undefined ? "This takes a few minutes, and longer after a bigger change." : `The last one took ${minutes(again)} ${minutes(again) === 1 ? "minute" : "minutes"}.`
}

/** Cargo's line about how far it is. */
const BUILDING = /^\s*Building \[[=> ]*\]\s*(\d+)\/(\d+)/

/** All its lines of that kind, also about a download. */
const GOES_ON = /^\s*[A-Z][a-z]+ \[[=> ]*\]/

/** What a line of the installer means for how far it is. */
export function progress(line: string, now: Step): Step | undefined {
	const step = /^== Step (\d+) of (\d+): /.exec(line)
	// Its first step is the third here: before that come the download and the tools. What the installer calls it stays in the log: that names
	// programs that nobody has to know.
	if (step) return { step: Number(step[1]) + 2, of: Number(step[2]) + 2, says: "Building the app" }
	const parts = BUILDING.exec(line)
	if (!parts || (now.done === Number(parts[1]) && now.total === Number(parts[2]))) return
	return { ...now, done: Number(parts[1]), total: Number(parts[2]) }
}

/** Why the installer failed, from the end of what it wrote. */
function reason(wrote: string) {
	const lines = wrote.trim().split("\n")
	const download = lines.findLast((line) => /^A download.* failed\./.test(line))
	if (download) return download
	const error = lines.find((line) => /^error(\[|:)/.test(line))
	return `The new version couldn't be built.${error ? ` ${error}` : ""}`
}
