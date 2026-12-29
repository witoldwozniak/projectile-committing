import { afterAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import type { Rule } from "../setups/denied.ts"
import { rules } from "../tasks/modes.ts"
import { kept, type Match, moved, reading, renamed, searched, shown } from "./contents.ts"

const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-contents-")))
afterAll(() => rmSync(home, { recursive: true, force: true }))
const folder = join(home, "work")
mkdirSync(join(folder, "deep"), { recursive: true })
for (const name of [".env", ".env.local", ".env.example", "notes", "deep/app.env"]) writeFileSync(join(folder, name), "x")
symlinkSync(".env", join(folder, "settings"))
const place = { folder, project: folder, rules: rules("accept_edits", []) }
const secrets = [".env", ".env.local", "deep/app.env", "settings"]

test("a file counts under the name it has and under the one it really is", () => {
	for (const path of secrets) for (const one of [path, join(folder, path)]) expect([one, reading(one, place)]).toEqual([one, "ask"])
	for (const path of [".env.example", "notes", join(folder, "notes")]) expect([path, reading(path, place)]).toEqual([path, "allow"])
	for (const path of secrets) expect(reading(path, { ...place, rules: rules("full_access", []) })).toBe("allow")
	expect(reading("notes", { ...place, rules: rules("full_access", [{ action: "read", resource: "notes", effect: "deny" }]) })).toBe("deny")
	// A folder in no repository.
	expect(reading(".env", { ...place, project: "/" })).toBe("ask")
})

test("the names that are kept are those the rules still ask about", () => {
	expect(kept(rules("accept_edits", []))).toEqual(["*.env", "*.env.*"])
	expect(kept(rules("full_access", []))).toEqual([])
	expect(kept(rules("ask_first", []))).toEqual(["*"])
	const read = (resource: string, effect: Rule["effect"]): Rule => ({ action: "read", resource, effect })
	expect(kept([read("*", "allow"), read("a", "deny"), read("b", "ask"), read("a", "allow")])).toEqual(["b"])
	expect(kept([])).toEqual(["*"])
})

test("a search in one file, and a new name for one, count like reading it", () => {
	for (const path of secrets) expect([path, searched(path, place)?.effect]).toEqual([path, "ask"])
	for (const path of ["notes", ".env.example", ".", "deep", "gone.env"]) expect([path, searched(path, place)]).toEqual([path, undefined])
	const patch = (from: string, file: string) => ({ files: [{ file, patch: `Index: ${join(folder, from)}\n====\n` }] })
	expect(moved(patch("notes", "other"), folder)).toEqual([{ from: join(folder, "notes"), to: "other" }])
	expect(moved(patch("notes", "notes"), folder)).toEqual([])
	for (const path of secrets) expect(renamed(patch(path, "other"), place)?.effect).toBe("ask")
	expect(renamed(patch(".env", ".env"), place)).toBeUndefined()
	expect(renamed(patch("notes", ".env"), place)).toBeUndefined()
	for (const nothing of [undefined, {}, { files: "x" }, { files: [{}] }]) expect(renamed(nothing, place)).toBeUndefined()
})

const match = (path: string, line = 1, text = "lamp"): Match => ({ entry: { path }, line, text, submatches: [] })
test("what is told about a search is the same, whether something is in a kept file or not", () => {
	const plain = [match("notes"), match("notes", 2), match(".env.example")]
	const mixed = [...secrets.map((path) => match(path, 1, "secret")), ...plain, match(".env", 9, "secret")]
	expect(shown(mixed, false, undefined, place)).toEqual(shown(plain, false, undefined, place))
	expect(shown(secrets.map((path) => match(path)), false, undefined, place)).toEqual(shown([], false, undefined, place))
	// Also where the agent chose how much it gets.
	for (const limit of [1, 2, 3, 4]) expect(shown(mixed, false, limit, place)).toEqual(shown(plain, false, limit, place))
	expect(shown(mixed, false, 3, place).metadata).toEqual({ matches: 3, truncated: false })
	expect(shown(mixed, false, 2, place).metadata).toEqual({ matches: 2, truncated: true })
	expect(shown(mixed, false, undefined, place).content).toContain(`${join(folder, "notes")}:\n  Line 1: lamp\n  Line 2: lamp\n`)
})

test("a long result is cut and says so", () => {
	const { content, metadata } = shown(Array.from({ length: 100 }, (_, line) => match("notes", line, "x".repeat(2000))), false, undefined, place)
	expect(Buffer.byteLength(content)).toBeLessThan(50 * 1024)
	expect(metadata.truncated).toBe(true)
	expect(content).toContain("Results are truncated")
})
