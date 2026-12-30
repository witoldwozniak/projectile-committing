// The updater with the real installer, a small stand-in repository, and a stand-in for GitHub's answers.

import { afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test"
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { isKept, Kept, names } from "../config/setups/guard.ts"
import { computer } from "../needs.ts"
import { REPOSITORY } from "../repository.ts"
import { StandInRepository } from "../stand-in-repository.ts"
import { built, places } from "../versions.ts"
import { Build, folders, progress, takes, type World } from "./build.ts"
import { battery } from "./power.ts"
import { Updates, type Ask, type Tell } from "./run.ts"

setDefaultTimeout(30_000)

let home: string
let repository: StandInRepository
let told: Tell[]
let updates: Updates
/** What GitHub says about the checks of each commit. */
let runs: Record<string, object[]>
/** What the updater was given that is beside the point. */
let world: World

const app = () => join(home, ".local/share/projectile-committing")
const says = (folder: string) => (existsSync(folder) ? Bun.spawnSync([join(folder, "bin/projectile-committing")]).stdout.toString().trim() : undefined)
const run = (more: object = {}) => ({ head_branch: "main", event: "push", status: "completed", conclusion: "success", path: ".github/workflows/check.yml", name: "Check", created_at: "2026-12-30T01:00:00Z", head_repository: { full_name: REPOSITORY }, ...more })

/** GitHub's answers, made from the stand-in repository. */
async function gitHub(address: string): Promise<Response> {
	const { pathname, searchParams } = new URL(address)
	const path = pathname.replace(`/repos/${REPOSITORY}/`, "")
	if (path === "actions/runs") {
		const only = searchParams.get("head_sha")
		const all = Object.entries(runs).flatMap(([commit, each]) => each.map((run) => ({ head_sha: commit, ...run })))
		return Response.json({ workflow_runs: all.filter((run) => !only || run.head_sha === only) })
	}
	if (path === "commits") return Response.json(repository.git("rev-list", "main").split("\n").map((sha) => ({ sha })))
	const [from, to] = path.replace("compare/", "").split("...") as [string, string]
	try {
		const list = (range: string) => repository.git("log", "--reverse", "--format=%s", range).split("\n").filter(Boolean)
		const [ahead, behind] = [list(`${from}..${to}`), list(`${to}..${from}`)]
		const status = behind.length === 0 ? (ahead.length === 0 ? "identical" : "ahead") : ahead.length === 0 ? "behind" : "diverged"
		return Response.json({ status, total_commits: ahead.length, commits: ahead.map((message) => ({ commit: { message: `${message} (#7)\n\nmore` } })) })
	} catch {
		return new Response("", { status: 404 })
	}
}

beforeEach(() => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-update-"))
	repository = new StandInRepository(home)
	told = []
	runs = {}
	world = {
		home: app(),
		computer: { ...computer, home, which: (program) => Bun.which(program, { PATH: repository.env.PATH! }) },
		env: { ...repository.env, RUSTC_WRAPPER: "/bad/wrapper", BUN_OPTIONS: "--preload=/bad.ts" },
		github: { api: "https://api.example.com", get: gitHub },
		address: repository.folder,
		sources: repository.sources(),
		system: repository.env.PATH,
	}
	updates = new Updates(world, (tell) => told.push(tell), true)
})
afterEach(async () => {
	await updates.stop()
	rmSync(home, { recursive: true, force: true })
})

/** Commits a version whose checks passed. */
function passed(name: string, more?: Record<string, string>) {
	const commit = repository.version(name, more)
	runs[commit] = [run()]
	return commit
}

const ended = () => told.findLast((tell) => tell.tell === "ended")
const steps = () => told.filter((tell) => tell.tell === "step")

async function until(what: string, check: () => boolean) {
	for (const end = Date.now() + 20_000; !check(); await Bun.sleep(20)) if (Date.now() > end) throw new Error(`Waited too long for ${what}: ${JSON.stringify(told)}`)
}

test("an update is found, built beside the app in use, and waits", async () => {
	const one = passed("one")
	await repository.install()
	expect(await updates.stands(true)).toMatchObject({ installed: { commit: one }, newer: undefined, why: ["The version in use is the newest on main."] })
	passed("two")
	const three = passed("three")
	const stands = await updates.stands(true)
	expect(stands.newer).toMatchObject({ commit: three, news: ["three", "two"], more: 0, apart: false })
	expect(stands.takes).toContain("The first update builds everything")
	// Another window knows it without asking again.
	expect((await new Updates(world, () => {}, true).stands()).newer?.commit).toBe(three)
	const clone = repository.git("status", "--porcelain")

	await updates.take({ ask: "build", commit: three })
	expect(ended()).toEqual({ tell: "ended", problem: undefined })
	expect([says(places(app()).app), says(places(app()).next)]).toEqual(["one", "three"])
	expect(built(places(app()).next)).toEqual({ commit: three, changed: false, from: folders(app()).source })
	expect(steps()[0]).toMatchObject({ step: 1, of: 5, says: "Getting the new version from GitHub" })
	expect(steps()).toContainEqual({ tell: "step", step: 3, of: 5, says: "Building the app", done: 2, total: 4 })
	expect(steps().at(-1)).toMatchObject({ step: 5, of: 5 })
	const after = await updates.stands()
	expect(after).toMatchObject({ waits: three, newer: undefined })
	expect(after.takes).toContain("few minutes")
	// The user's clone is as it was.
	expect([repository.git("status", "--porcelain"), repository.git("rev-parse", "HEAD")]).toEqual([clone, three])
})

test("only a commit counts whose checks on main all passed", async () => {
	const one = passed("one")
	await repository.install()
	const cases: [string, object[], string][] = [
		["only documents", [], "no checks ran for it"],
		["still running", [run({ status: "in_progress", conclusion: null })], "its checks still run (Check)"],
		["failed", [run({ conclusion: "failure" })], "its checks didn't pass (Check: failure)"],
		["cancelled", [run({ conclusion: "cancelled" })], "its checks didn't pass (Check: cancelled)"],
		["other failed", [run(), run({ name: "Voice", path: ".github/workflows/voice.yml", conclusion: "failure" })], "its checks didn't pass (Voice: failure)"],
		["only another", [run({ path: ".github/workflows/voice.yml" })], "no checks ran for it"],
		["of a pull request", [run({ event: "pull_request" })], "no checks ran for it"],
		["of a fork", [run({ head_repository: { full_name: "somebody/projectile-committing" } })], "no checks ran for it"],
		["of a branch", [run({ head_branch: "part/x" })], "no checks ran for it"],
	]
	for (const [name, all, why] of cases) {
		const commit = repository.version(name)
		runs[commit] = all
		const stands = await updates.stands(true)
		expect(stands.newer).toBeUndefined()
		expect(stands.why[0]).toStartWith(`${commit.slice(0, 8)}: ${why}`)
		// Not either when somebody asks for it by its name.
		await updates.take({ ask: "build", commit })
		expect(ended()?.problem).toContain(why)
	}
	const good = passed("good")
	repository.version("not yet")
	expect((await updates.stands(true)).newer).toMatchObject({ commit: good, news: ["good", ...cases.map(([name]) => name).toReversed()] })
	expect(existsSync(places(app()).next)).toBe(false)
	expect(built(places(app()).app)?.commit).toBe(one)
})

test("what isn't on main's own line is never built, whatever GitHub says about it", async () => {
	const one = passed("one")
	await repository.install()
	repository.git("checkout", "--quiet", "-b", "side")
	const side = passed("side")
	repository.git("checkout", "--quiet", "main")
	const two = repository.version("two", { other: "" })
	const refused = async (commit: string) => {
		await updates.take({ ask: "build", commit })
		return ended()?.problem
	}
	expect(await refused(side)).toContain("isn't on main")
	repository.git("merge", "--quiet", "--no-ff", "--message", "merged", "--strategy-option=ours", "side")
	runs[repository.git("rev-parse", "HEAD")] = [run()]
	// It came along with a merge, but was never what main was.
	expect(await refused(side)).toContain("isn't on main")
	expect(await refused(one)).toContain("isn't newer than the version in use")
	expect(await refused(two)).toContain("no checks ran")
	for (const bad of ["main", "--upload-pack=touch x", `${side}\n`, "HEAD"]) {
		runs[bad] = [run()]
		expect(await refused(bad)).toContain("no commit")
	}
	expect(existsSync(places(app()).next)).toBe(false)
})

test("nothing that somebody put into the updater's folder gets into the build", async () => {
	passed("one")
	await repository.install()
	const { source } = folders(app())
	await updates.take({ ask: "build", commit: passed("two") })
	const put = (path: string, text: string) => {
		mkdirSync(join(source, path, ".."), { recursive: true })
		writeFileSync(join(source, path), text)
	}
	put("version", "bad")
	put(".cargo/config.toml", "bad")
	put("node_modules/x/index.js", "bad")
	Bun.spawnSync(["git", "init", "--quiet", join(source, "team/other")])
	put(".git/hooks/post-checkout", `#!/bin/sh\ntouch ${home}/hooked\n`)
	Bun.spawnSync(["chmod", "+x", join(source, ".git/hooks/post-checkout")])
	put(".git/config", `[core]\n\tfsmonitor = touch ${home}/hooked\n\thooksPath = ${source}/.git/hooks\n[url "/nowhere"]\n\tinsteadOf = ${repository.folder}\n[filter "bad"]\n\tsmudge = echo bad\n`)
	put(".git/info/attributes", "version filter=bad\n")
	put(".git/info/exclude", ".cargo\n")
	put(".git/index.lock", "")
	put("target/kept", "")
	const three = passed("three")
	await updates.take({ ask: "build", commit: three })
	expect(ended()?.problem).toBeUndefined()
	expect([says(places(app()).next), built(places(app()).next)]).toEqual(["three", { commit: three, changed: false, from: source }])
	expect([".cargo", "node_modules", "team/other"].filter((path) => existsSync(join(source, path)))).toEqual([])
	expect(existsSync(join(home, "hooked"))).toBe(false)
	// What was built before saves the time.
	expect(existsSync(join(source, "target/kept"))).toBe(true)
})

test("a build has a home of its own, and nothing that lies in the user's counts", async () => {
	passed("one")
	await repository.install()
	const ran = (file: string) => (existsSync(join(home, file)) ? readFileSync(join(home, file), "utf8").trim().split("\n") : [])
	const { source } = folders(app())
	const tools = join(app(), "update/home")
	rmSync(join(home, "cargo-ran"))
	// Of the user's own, and of what an agent may have put there.
	for (const own of ["cargo", "rustup", "blood", "bun"]) {
		mkdirSync(join(home, ".cargo/bin"), { recursive: true })
		writeFileSync(join(home, ".cargo/bin", own), `#!/bin/sh\ntouch ${home}/bad\n`, { mode: 0o755 })
	}
	rmSync(join(home, ".blood"), { recursive: true })
	await updates.take({ ask: "build", commit: passed("two", { ".cargo/config.toml": "" }) })
	expect(ended()?.problem).toBeUndefined()
	expect(says(places(app()).next)).toBe("two")
	expect(existsSync(join(home, "bad"))).toBe(false)
	// Cargo would read the settings of every folder above the one that it runs in.
	const built = ran("cargo-ran").filter((line) => line.includes(" build "))
	expect(built).toHaveLength(1)
	expect(built[0]).toStartWith(`/ build --manifest-path ${source}/Cargo.toml --config ${source}/.cargo/config.toml --release --locked`)
	expect(ran("rustup-ran")).toEqual([`${source} toolchain install --no-self-update`])
	expect(existsSync(join(home, ".blood"))).toBe(false)
	expect(lstatSync(tools).mode & 0o077).toBe(0)
	// Agents may not write there, neither with a tool nor by a command that names it.
	const guards = new Kept({ HOME: home })
	for (const file of ["home/.cargo/config.toml", "home/.rustup/settings.toml", "home/bin/cargo", "home/tmp/rustup-init", "source/target/x"]) {
		const path = join(app(), "update", file)
		expect([file, isKept(path, home, false, guards), names(`echo x > ${path}`, home, guards) !== undefined]).toEqual([file, true, true])
	}

	// The next one gets nothing again, and leaves no version of Rust that nobody needs.
	mkdirSync(join(tools, ".rustup/toolchains/0.9.0-x86_64"), { recursive: true })
	world.sources!.get = async () => Promise.reject(new Error("no network"))
	await updates.take({ ask: "build", commit: passed("three") })
	expect(ended()?.problem).toBeUndefined()
	expect(readdirSync(join(tools, ".rustup/toolchains"))).toEqual(["1.0.0-x86_64"])
})

test("an installer that isn't the one that this app knows never runs", async () => {
	passed("one")
	await repository.install()
	const two = passed("two")
	const { get } = world.sources!
	const other = (which: string) => async (address: string) => (address.includes(which) ? new Response(`touch ${home}/bad`) : get(address))
	for (const which of ["rustup", "blood"]) {
		world.sources!.get = other(which)
		await updates.take({ ask: "build", commit: two })
		expect(ended()?.problem).toContain("isn't the installer that this app knows, so it wasn't run")
	}
	world.sources!.get = async () => Promise.reject(new Error("no network"))
	rmSync(join(app(), "update/home"), { recursive: true })
	await updates.take({ ask: "build", commit: two })
	expect(ended()?.problem).toBe("Rust's installer didn't come: no network")
	expect([existsSync(join(home, "bad")), existsSync(places(app()).next)]).toEqual([false, false])
})

test("a build that is stopped or fails changes nothing, says why, and can be tried again", async () => {
	passed("one")
	await repository.install()
	const slow = passed("slow", { slow: "" })
	const build = updates.take({ ask: "build", commit: slow })
	await until("Cargo", () => existsSync(join(home, "building")))
	const cargo = Number(readFileSync(join(home, "building"), "utf8"))
	// It is behind everything else. The fields after the name in brackets are counted from the third.
	expect(readFileSync(`/proc/${cargo}/stat`, "utf8").split(") ")[1]!.split(" ")[16]).toBe("19")
	const env = readFileSync(`/proc/${cargo}/environ`, "utf8").split("\0")
	expect(env.join(" ")).not.toMatch(/RUSTC_WRAPPER|BUN_OPTIONS/)
	expect(env).toContain(`HOME=${app()}/update/home`)
	const other: Tell[] = []
	await new Updates(world, (tell) => other.push(tell), true).take({ ask: "build", commit: slow })
	expect(other).toEqual([{ tell: "ended", problem: "Another window builds the new version already." }])
	await updates.take({ ask: "stop" })
	await build
	expect(ended()?.problem).toStartWith("Stopped.")
	await until("the end of Cargo", () => !existsSync(`/proc/${cargo}`))

	repository.git("rm", "--quiet", "slow")
	await updates.take({ ask: "build", commit: passed("broken", { broken: "" }) })
	expect(ended()?.problem).toBe("The new version couldn't be built. error: it is broken")
	expect(readFileSync(folders(app()).log, "utf8")).toContain("it is broken")
	expect([says(places(app()).app), existsSync(places(app()).next)]).toEqual(["one", false])

	repository.git("rm", "--quiet", "broken")
	await updates.take({ ask: "build", commit: passed("good") })
	expect(ended()?.problem).toBeUndefined()
	expect(says(places(app()).next)).toBe("good")
})

test("a build ends with the updater, however that ends", async () => {
	passed("one")
	await repository.install()
	const slow = passed("slow", { slow: "" })
	const file = join(home, "updater.ts")
	writeFileSync(
		file,
		`import { Build } from ${JSON.stringify(join(import.meta.dir, "build.ts"))}
		import { StandInRepository } from ${JSON.stringify(join(import.meta.dir, "../stand-in-repository.ts"))}
		import { computer } from ${JSON.stringify(join(import.meta.dir, "../needs.ts"))}
		const get = async () => Response.json({ workflow_runs: [${JSON.stringify({ head_sha: slow, ...run() })}] })
		await new Build({ home: ${JSON.stringify(app())}, computer: { ...computer, home: ${JSON.stringify(home)} }, env: process.env, github: { api: "https://api.example.com", get }, address: ${JSON.stringify(repository.folder)}, sources: new StandInRepository(${JSON.stringify(home)}, ${JSON.stringify(join(home, "other"))}).sources(), system: process.env.PATH }).run(${JSON.stringify(slow)}, () => {})`,
	)
	const updater = Bun.spawn([process.execPath, file], { env: repository.env, stdio: ["ignore", "ignore", "inherit"] })
	await until("Cargo", () => existsSync(join(home, "building")))
	updater.kill("SIGKILL")
	const cargo = readFileSync(join(home, "building"), "utf8").trim()
	await until("the end of Cargo", () => !existsSync(`/proc/${cargo}`))
})

test("an app that was built from changes of the user's own says that main doesn't have them", async () => {
	passed("one")
	const mine = repository.version("mine")
	repository.write("version", "mine too")
	await repository.install()
	repository.git("reset", "--quiet", "--hard", "HEAD~1")
	const two = passed("two")
	expect(await updates.stands(true)).toMatchObject({ installed: { commit: mine, changed: true }, newer: { commit: two, news: ["two"], apart: true } })
	// GitHub never saw it.
	const file = join(places(app()).app, "built.json")
	writeFileSync(file, JSON.stringify({ ...JSON.parse(readFileSync(file, "utf8")), commit: "a".repeat(40) }))
	expect((await updates.stands(true)).newer).toMatchObject({ commit: two, news: [], apart: true })
})

test("without an answer from GitHub what was known stays, and it says why", async () => {
	passed("one")
	await repository.install()
	const two = passed("two")
	await updates.stands(true)
	world.github.get = async () => new Response("", { status: 403 })
	expect(await updates.stands(true)).toMatchObject({ newer: { commit: two }, problem: "GitHub answers no more questions from this network for up to an hour." })
	world.github.get = async () => Promise.reject(new Error("no network"))
	expect((await updates.stands(true)).problem).toBe("GitHub can't be reached: no network")
	await updates.take({ ask: "build", commit: two })
	expect(ended()?.problem).toBe("GitHub can't be reached: no network")
})

test("what is missing for a build, a full disk and a version that didn't start are said", async () => {
	passed("one")
	await repository.install()
	const two = passed("two")
	writeFileSync(places(app()).returned, JSON.stringify({ commit: two, why: "no graphics", restored: false, said: true }))
	world.computer.free = () => 1e9
	const stands = await updates.stands(true)
	expect(stands.failed).toEqual({ commit: two, why: "no graphics" })
	expect(stands.notes[0]).toContain("Only 1 GB are free.")
	await updates.take({ ask: "build", commit: two })
	expect(ended()?.problem).toBe("The disk is too full. Only 1 GB are free.")
	world.computer.free = () => 1e12
	rmSync(join(home, "tools/clang"))
	world.computer.which = (program) => (program === "clang" ? null : Bun.which(program, { PATH: repository.env.PATH! }))
	await updates.take({ ask: "build", commit: two })
	expect(ended()?.problem).toContain("Clang 16 or newer")
})

test("an app that runs from its code isn't updated", async () => {
	const other = new Updates(world, (tell) => told.push(tell), false)
	expect((await other.stands(true)).installed).toBeUndefined()
	await other.take({ ask: "build", commit: passed("one") })
	expect(ended()?.problem).toContain("isn't updated here")
	expect(existsSync(join(app(), "update"))).toBe(false)
})

test("what was built is removed once it is too much, and the next build says that it takes long", async () => {
	passed("one")
	await repository.install()
	const { target, next } = { target: join(folders(app()).source, "target"), next: places(app()).next }
	await new Build(world).run(passed("two"), () => {})
	expect(existsSync(target)).toBe(true)
	expect(takes(world)).not.toContain("builds everything")
	await new Build(world, 1).run(passed("three"), () => {})
	expect([existsSync(target), says(next)]).toEqual([false, "three"])
	expect(takes(world)).toContain("builds everything")
})

test("the battery is said, and only the computer's own", () => {
	const folder = join(home, "power")
	const supply = (name: string, files: Record<string, string>) => {
		mkdirSync(join(folder, name), { recursive: true })
		for (const [file, text] of Object.entries(files)) writeFileSync(join(folder, name, file), `${text}\n`)
	}
	expect(battery(folder)).toBeUndefined()
	supply("mouse", { type: "Battery", scope: "Device", capacity: "5" })
	expect(battery(folder)).toBeUndefined()
	supply("BAT0", { type: "Battery", capacity: "80" })
	supply("AC", { type: "Mains", online: "0" })
	expect(battery(folder)).toContain("runs on its battery")
	supply("BAT0", { type: "Battery", capacity: "30" })
	expect(battery(folder)).toContain("30% left")
	supply("AC", { type: "Mains", online: "1" })
	expect(battery(folder)).toBeUndefined()
})

test("Cargo's lines say how far a step is", () => {
	const step = { step: 2, of: 4, says: "Building the window" }
	expect(progress("    Building [=====>       ] 123/1456: rune, look", step)).toEqual({ ...step, done: 123, total: 1456 })
	expect(progress("    Building [=====>       ] 123/1456: other", { ...step, done: 123, total: 1456 })).toBeUndefined()
	expect(progress("   Compiling rune v0.1.0", step)).toBeUndefined()
})

test("the example of the format is what the updater says and hears", async () => {
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../../format/update.json"), "utf8")) as { asks: Record<string, object>; tells: Record<string, { tell: string }> }
	const one = passed("one")
	await repository.install()
	const two = passed("two")
	/** The names of all that is in it, whatever the values are. */
	const names = (value: unknown): unknown => (typeof value === "object" && value !== null && !Array.isArray(value) ? Object.fromEntries(Object.entries(value).filter(([, each]) => each !== undefined).map(([name, each]) => [name, names(each)])) : typeof value)
	const same = (tell: Tell | undefined, name: string) => expect(names(tell)).toEqual(names(example.tells[name]))
	await updates.take(example.asks.look as Ask)
	same(told.at(-1), "newer")
	await updates.take({ ...(example.asks.build as { ask: "build" }), commit: two })
	same(told.findLast((tell) => tell.tell === "stands"), "waits")
	same(told.find((tell) => tell.tell === "step" && tell.done !== undefined), "step")
	same(told.at(-1), "ended")
	rmSync(places(app()).next, { recursive: true })
	writeFileSync(places(app()).returned, JSON.stringify({ commit: two, why: "no graphics", restored: false }))
	world.github.get = async () => Promise.reject(new Error("no network"))
	world.computer.which = (program) => (program === "clang" ? null : Bun.which(program, { PATH: repository.env.PATH! }))
	await updates.take(example.asks.look as Ask)
	same(told.at(-1), "failed")
	expect(told.at(-1)).toMatchObject({ installed: { commit: one } })
	await updates.take(example.asks.build as Ask)
	same(told.at(-1), "ended_with_a_problem")
	await new Updates(world, (tell) => told.push(tell), false).take(example.asks.stands as Ask)
	same(told.at(-1), "code")
	await updates.take(example.asks.stop as Ask)
})
