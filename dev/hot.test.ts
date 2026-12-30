// What `hot.ts` decides, without a window. What it does with one was tried by hand.

import { afterEach, expect, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, utimesSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join, resolve } from "node:path"
import { concerns, copyAll, crates, type Files, heard, hotManifest, judge, leftovers, same, shown, sources, variables } from "./hot.ts"

const REPOSITORY = resolve(import.meta.dir, "..")
const read = (path: string) => readFileSync(join(REPOSITORY, path), "utf8")

const folders: string[] = []
afterEach(() => {
	for (const folder of folders.splice(0)) rmSync(folder, { recursive: true })
})
function folder() {
	folders.push(mkdtempSync(join(tmpdir(), "hot-")))
	return folders.at(-1)!
}

test("only the copy can change code that runs", () => {
	const features = (manifest: string) => (Bun.TOML.parse(manifest) as any).workspace.dependencies.rune.features as string[]
	const own = read("Cargo.toml")
	expect(features(hotManifest(own, crates()))).toEqual(["hot", ...features(own)])
	expect(features(own)).not.toContain("hot")
	// The feature needs this package. Cargo writes down what any feature of ours could need.
	expect(read("Cargo.lock")).not.toContain('name = "subsecond"')
	for (const path of sources().keys())
		if (path.endsWith("Cargo.toml")) expect(read(path)).not.toMatch(/"(rune\/)?hot"/)
})

test("the copy has the crates of the window, and no others", () => {
	const { window, others } = crates()
	expect(window).toContain("crates/look")
	expect(window).toContain("crates/voice/wire")
	expect(others).toContain("crates/phone")
	expect(others).toContain("crates/gallery")
	const { members, exclude } = (Bun.TOML.parse(hotManifest(read("Cargo.toml"), { window, others })) as any).workspace
	expect(members).toEqual(window)
	expect(exclude).toEqual(expect.arrayContaining(others))
	expect(() => hotManifest(read("Cargo.toml").replace("rune = {", "rune  = {"), { window, others })).toThrow("looks different")
})

test("the check of the changes is that of the same Rune", () => {
	const rev = (Bun.TOML.parse(read("Cargo.toml")) as any).workspace.dependencies.rune.rev
	expect((Bun.TOML.parse(read("dev/hot/Cargo.toml")) as any).dependencies["rune-cli"].rev).toBe(rev)
	const locked = read("dev/hot/Cargo.lock").match(/anomalyco\/rune\?rev=.*/g)!
	expect(locked.length).toBeGreaterThan(0)
	for (const source of locked) expect(source).toEndWith(`#${rev}"`)
})

const files = (of: Record<string, string>): Files => new Map(Object.entries(of).map(([name, text]) => [name, Buffer.from(text)]))

test("only the inside of functions goes into the open window", () => {
	const before = files({ "crates/a/src/lib.rs": "1", "crates/a/src/b.rs": "1", "crates/a/page.html": "1" })
	const changed = (now: Record<string, string>) => files({ ...Object.fromEntries([...before].map(([name, text]) => [name, String(text)])), ...now })
	const seen: string[] = []
	const fine = (changed: Files) => (seen.push(...[...changed].map(([name, text]) => `${name} ${text}`)), [])
	expect(judge(before, changed({}), fine)).toEqual({ does: "nothing" })
	expect(judge(before, changed({ "crates/a/src/lib.rs": "2" }), fine)).toEqual({ does: "patch", files: ["crates/a/src/lib.rs"] })
	for (const now of [changed({ "crates/a/page.html": "2" }), changed({ "crates/a/src/new.rs": "1" }), files({ "crates/a/src/lib.rs": "1" })])
		expect(judge(before, now, fine).does).toBe("restart")
	// The check gets the text that goes into the window, whatever is saved meanwhile.
	expect(seen).toEqual(["crates/a/src/lib.rs 2"])

	const both = changed({ "crates/a/src/lib.rs": "2", "crates/a/src/b.rs": "2" })
	// One that can't go in holds back the other one: the window never gets half of a change.
	expect(judge(before, both, () => ["restart crates/a/src/b.rs"]).does).toBe("restart")
	// While one is half written, what the other one needs isn't known.
	expect(judge(before, both, () => ["restart crates/a/src/b.rs", "syntax crates/a/src/lib.rs: unclosed"])).toEqual({ does: "wait", why: "crates/a/src/lib.rs: unclosed" })
})

test("what the window isn't made of leaves it alone", () => {
	const { window } = crates()
	for (const name of ["crates/phone/src/app.rs", "crates/duel/README.md", "crates/app/src/app/tests.rs", "crates/opencode/tests/live.rs", "crates/README.md"]) {
		expect(existsSync(join(REPOSITORY, name))).toBe(true)
		expect(concerns(name, window)).toBe(false)
	}
	for (const name of ["Cargo.toml", "Cargo.lock", "crates/look/src/lib.rs", "crates/look/Cargo.toml", "crates/voice/wire/src/lib.rs"]) expect(concerns(name, window)).toBe(true)
	// That holds only while `tests.rs` is in no program.
	for (const [name, text] of sources())
		if (name.endsWith(".rs")) for (const [, before] of text.toString().matchAll(/((?:\n\s*#\[.*\])*)\n\s*(?:pub(?:\(\w+\))? )?mod tests;/g)) expect(`${name}: ${before}`).toContain("cfg(")
})

test("what an earlier one left behind is found", async () => {
	const ours = folder()
	mkdirSync(join(ours, "source"))
	expect(leftovers(ours)).toEqual([])
	const child = Bun.spawn(["sleep", "60"], { cwd: join(ours, "source") })
	expect(leftovers(ours)).toEqual([child.pid])
	child.kill()
	await child.exited
	expect(leftovers(ours)).toEqual([])
})

test("a file that is saved while it is read is noticed", () => {
	const one = files({ a: "1", b: "1" })
	expect(same(one, files({ a: "1", b: "1" }))).toBe(true)
	for (const other of [{ a: "1" }, { a: "1", b: "" }, { a: "1", b: "1", c: "" }, { a: "1", c: "1" }] as Record<string, string>[]) expect(same(one, files(other))).toBe(false)
})

test("the copy follows the repository, and what stays the same isn't built again", () => {
	const [repository, copy] = [folder(), folder()]
	const write = (path: string, text: string) => {
		mkdirSync(dirname(join(repository, path)), { recursive: true })
		writeFileSync(join(repository, path), text)
	}
	const crate = '[package]\nname = "x"\n'
	write("Cargo.toml", '[workspace]\nmembers = ["crates/*"]\nexclude = ["crates/README.md"]\n[workspace.dependencies]\nrune = { git = "x", features = ["a"] }\n')
	write("crates/app/Cargo.toml", crate)
	write("crates/app/src/main.rs", "1")
	write("crates/app/src/old.rs", "1")
	write("format/example.json", "{}")
	Bun.spawnSync(["git", "init", "-q"], { cwd: repository })
	copyAll(sources(repository), repository, copy)
	const main = join(copy, "crates/app/src/main.rs")
	utimesSync(main, 1, 1)
	rmSync(join(repository, "crates/app/src/old.rs"))
	write("crates/app/src/new.rs", "2")
	copyAll(sources(repository), repository, copy)
	expect(statSync(main).mtimeMs).toBe(1000)
	expect(existsSync(join(copy, "crates/app/src/old.rs"))).toBe(false)
	expect(readFileSync(join(copy, "crates/app/src/new.rs"), "utf8")).toBe("2")
	expect(readFileSync(join(copy, "format/example.json"), "utf8")).toBe("{}")
})

test("the window finds nothing of the user's, and dx reports nothing", () => {
	const given = { HOME: "/home/me", PATH: "/bin", XDG_CONFIG_HOME: "/home/me/.config", XDG_DATA_HOME: "/data", XDG_STATE_HOME: "/state", XDG_CACHE_HOME: "/cache", OPENCODE_SERVER_PASSWORD: "real" }
	const { CARGO_HOME, RUSTUP_HOME, XAUTHORITY, ...rest } = variables(given, "/work/target/hot/home", { url: "http://127.0.0.1:1" })
	expect(CARGO_HOME).toBe("/home/me/.cargo")
	expect(RUSTUP_HOME).toBe("/home/me/.rustup")
	expect(XAUTHORITY).toBe("/home/me/.Xauthority")
	expect(rest).toMatchObject({ HOME: "/work/target/hot/home", PATH: "/bin", OPENCODE_SERVER_URL: "http://127.0.0.1:1", DX_TELEMETRY_ENABLED: "false" })
	expect(Object.values(rest).filter((value) => /real|\/home\/me|^\/(data|state|cache)/.test(value))).toEqual([])
})

test("the words of dx, as they came", () => {
	expect(heard("564.15s  INFO Build completed successfully in \x1b[33m551.61s\x1b[0m, launching app! 💫")).toBe("opened")
	expect(heard("613.57s  INFO Hot-patching: \x1b[32mcrates/projects/src/channels.rs\x1b[0m took \x1b[33m3923ms\x1b[0m")).toBe("patched")
	expect(heard("750.56s ERROR \x1b[31mBuild failed\x1b[0m: Failed to replay workspace crate 'duel'")).toBe("failed")
	expect(heard(" 24.66s  INFO Application [server] exited gracefully.")).toBe("closed")
	expect(heard(" 29.50s ERROR Application [server] exited with error: signal: 11 (SIGSEGV)")).toBe("crashed")
	expect(heard(" 47.09s ERROR rune-hot: patch /x/patch.so did not load: Failed to load library: /x/patch.so: cannot allocate memory in static TLS block")).toBe("lost")
	expect(heard("               \x1b[33m1\x1b[0m: Missing rustc args for replay: 'phone'")).toBe("lost")
	expect(heard("  1.00s  INFO something else")).toBeUndefined()

	expect(shown('                  {"$message_type":"diagnostic","message":"wrong","rendered":"error: wrong\\n --> a.rs:1\\n"}')).toBe("error: wrong\n --> a.rs:1")
	expect(shown('                  {"$message_type":"artifact","artifact":"/x"}')).toBeUndefined()
	expect(shown("                • Press \x1b[33m`r`\x1b[0m to rebuild the app")).toBeUndefined()
	expect(shown("1.0s ERROR words of the window")).toBe("1.0s ERROR words of the window")
})
