// The shell that stands in for the real one (mask.ts), and who gets the secrets from it. It is one small script for all
// commands, with nothing secret in it and no end, because a command can wait for the user's yes for hours.
//
// Whoever starts that script can ask for secrets, an agent of another project too. So the plugin looks at the process that
// asks: OpenCode itself has to have started it, for a command that was announced here, and in the same folder, and not
// twice. And it has to have the key of that call, which is in the way that the path of the script is written: a folder can
// be named again as `/./` and as `//` as often as one likes. OpenCode gets that path before it asks the user, keeps it in its
// memory, and starts it after the yes. So before the yes nobody has the key. An automation never gets it: OpenCode starts its
// command with a shell of its own. It would hand on what is in the variables, so nothing is there.
//
// The values go into a pipe of that very process, so a process that claims to be another one gets nothing.

import { randomBytes } from "node:crypto"
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { open } from "node:fs/promises"
import { homedir, tmpdir } from "node:os"
import { basename, dirname, isAbsolute, join } from "node:path"
import { PLAIN } from "./ours.ts"

/** What a shell gets. */
export interface Handed {
	/** The real one. */
	shell: string
	/** The secrets, by their variables. */
	secrets: Record<string, string>
	/** What else is hidden. The command doesn't get it. */
	hide: string[]
}

/** A command that OpenCode is about to start, maybe after the user's yes. */
export interface Announced {
	command: string
	cwd: string
	/** It is an agent's, and may wait for the user's yes. One that the user runs starts at once. */
	waits: boolean
}

/** The folder's name begins with this, and the guard keeps agents away from it. */
export const PREFIX = "projectile-committing-shells-"
/** The same for the folders in which mask.ts makes its pipes. */
export const PIPE = "projectile-committing-pipe-"
/** The variable in which the script hands on how it was called. */
const CALLED = "PROJECTILE_COMMITTING_CALLED"
/** Where the command runs. */
export const FOLDER = "PROJECTILE_COMMITTING_FOLDER"
/** Variables that are meant for the command only. Until it starts they have a name that begins with `KEPT`. */
const FIRST = /^(LD_\w+|BASH_FUNC_.+|GLIBC_TUNABLES|GCONV_PATH|ENV|BASH_ENV|SHELLOPTS|BASHOPTS|BUN_OPTIONS|BUN_INSPECT_PRELOAD)$/
const KEPT = "PROJECTILE_COMMITTING_KEPT_"
/** Those of them that the script itself keeps from `mask.ts`, when they come under their own names. */
const LEFT = ["BUN_OPTIONS", "BUN_INSPECT_PRELOAD", "LD_PRELOAD", "LD_AUDIT", "LD_LIBRARY_PATH"]

const renamed = <T>(env: Record<string, T>, name: (name: string) => string) => Object.fromEntries(Object.entries(env).map(([old, value]) => [name(old), value]))
/** The variables for a shell of ours. */
export const kept = <T>(env: Record<string, T>) => renamed(env, (name) => (FIRST.test(name) ? KEPT + name : name))
/** Those of them in `env` that aren't the user's own, which are in `base`. */
export const first = (env: Record<string, unknown>, base: Record<string, unknown>) => Object.keys(env).filter((name) => FIRST.test(name) && env[name] !== base[name])
/** The same under their own names again, for the command. */
export const given = <T>(env: Record<string, T>) => renamed(env, (name) => (name.startsWith(KEPT) ? name.slice(KEPT.length) : name))
/** After its call ended well, a command that runs in the background may still be starting. */
const STARTING_MS = 30_000
/** A command that nobody has to say yes to starts at once. */
const AT_ONCE_MS = 60_000

export const quoted = (text: string) => `'${text.replaceAll("'", "'\\''")}'`

/** The same path in one of 2^128 ways to write it. */
function keyed(path: string) {
	const bits = [...randomBytes(16)].flatMap((byte) => Array.from({ length: 8 }, (_, at) => (byte >> at) & 1))
	return `${dirname(path)}/${bits.map((bit) => (bit ? "./" : "/")).join("")}${basename(path)}`
}

export class Shells {
	#folder: string | undefined
	#server: ReturnType<typeof Bun.serve> | undefined
	readonly #waiting = new Set<Announced & { path: string; handed: Handed }>()
	readonly #served = new Set<string>()

	/** `log` hears of each process that asked and got nothing. */
	constructor(readonly log: (said: string) => void = (said) => console.error(`setups: ${said}`)) {}

	/** The path of a shell that behaves like `shell`, adds the secrets to the variables, and hides them in what comes out.
	 * Only the path exactly as it is written here gets anything. `ended` has to be called when the call ended or was refused. */
	announce(shell: string, about: Announced, handed: Omit<Handed, "shell">): { path: string; ended: (well: boolean) => void } {
		const mask = join(import.meta.dir, "mask.ts")
		// It starts in the root folder, and goes to the command's once all of it is loaded. `env` leaves `PWD` as it is.
		// After its first variable `env` takes no option any more.
		const without = LEFT.map((name) => `--unset=${name}`).join(" ")
		const under = LEFT.map((name) => `\${${name}+${KEPT}${name}="$${name}"}`).join(" ")
		const bun = [process.execPath, ...PLAIN, mask].map(quoted).join(" ")
		const script = this.script("shell", basename(shell), `exec /usr/bin/env --chdir=/ ${without} ${under} ${FOLDER}="$(pwd -P)" BUN_BE_BUN=1 PROJECTILE_COMMITTING_SOCKET=${quoted(this.#serving())} ${CALLED}="$0" ${bun} "$@"`)
		const path = keyed(script)
		const waiting = { ...about, path, cwd: realpathSync(about.cwd), handed: { shell: Bun.which(shell) ?? shell, ...handed } }
		this.#waiting.add(waiting)
		const forget = () => this.#waiting.delete(waiting)
		const later = (ms: number) => void setTimeout(forget, ms).unref()
		if (!about.waits) later(AT_ONCE_MS)
		return { path, ended: (well) => (well ? later(STARTING_MS) : void forget()) }
	}

	/** Takes back every path that a text names. When a shell can't be started, OpenCode's error says how it was called, and
	 * an agent reads that. */
	takeBack(text: string) {
		if (text.includes(PREFIX)) for (const one of this.#waiting) if (text.includes(one.path)) this.#waiting.delete(one)
	}

	/** A small program in the folder `set`. */
	script(set: string, name: string, script: string) {
		const path = join(this.folder, set, name)
		if (!existsSync(path)) {
			mkdirSync(join(this.folder, set), { recursive: true, mode: 0o700 })
			writeFileSync(path, `#!/bin/sh\n${script}\n`, { mode: 0o700 })
		}
		return path
	}

	/** Only the user can open it. The system may clean it up while the server runs. */
	get folder() {
		if (!this.#folder || !existsSync(this.#folder)) this.#folder = mkdtempSync(join(tmpdir(), `${PREFIX}${process.pid}-`))
		return this.#folder
	}

	clear() {
		this.#server?.stop(true)
		this.#server = undefined
		if (this.#folder) rmSync(this.#folder, { recursive: true, force: true })
		this.#folder = undefined
	}

	#serving() {
		const path = join(this.folder, "socket")
		if (this.#server && existsSync(path)) return path
		this.#server?.stop(true)
		this.#server = Bun.serve({
			unix: path,
			fetch: async (request) => {
				const asked = new URL(request.url).searchParams
				const [pid, pipe] = [Number(asked.get("pid")), Number(asked.get("pipe"))]
				const found = Number.isInteger(pid) && Number.isInteger(pipe) && pid > 1 ? this.#entitled(pid, pipe) : "it named no process"
				if (typeof found === "string") {
					this.log(`a process asked for the secrets of a command and got nothing: ${found}`)
					return new Response(null, { status: 403 })
				}
				// Into the process that was looked at, whoever asked.
				const into = await open(`/proc/${pid}/fd/${pipe}`, "w")
				// Not waited for: a pipe takes only so much, and the process reads it once it has this answer.
				into.writeFile(JSON.stringify(found)).finally(() => into.close()).catch((problem) => this.log(`a command got its secrets only in part: ${problem.code ?? "it ended"}`))
				return new Response(null, { status: 204 })
			},
		})
		return path
	}

	/** What the process gets, or why it gets nothing. */
	#entitled(pid: number, pipe: number): Handed | string {
		try {
			const { parent, started } = processOf(pid)
			if (parent !== process.pid && !keepers().includes(parent)) return "OpenCode didn't start it"
			const read = (file: string) => readFileSync(`/proc/${pid}/${file}`, "utf8").split("\0")
			const [words, variables] = [read("cmdline"), read("environ")]
			if (!variables.includes(`PROJECTILE_COMMITTING_SOCKET=${join(this.folder, "socket")}`)) return "it isn't the shell of this server"
			// Not into its output, where everybody would read them.
			if (!basename(join(readlinkSync(`/proc/${pid}/fd/${pipe}`), "..")).startsWith(PIPE)) return "it named no pipe of its own"
			const which = `${pid} ${started}`
			if (this.#served.has(which)) return "it had them already"
			const cwd = readlinkSync(`/proc/${pid}/cwd`)
			const found = [...this.#waiting].find((one) => words.includes(one.command) && one.cwd === cwd && variables.includes(`${CALLED}=${one.path}`))
			if (!found) return "it isn't the command that was announced, or that ran already"
			this.#waiting.delete(found)
			this.#served.add(which)
			return found.handed
		} catch (problem) {
			if (["ENOENT", "ESRCH", "EACCES"].includes((problem as NodeJS.ErrnoException).code ?? "")) return "it is gone, or belongs to somebody else"
			throw problem
		}
	}
}

/** Its parent, and when it started: a number of a process can come back. */
function processOf(pid: number) {
	// The name in the second field can hold anything, also spaces and brackets.
	const fields = readFileSync(`/proc/${pid}/stat`, "utf8").replace(/^.*\) /s, "").split(" ")
	return { parent: Number(fields[1]), started: fields[19]! }
}

/** OpenCode starts commands through a program of its own that outlives the server. It writes down who that is in a folder
 * that agents are kept from (packages/core/src/persistent-pty/daemon.ts). */
function keepers(): number[] {
	const set = process.env.XDG_STATE_HOME
	const root = join(set && isAbsolute(set) ? set : join(homedir(), ".local/state"), "opencode/pty")
	if (!existsSync(root)) return []
	return readdirSync(root).flatMap((name) => {
		const file = join(root, name, "service.json")
		const { pid } = existsSync(file) ? (JSON.parse(readFileSync(file, "utf8")) as { pid?: unknown }) : {}
		return typeof pid === "number" ? [pid] : []
	})
}

/** One for the whole server. OpenCode starts the plugin once for each folder, and again when its settings change, and the
 * commands that wait or run meanwhile need what is in the folder. */
const SHARED = Symbol.for("projectile-committing.shells")
export function shells(): Shells {
	const all = globalThis as { [SHARED]?: Shells }
	if (!all[SHARED]) {
		const made = new Shells()
		all[SHARED] = made
		process.on("exit", () => made.clear())
	}
	return all[SHARED]
}
