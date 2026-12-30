import { afterAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import type { Rule } from "../setups/denied.ts"
import { rules } from "../tasks/modes.ts"
import { closed, EACH, judged, kept, moved, protects, reading, shown } from "./contents.ts"
import type { Match } from "./search.ts"

const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-contents-")))
afterAll(() => rmSync(home, { recursive: true, force: true }))
const folder = join(home, "work")
mkdirSync(join(folder, "deep"), { recursive: true })
for (const name of [".env", ".env.local", ".env.example", "notes", "deep/app.env"]) writeFileSync(join(folder, name), "x")
symlinkSync(".env", join(folder, "settings"))
const place = { folder, project: folder, rules: rules("accept_edits", []) }
const rule = (action: string, resource: string, effect: Rule["effect"]): Rule => ({ action, resource, effect })
const secrets = [".env", ".env.local", "deep/app.env", "settings"]

test("a file counts under the name it has and under the one it really is", () => {
	for (const path of secrets) for (const one of [path, join(folder, path)]) expect([one, reading(one, place)]).toEqual([one, "ask"])
	for (const path of [".env.example", "notes", join(folder, "notes")]) expect([path, reading(path, place)]).toEqual([path, "allow"])
	for (const path of secrets) expect(reading(path, { ...place, rules: rules("full_access", []) })).toBe("allow")
	expect(reading("notes", { ...place, rules: rules("full_access", [{ action: "read", resource: "notes", effect: "deny" }]) })).toBe("deny")
	// A folder in no repository.
	expect(reading(".env", { ...place, project: "/" })).toBe("ask")
})

test("very many files at once count like each by itself", () => {
	const names = [".env", ".env.local", ".env.example", "notes", "a.env/b", "ENV", ".envrc", "deep/app.env"]
	mkdirSync(join(folder, "deep/work"), { recursive: true })
	symlinkSync("deep", join(folder, "down"))
	const read = (resource: string, effect: Rule["effect"]) => rule("read", resource, effect)
	const all = [place.rules, rules("ask_first", []), rules("full_access", [read("deep/*", "deny")]), [read("*", "allow"), read("deep/?otes", "ask"), rule("re*", "../*", "deny")], []]
	for (const [at, one] of all.entries())
		for (const [here, project] of [[folder, folder], [join(folder, "deep"), folder], [folder, "/"], [join(folder, "deep/work"), join(folder, "deep")]])
			for (const root of [folder, join(folder, "deep"), join(folder, "down"), home]) {
				const where = { folder: here!, project: project!, rules: one }
				const paths = names.map((path) => ({ path }))
				expect([at, here, project, root, closed(paths, root, where)]).toEqual([at, here, project, root, paths.filter(({ path }) => reading(join(root, path), where) !== "allow")])
			}
	const many = Array.from({ length: 200_000 }, (_, at) => ({ path: `packages/one/src/deep/file${at}.ts` }))
	const before = performance.now()
	expect(closed([...many, { path: "x/.env" }], folder, place)).toEqual([{ path: "x/.env" }])
	expect(performance.now() - before).toBeLessThan(2000)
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
	const search = (path: string, before: Rule["effect"] = "allow", where = place) => protects({ action: "grep", paths: [path], before }, where).map((one) => one.effect)
	for (const path of secrets) expect([path, search(path)]).toEqual([path, ["ask"]])
	for (const path of ["notes", ".env.example", ".", "deep", "gone.env"]) expect([path, search(path)]).toEqual([path, []])
	// Where all reading is a question, what the user allowed for good counts for a search too.
	const first = { ...place, rules: rules("ask_first", []) }
	for (const path of ["notes", ...secrets]) for (const before of ["ask", "allow"] as const) expect([path, search(path, before, first)]).toEqual([path, []])
	const closed = { ...place, rules: rules("ask_first", [rule("read", "notes", "deny")]) }
	expect(search("notes", "ask", closed)).toEqual(["deny"])
	const patch = (from: string, file: string) => ({ files: [{ file, patch: `Index: ${join(folder, from)}\n====\n` }] })
	expect(moved(patch("notes", "other"), folder)).toEqual([{ from: join(folder, "notes"), to: "other" }])
	expect(moved(patch("notes", "notes"), folder)).toEqual([])
	const rename = (metadata: any, where = place) => protects({ action: "edit", paths: [], metadata, before: "allow" }, where).map((one) => one.effect)
	for (const path of secrets) expect(rename(patch(path, "other"))).toEqual(["ask"])
	for (const none of [patch(".env", ".env"), patch("notes", ".env"), undefined, {}, { files: "x" }, { files: [{}] }]) expect(rename(none)).toEqual([])
	expect(rename(patch("notes", "other"), first)).toEqual([])
})

test("a file with secrets is asked about, whatever was allowed for good", () => {
	const step = (action: string, path: string, where = place) => protects({ action, paths: [path], before: "allow" }, where).map((one) => one.effect)
	for (const action of ["read", "edit"]) {
		for (const path of secrets) expect([action, path, step(action, path)]).toEqual([action, path, ["ask"]])
		for (const path of ["notes", ".env.example", "."]) expect([action, path, step(action, path)]).toEqual([action, path, []])
		// Rules that name nothing leave it to the user, and full access asks about nothing.
		for (const mode of ["ask_first", "full_access"] as const) expect([action, mode, step(action, ".env", { ...place, rules: rules(mode, []) })]).toEqual([action, mode, []])
	}
	// Only a file whose reading is a question has secrets, not each that a role asks about.
	expect(step("edit", "notes", { ...place, rules: [...place.rules, rule("edit", "notes", "ask")] })).toEqual([])
	// Rules that let an agent change it do so.
	expect(step("edit", ".env", { ...place, rules: [...place.rules, rule("edit", "*", "allow")] })).toEqual([])
	expect(judged("read", ".env", place)).toEqual({ effect: "ask", named: true })
})

test("the window knows the end of an approval that comes again", async () => {
	expect(await Bun.file(new URL("../../../format/each-time.json", import.meta.url)).json()).toEqual({ ends: EACH })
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
