import { expect, test } from "bun:test"
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { BLOOD, blood, computer, installer, missing, noDownload, plan, type Computer } from "./needs.ts"

/** A computer with these programs, and what each says of its version. */
const having = (programs: Record<string, string>, files: string[] = []): Computer => ({
	home: "/home/someone",
	which: (program) => (program in programs ? `/usr/bin/${program}` : null),
	exists: (path) => files.includes(path),
	complains: () => "error: toolchain 'projectile-committing-asks' is not installed",
	free: () => 100e9,
	version: (path) => programs[path.slice("/usr/bin/".length)] ?? "",
})
const all = { cargo: "", cc: "", clang: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", "ld.lld": "" }

test("all that is missing is said at once, with the command for it", () => {
	const said = missing(having({}))
	for (const what of ["`cargo`", "`cc`", "`clang`", "`ld.lld`"]) expect(said).toContain(what)
	expect(said).toContain("`sudo dnf install rustup gcc clang lld`, then `rustup-init`")
	expect(missing(having(all))).toBe("")
	const { "ld.lld": _, ...most } = all
	expect(missing(having(most))).toContain("`sudo dnf install lld`\n")
})

test("a cargo that isn't rustup's counts as missing, because it ignores the version that is needed", () => {
	const fedoras = missing({ ...having(all), complains: () => "error: no such command: `+projectile-committing-asks`\n\nhelp: invoke `cargo` through `rustup`" })
	expect(fedoras).toContain("The one at /usr/bin/cargo always uses its own version of Rust")
	expect(fedoras).toContain("`sudo dnf install rustup`, then `rustup-init`")
})

test("the time and the space are said first, and too little space is found", () => {
	const first = plan(having(all), "/repository/target")
	expect(first.said).toContain("about 15 minutes")
	expect(first.said).toContain("up to 6 GB")
	// What only voice needs is no reason to stop, and is said all the same.
	for (const words of ["pw-cat", "https://anoma.ly/hex/", "everything else works without them"]) expect(first.said).toContain(words)
	expect(first.tooLittle).toBeUndefined()
	const again = plan(having(all, ["/repository/target/release/projectile-committing"]), "/repository/target")
	expect(again.said).toContain("up to 2 GB")
	// Stopped before it was through.
	expect(plan(having(all, ["/repository/target/release"]), "/repository/target").said).toBe(first.said)
	const full = (path: string) => ({ ...having(all), free: (at: string) => (at === path ? 1.5e9 : 100e9) })
	const phone = plan(having(all), "/repository/target", true).said
	expect([phone.includes("The phone's part takes about 10 minutes more."), phone.includes("up to 10 GB")]).toEqual([true, true])
	const page = "/repository/target/phone-small/wasm32-unknown-unknown/release/phone-page.wasm"
	expect(plan(having(all, ["/repository/target/release/projectile-committing", page]), "/repository/target", true).said).toContain("up to 3 GB")
	for (const path of ["/repository/target", "/home/someone"]) expect(plan(full(path), "/repository/target").tooLittle).toBe("Only 1.5 GB are free.")
})

test("a Clang that is too old counts as missing, and a newer one doesn't", () => {
	const clang = (version: string) => missing(having({ ...all, clang: version }))
	expect(clang("Ubuntu clang version 15.0.7")).toContain("Clang 16 or newer")
	expect(clang("nonsense")).toContain("Clang 16 or newer")
	for (const version of [16, 18, 21, 23]) expect(clang(`clang version ${version}.0.1`)).toBe("")
})

test("only the version of Blood that the tracker names counts", () => {
	const own = `/home/someone/.blood/toolchains/v${BLOOD}/blood`
	expect(blood(having({}))).toBeUndefined()
	expect(blood(having({ blood: "blood 0.0.250 (store)" }))).toBeUndefined()
	expect(blood(having({ blood: `blood ${BLOOD} (store)` }))).toBe("/usr/bin/blood")
	expect(blood(having({ blood: "blood 0.1.0 (store)" }, [own]))).toBe(own)
	expect(readFileSync(join(import.meta.dir, "../tracker/package.blood"), "utf8")).toContain(`toolchain: "${BLOOD}"`)
})

test("another installer than the known one isn't kept, and so not run", async () => {
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-needs-"))
	const other = installer(having({}), folder, async () => new Response("echo something else"))
	expect(other).rejects.toThrow("wasn't run")
	await other.catch(() => {})
	expect(await Bun.file(join(folder, "install-blood.sh")).exists()).toBe(false)
	rmSync(folder, { recursive: true })
})

test("a download that failed is said in one sentence, and other errors aren't taken for one", () => {
	const zig = `  terminal build: \`zig build -Demit-lib-vt=true\` failed (exit status: 1); zig's stderr, last 3 of 3 lines:
  zig-pkg/translate_c/build.zig.zon:12:20: error: unable to discover remote git server capabilities: ReadFailed
              .url = "git+https://codeberg.org/ziglang/arocc#d0c8c4d9",
                     ^~~~~~~~~`
	expect(noDownload(zig)).toStartWith("A download from codeberg.org failed. Try again later")
	const cargo = "\x1b[1m\x1b[91merror\x1b[0m: failed to download from `https://static.crates.io/crates/serde/1.0.0/download`\n\nCaused by:\n  [6] Could not resolve host: static.crates.io"
	expect(noDownload(cargo)).toStartWith("A download from static.crates.io failed.")
	expect(noDownload("error: Could not resolve host")).toStartWith("A download failed.")
	expect(noDownload("error[E0308]: mismatched types\n --> src/main.rs:1:1\nerror: could not compile `x`")).toBeUndefined()
})

test("cargo is asked for real whether it is rustup's", () => {
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-needs-"))
	const cargo = join(folder, "cargo")
	const lacks = (says: string, status: number) => {
		writeFileSync(cargo, `#!/bin/sh\n[ "$1" = +projectile-committing-asks ] && echo "${says}" >&2\nexit ${status}\n`)
		chmodSync(cargo, 0o755)
		return missing({ ...computer, which: (program) => (program === "cargo" ? cargo : "/usr/bin/there"), version: () => "clang version 21.1.8" })
	}
	// What each of them says, recorded with rustup and cargo 1.99.
	expect(lacks("error: toolchain 'projectile-committing-asks' is not installed", 1)).toBe("")
	expect(lacks("error: no such command: \\`+projectile-committing-asks\\`", 101)).toContain("always uses its own version of Rust")
	rmSync(folder, { recursive: true })
})
