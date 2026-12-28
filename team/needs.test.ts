import { expect, test } from "bun:test"
import { mkdtempSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { BLOOD, blood, installer, missing, type Computer } from "./needs.ts"

/** A computer with these programs, and what each says of its version. */
const having = (programs: Record<string, string>, files: string[] = []): Computer => ({
	home: "/home/someone",
	which: (program) => (program in programs ? `/usr/bin/${program}` : null),
	exists: (path) => files.includes(path),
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
