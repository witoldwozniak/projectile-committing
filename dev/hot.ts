// Shows what is changed in the code in the window while it is open: `bun dev/hot.ts [PROJECT]`. README.md, "While you
// change the window", says what it does and what it needs.
//
// Rune can put changed functions into a running program, with `dx` as the tool that builds them. `rune dev` drives that
// for an app of one crate. Here are many, so this does it: it works on a copy of the sources in `target/hot`, which alone
// has Rune's feature for it, and lets only those changes into the copy that a running window can take.

import { type ChildProcess, spawn } from "node:child_process"
import { existsSync, mkdirSync, readFileSync, readdirSync, readlinkSync, realpathSync, rmSync, symlinkSync, watch, writeFileSync } from "node:fs"
import { homedir } from "node:os"
import { dirname, join, relative, resolve } from "node:path"
import { createInterface } from "node:readline"
import { hold } from "../team/control.ts"
import { mustRun, onFreePort, testPort } from "../team/test-port.ts"
import { standIn } from "./model.ts"

const REPOSITORY = resolve(import.meta.dir, "..")
/** What `cargo clean` deletes, so nothing here has to last. */
const OURS = join(REPOSITORY, "target/hot")
const COPY = join(OURS, "source")
const HOME = join(OURS, "home")
/** The changed files, as they were when `judge` looked. */
const CHANGED = join(OURS, "changed")
/** The version that the pinned Rune names in `rune doctor`. */
export const DX = "0.7.10"
const APP = "projectile-committing"
/** An editor writes several files one after the other. */
const SETTLES_MS = 60
/** The window says only when it can't take a patch, and the reason for a failed build comes after the failure. */
const REFUSES_MS = 500

/** Something that whoever runs this can mend. It is said without where in the code it came up. */
class Problem extends Error {}

// The copy

/** The folders of the crates that the window is made of, and of all others in `crates/`. `dx` builds everything anew that
 * uses a changed crate, and fails for what isn't in the window. */
export function crates(repository = REPOSITORY): { window: string[]; others: string[] } {
	const read = (folder: string): any => Bun.TOML.parse(readFileSync(join(repository, folder, "Cargo.toml"), "utf8"))
	const shared = read(".").workspace.dependencies
	const window = new Set<string>()
	const visit = (folder: string) => {
		if (window.has(folder)) return
		window.add(folder)
		const crate = read(folder)
		for (const part of [crate, ...Object.values<any>(crate.target ?? {})])
			for (const [name, needs] of Object.entries<any>({ ...part.dependencies, ...part["build-dependencies"] })) {
				if (needs.path) visit(join(folder, needs.path))
				else if (needs.workspace && shared[name].path) visit(shared[name].path)
			}
	}
	visit("crates/app")
	const all = readdirSync(join(repository, "crates")).map((name) => `crates/${name}`)
	return { window: [...window].sort(), others: all.filter((folder) => existsSync(join(repository, folder, "Cargo.toml")) && !window.has(folder)) }
}

/** The `Cargo.toml` of the copy: only the crates of the window, and Rune can change code that runs. */
export function hotManifest(manifest: string, { window, others }: ReturnType<typeof crates>): string {
	const hot = manifest
		.replace(/^members = .*$/m, `members = ${JSON.stringify(window)}`)
		.replace(/^exclude = \[/m, `exclude = [${others.map((folder) => `${JSON.stringify(folder)}, `).join("")}`)
		.replace(/^(rune = \{.*features = \[)/m, '$1"hot", ')
	const { workspace } = Bun.TOML.parse(hot) as any
	if (!Bun.deepEquals(workspace.members, window) || !others.every((folder) => workspace.exclude.includes(folder)) || !workspace.dependencies.rune.features.includes("hot"))
		throw new Error("Cargo.toml looks different than `hotManifest` in dev/hot.ts knows it.")
	return hot
}

/** What Cargo builds the app from, by its place in the repository. */
export type Files = Map<string, Buffer>

/** The files that Git has or would take. */
export function sources(repository = REPOSITORY): Files {
	const { success, stdout, stderr } = Bun.spawnSync(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--deduplicate", "crates", "Cargo.toml", "Cargo.lock"], { cwd: repository })
	if (!success) throw new Problem(`Git doesn't list the files: ${stderr}`)
	const files: Files = new Map()
	for (const name of stdout.toString().split("\0").filter(Boolean)) {
		try {
			files.set(name, readFileSync(join(repository, name)))
		} catch (problem) {
			// Git still names it after it was deleted.
			if ((problem as NodeJS.ErrnoException).code !== "ENOENT") throw problem
		}
	}
	return files
}

function put(files: Files, copy = COPY) {
	for (const [name, content] of files) {
		const path = join(copy, name)
		mkdirSync(dirname(path), { recursive: true })
		// What stays the same keeps its time, so Cargo doesn't build it anew.
		if (!existsSync(path) || !readFileSync(path).equals(content)) writeFileSync(path, content)
	}
}

/** Makes the copy like the repository. What isn't built, but read by a build, is a link. */
export function copyAll(files: Files, repository = REPOSITORY, copy = COPY) {
	for (const path of new Bun.Glob("crates/**").scanSync({ cwd: copy, dot: true, onlyFiles: true, throwErrorOnBrokenSymlink: false }))
		if (!files.has(path)) rmSync(join(copy, path))
	const manifest = Buffer.from(hotManifest(files.get("Cargo.toml")!.toString(), crates(repository)))
	put(new Map([...files, ["Cargo.toml", manifest]]), copy)
	for (const name of readdirSync(repository))
		if (!["target", "crates", ".git", "Cargo.toml", "Cargo.lock"].includes(name) && !existsSync(join(copy, name))) symlinkSync(join(repository, name), join(copy, name))
}

// What a change needs

export const same = (one: Files, other: Files) => one.size === other.size && [...one].every(([name, content]) => other.get(name)?.equals(content))

/** Whether the window is made of `name`. Tests aren't, and neither are other crates or what is written about them. */
export function concerns(name: string, window: string[]): boolean {
	if (!name.startsWith("crates/")) return true
	const inside = window.some((folder) => name.startsWith(`${folder}/`))
	return inside && !/\/(README\.md|tests\.rs|tests\/.*)$/.test(name)
}

export type Verdict = { does: "nothing" } | { does: "wait" | "restart"; why: string } | { does: "patch"; files: string[] }

/** What to do about the difference between what the window has and what is there now. `check` says a line for each file
 * whose change a running window can't take. */
export function judge(before: Files, now: Files, check: (changed: Files) => string[]): Verdict {
	const changed = [...now].filter(([name, content]) => !before.get(name)?.equals(content)).map(([name]) => name)
	const gone = [...before.keys()].filter((name) => !now.has(name))
	if (changed.length + gone.length === 0) return { does: "nothing" }
	const other = [...gone, ...changed.filter((name) => !name.endsWith(".rs") || !before.has(name))]
	if (other.length > 0) return { does: "restart", why: `${other.join(", ")}: a file that is new, gone, or no code` }
	const lines = check(new Map(changed.map((name) => [name, now.get(name)!])))
	const waits = lines.filter((line) => line.startsWith("syntax "))
	if (waits.length > 0) return { does: "wait", why: waits.map((line) => line.slice("syntax ".length)).join("\n") }
	if (lines.length > 0) return { does: "restart", why: `${lines.map((line) => line.replace(/^restart /, "")).join(", ")}: more than the inside of functions changed` }
	return { does: "patch", files: changed }
}

export type Said = "opened" | "patched" | "failed" | "closed" | "crashed" | "lost"

/** What a line of `dx` means for the window. */
export function heard(line: string): Said | undefined {
	if (line.includes("launching app!")) return "opened"
	if (line.includes("Hot-patching: ")) return "patched"
	if (line.includes("Build failed")) return "failed"
	if (line.includes("exited gracefully")) return "closed"
	if (/Application \[.*\] exited with error/.test(line)) return "crashed"
	// The window's own words for it, or those of `dx`. The code in the window is older than what was built.
	if (/rune-hot: patch .* did not load|Failed to hot-patch app|Missing rustc args/.test(line)) return "lost"
}

/** What to show of a line of `dx`: the compiler's words as a person reads them, and nothing about keys that do nothing here. */
export function shown(line: string): string | undefined {
	const inside = line.trim()
	if (inside.startsWith('{"$message_type":')) return JSON.parse(inside).rendered?.trimEnd()
	if (/^\s+(Serving your app|• |-{20})/.test(line) || /INFO -{20}|Waiting for cargo-metadata|Taking a while/.test(line)) return
	return line
}

/** The variables for `dx` and the window that it opens. */
export function variables(given: Record<string, string | undefined>, home: string, server: { url: string; password?: string }): Record<string, string> {
	const real = given.HOME ?? homedir()
	const mine = ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME", "OPENCODE_SERVER_PASSWORD"]
	const kept = Object.entries(given).filter((entry): entry is [string, string] => entry[1] !== undefined && !mine.includes(entry[0]))
	return {
		...Object.fromEntries(kept),
		HOME: home,
		// The programs that build are the usual ones.
		CARGO_HOME: given.CARGO_HOME ?? join(real, ".cargo"),
		RUSTUP_HOME: given.RUSTUP_HOME ?? join(real, ".rustup"),
		XAUTHORITY: given.XAUTHORITY ?? join(real, ".Xauthority"),
		CARGO_TARGET_DIR: join(dirname(home), "build"),
		CARGO_INCREMENTAL: "1",
		RUSTC_WRAPPER: "",
		OPENCODE_SERVER_URL: server.url,
		...(server.password !== undefined && { OPENCODE_SERVER_PASSWORD: server.password }),
		// It would tell its makers how it is used.
		DX_TELEMETRY_ENABLED: "false",
		TELEMETRY: "false",
		DX_HOME: join(dirname(home), "dx"),
		// Rune asks for both. The second one says that somebody checks the changes, which `judge` does.
		RUNE_HOT: "1",
		RUNE_DEV_GUARDED: "1",
		// Each change takes some memory of a kind that the system sets aside when a program starts, and the usual amount is
		// enough for two. With much more, `dx` has no room for its own threads.
		GLIBC_TUNABLES: "glibc.rtld.optional_static_tls=262144",
	}
}

// What runs

const say = (words: string) => console.log(`\n▸ ${words}`)

/** The programs that are needed and not there are named, never installed. */
function findDx(): string {
	const installed = join(REPOSITORY, "target/tools/bin/dx")
	const dx = existsSync(installed) ? installed : Bun.which("dx")
	const version = dx && Bun.spawnSync([dx, "--version"], { env: { ...process.env, DX_TELEMETRY_ENABLED: "false" } }).stdout.toString()
	if (dx && version?.includes(` ${DX} `)) return dx
	throw new Problem(`${dx ? `${dx} is another version than` : "This needs"} dx ${DX}, which builds changed functions for a program that runs. To install it into this repository's target folder, which takes some minutes and needs the package openssl-devel (Ubuntu: libssl-dev):

  cargo install dioxus-cli --version ${DX} --locked --features disable-telemetry --root ${join(REPOSITORY, "target/tools")}`)
}

function buildCheck(): (changed: Files) => string[] {
	const folder = join(OURS, "check")
	const { success } = Bun.spawnSync(["cargo", "build", "--release", "--locked", "--quiet", "--manifest-path", join(REPOSITORY, "dev/hot/Cargo.toml"), "--target-dir", folder], { stdio: ["ignore", "inherit", "inherit"] })
	if (!success) throw new Problem("The check of the changes can't be built, see above.")
	return (changed) => {
		// Not from the repository, where they may be others by now.
		rmSync(CHANGED, { recursive: true, force: true })
		put(changed, CHANGED)
		const { success, stdout, stderr } = Bun.spawnSync([join(folder, "release/hot-check"), COPY, CHANGED, ...changed.keys()])
		if (!success) throw new Error(`hot-check: ${stderr}`)
		return stdout.toString().split("\n").filter(Boolean)
	}
}

/** A server of its own with the stand-in for a model, whose conversations stay for the next time. */
async function ownServer(project: string) {
	const program = join(REPOSITORY, "team/node_modules/@opencode/cli-linux-x64/bin/opencode")
	if (!existsSync(program)) throw new Problem("OpenCode isn't there. Run `bun install` in `team/`.")
	const model = standIn()
	const password = crypto.randomUUID()
	const config = {
		update: "disable",
		share: "disabled",
		model: "standin/standin",
		providers: {
			standin: { name: "Stand-in", package: "@opencode/ai/providers/openai-compatible", settings: { baseURL: model.url, apiKey: "none" }, models: { standin: { name: "Stand-in" } } },
		},
		permissions: [{ action: "shell", resource: "*", effect: "ask" }],
		plugins: [{ package: join(REPOSITORY, "team/config/canvas"), options: { panes: 6 } }],
	}
	return onFreePort(async (port) => {
		const log = join(OURS, "server.log")
		const child = Bun.spawn(["setpriv", "--pdeathsig", "TERM", program, "serve", "--port", String(port)], {
			cwd: project,
			env: { PATH: process.env.PATH, HOME, OPENCODE_SERVER_PASSWORD: password, OPENCODE_DISABLE_FREE_MODELS: "1", OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_CONFIG_CONTENT: JSON.stringify(config) },
			stdin: "ignore",
			stdout: Bun.file(log),
			stderr: Bun.file(log),
		})
		const url = `http://127.0.0.1:${port}`
		while (!(await fetch(url).then(() => true, () => false))) {
			mustRun(child, port, () => readFileSync(log, "utf8"))
			await Bun.sleep(50)
		}
		return { url, password, stop: () => child.kill() }
	})
}

/** `dx` with the window, in a group of processes of their own, so that they end together. */
class Running {
	readonly #child: ChildProcess
	constructor(dx: string, project: string, port: number, env: Record<string, string>, hear: (line: string) => void) {
		const profile = ['inherits="dev"', "debug=0", "incremental=true"].map((entry) => `--config 'profile.rune-hot.${entry}'`)
		const words = ["serve", "--hot-patch", "--platform", "server", "--open", "false", "--interactive", "false", "--addr", "127.0.0.1", "--port", String(port)]
		this.#child = spawn(dx, [...words, "--package", APP, "--profile", "rune-hot", `--cargo-args=${profile.join(" ")}`, `--args=${project}`], { cwd: COPY, env, detached: true, stdio: ["ignore", "pipe", "pipe"] })
		for (const stream of [this.#child.stdout!, this.#child.stderr!]) createInterface({ input: stream }).on("line", hear)
	}

	#signal(signal: NodeJS.Signals | 0): boolean {
		try {
			return process.kill(-this.#child.pid!, signal)
		} catch {
			return false
		}
	}

	/** The next window may only open when this one has written down what it keeps. */
	async stop() {
		this.#signal("SIGTERM")
		for (const end = Date.now() + 5000; this.#signal(0) && Date.now() < end; ) await Bun.sleep(20)
		this.#signal("SIGKILL")
	}
}

/** What an earlier one left behind when it was killed: `dx` works in the copy, and the window was built from it. */
export function leftovers(ours: string): number[] {
	const of = (pid: string, what: string) => {
		try {
			return readlinkSync(`/proc/${pid}/${what}`)
		} catch {
			// It is another user's, or ended just now.
			return ""
		}
	}
	const pids = readdirSync("/proc").filter((name) => /^\d+$/.test(name) && Number(name) !== process.pid)
	return pids.filter((pid) => of(pid, "exe").startsWith(`${ours}/build/`) || of(pid, "cwd") === `${ours}/source`).map(Number)
}

async function main() {
	if (process.platform !== "linux") throw new Problem("This was made for Linux only.")
	// Two would change the same copy, and a window crashes on a patch that was made for the other one.
	mkdirSync(COPY, { recursive: true })
	// `target` can be a link to another disk.
	const real = realpathSync(OURS)
	if (!(await hold(`projectile-committing-hot-${Bun.hash(real).toString(36)}`))) throw new Problem("`bun dev/hot.ts` runs already for this copy of the repository. One at a time.")
	const left = leftovers(real)
	if (left.length > 0) throw new Problem(`An earlier \`bun dev/hot.ts\` was killed, and its window or what builds it still runs. End that first:\n\n  kill ${left.join(" ")}`)
	const dx = findDx()
	const check = buildCheck()
	mkdirSync(HOME, { recursive: true, mode: 0o700 })
	// The build of the terminal looks there for what it downloaded before.
	const [had, cache] = [join(homedir(), ".cache/seer"), join(HOME, ".cache/seer")]
	mkdirSync(had, { recursive: true })
	mkdirSync(dirname(cache), { recursive: true })
	if (!existsSync(cache)) symlinkSync(had, cache)

	const own = join(OURS, "project")
	// Without a repository of its own it would belong to this one, and agents would work here.
	const { success } = Bun.spawnSync(["git", "init", "--quiet", own])
	if (!success) throw new Problem(`Git can't make ${own}.`)
	const project = realpathSync(resolve(process.argv[2] ?? own))
	// `dx` splits what it passes on there.
	if (/\s/.test(project)) throw new Problem(`${project} has a space in its path, which dx can't pass on. Name another folder.`)
	const named = process.env.OPENCODE_SERVER_URL
	const server = named ? { url: named, password: process.env.OPENCODE_SERVER_PASSWORD, stop() {} } : await ownServer(project)
	say(`The window is for ${project}, on ${named ? `the server ${named}, whose conversations are real` : "a server of its own with a stand-in for the model"}. Its settings are in ${relative(process.cwd(), HOME) || "."}.`)

	let has: Files = new Map()
	let parts = crates()
	let running: Running | undefined
	let open = false
	let ends = false
	let began = 0

	const finish = async (code: number) => {
		if (ends) return
		ends = true
		await running?.stop()
		server.stop()
		process.exit(code)
	}
	for (const wrong of ["uncaughtException", "unhandledRejection"] as const)
		process.on(wrong, (problem) => {
			console.error(problem)
			void finish(1)
		})
	for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) process.on(signal, () => finish(0))

	const concerning = (files: Files): Files => new Map([...files].filter(([name]) => concerns(name, parts.window)))
	const start = async (now: Files) => {
		await running?.stop()
		open = false
		copyAll(now)
		has = concerning(now)
		let tells: Timer | undefined
		const later = (words: string) => {
			clearTimeout(tells)
			tells = setTimeout(() => say(words), REFUSES_MS)
		}
		const env = variables(process.env, HOME, server)
		const mine: Running = new Running(dx, project, await testPort(), env, (line) => {
			// The last words of one that was stopped are about nothing that still counts.
			if (mine !== running || ends) return
			const words = shown(line)
			if (words !== undefined) console.log(words)
			const said = heard(line)
			if (said === "opened") open = true
			if (said === "patched") later(`In the window after ${((Date.now() - began) / 1000).toFixed(1)} s.`)
			if (said === "failed") later(open ? "The window still has the code from before. It gets the change when the build works." : "There is no window until the build works. The next change starts it again.")
			if (said === "closed") void finish(0)
			if (said === "crashed") {
				open = false
				say("The window ended by itself. The next change starts it again.")
			}
			if (said === "lost" || said === "crashed") clearTimeout(tells)
			if (said === "lost") void turn(() => again("the change was built, and the window couldn't take it"))
		})
		running = mine
	}
	const again = (why: string) => {
		try {
			parts = crates()
			hotManifest(readFileSync(join(REPOSITORY, "Cargo.toml"), "utf8"), parts)
		} catch (problem) {
			return say(`A Cargo.toml can't be read, so nothing changes until it can: ${problem}`)
		}
		say(`The window starts again: ${why}. Conversations and what you typed in a message come back.`)
		return start(sources())
	}
	const look = async (): Promise<void> => {
		const now = concerning(sources())
		const verdict = judge(has, now, check)
		if (verdict.does === "nothing") return
		began = Date.now()
		if (!open) return again("it wasn't open")
		if (verdict.does === "wait") return say(`Half written, so the window waits:\n${verdict.why}`)
		if (verdict.does === "restart") {
			// A program that saves a file can empty it first, and then this looks like more than it is.
			await Bun.sleep(SETTLES_MS)
			return same(now, concerning(sources())) ? again(verdict.why) : look()
		}
		if (verdict.does === "patch") {
			put(new Map(verdict.files.map((name) => [name, now.get(name)!])))
			has = now
			say(`Changed: ${verdict.files.join(", ")}.`)
		}
	}
	/** One after the other. */
	let line = Promise.resolve()
	const turn = (does: () => Promise<unknown> | unknown) => {
		line = line.then(async () => {
			if (!ends) await does()
		}).catch((problem) => {
			console.error(problem)
			return finish(1)
		})
		return line
	}

	let settles: Timer | undefined
	const stir = () => {
		clearTimeout(settles)
		settles = setTimeout(() => void turn(look), SETTLES_MS)
	}
	watch(join(REPOSITORY, "crates"), { recursive: true }, stir)
	watch(REPOSITORY, (_, name) => {
		if (name?.startsWith("Cargo.")) stir()
	})
	say("Building the window. The first time takes some minutes.")
	await turn(() => start(sources()))
}

if (import.meta.main)
	await main().catch((problem) => {
		if (!(problem instanceof Problem)) throw problem
		console.error(problem.message)
		process.exit(1)
	})
