import { afterAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import type { Rule } from "../setups/denied.ts"
import { rules } from "../tasks/modes.ts"
import { kept, moved, reading, renamed, searched, shown } from "./contents.ts"
import type { Match } from "./search.ts"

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

const match = (path: string, line = 1, text = "lamp"): Match => ({ entry: { path, type: "file" }, line, offset: 0, text, submatches: [] })
test("the result names what was left out, and says when it is cut", () => {
	const found = [match("notes"), match("notes", 2), match("deep/b")]
	const all = shown(found, 3, [".env"], folder, folder)
	expect(all.metadata).toEqual({ matches: 3, truncated: false })
	expect(all.content).toStartWith(`Found 3 matches\n${join(folder, "notes")}:\n  Line 1: lamp\n  Line 2: lamp\n\n${join(folder, "deep/b")}:\n  Line 1: lamp\n\n(Not searched: .env. `)
	expect(shown(found, 2, [".env"], folder, folder).metadata).toEqual({ matches: 2, truncated: true })
	// Its paths are from the folder of the conversation.
	expect(shown([match("b")], 3, ["app.env"], join(folder, "deep"), folder)).toMatchObject({ output: [{ entry: { path: "deep/b" } }], content: expect.stringContaining("(Not searched: deep/app.env. ") })
	expect(shown([], 3, Array.from({ length: 12 }, (_, at) => `${10 + at}.env`), folder, folder).content).toContain("19.env, and 2 more. ")
	const long = shown(Array.from({ length: 100 }, (_, line) => match("notes", line, "x".repeat(2000))), 100, [".env"], folder, folder)
	expect(Buffer.byteLength(long.content)).toBeLessThan(50 * 1024)
	expect(long.metadata.truncated).toBe(true)
})
