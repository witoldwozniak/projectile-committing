import { afterAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import type { Rule } from "../setups/denied.ts"
import { rules } from "../tasks/modes.ts"
import { closed, EACH, judged, kept, moved, type Place, protects, reading, shown } from "./contents.ts"
import type { Match } from "./search.ts"

const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-contents-")))
afterAll(() => rmSync(home, { recursive: true, force: true }))
const folder = join(home, "work")
mkdirSync(join(folder, "deep"), { recursive: true })
for (const name of [".env", ".env.local", ".env.example", "notes", "deep/app.env"]) writeFileSync(join(folder, name), "x")
symlinkSync(".env", join(folder, "settings"))
const place: Place = { folder, project: folder, rules: rules("accept_edits", []) }
const rule = (action: string, resource: string, effect: Rule["effect"]): Rule => ({ action, resource, effect })
/** Of the user's own settings, which name no file. */
const asksAll = [rule("*", "*", "ask")]
const secrets = [".env", ".env.local", "deep/app.env", "settings"]

test("a file counts under the name it has and under the one it really is", () => {
	for (const path of secrets) for (const one of [path, join(folder, path)]) expect([one, reading(one, place)]).toEqual([one, "ask"])
	// It can set secrets, too.
	for (const action of ["read", "edit"]) expect([action, judged(action, ".envrc", place)]).toEqual([action, { effect: "ask", named: true }])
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
	const all = [place.rules, rules("ask_first", []), asksAll, rules("full_access", [read("deep/*", "deny")]), [read("*", "allow"), read("deep/?otes", "ask"), rule("re*", "../*", "deny")], []]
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
	expect(kept(rules("accept_edits", []))).toEqual(["*.env", "*.env.*", "*.envrc", "*.git/*config", "*.git/*config.worktree"])
	expect(kept(rules("full_access", []))).toEqual([])
	expect(kept(rules("ask_first", []))).toEqual(["*.env", "*.env.*", "*.envrc", "*.git/*config", "*.git/*config.worktree"])
	expect(kept(asksAll)).toEqual(["*"])
	const read = (resource: string, effect: Rule["effect"]): Rule => ({ action: "read", resource, effect })
	expect(kept([read("*", "allow"), read("a", "deny"), read("b", "ask"), read("a", "allow")])).toEqual(["b"])
	expect(kept([])).toEqual(["*"])
})

test("a search in one file, and a new name for one, count like reading it", () => {
	const search = (path: string, before: Rule["effect"] = "allow", where = place) => protects({ action: "grep", paths: [path], before }, where).map((one) => one.effect)
	for (const mode of ["accept_edits", "ask_first"] as const) {
		const where = { ...place, rules: rules(mode, []) }
		for (const path of secrets) expect([mode, path, search(path, "allow", where)]).toEqual([mode, path, ["ask"]])
		for (const path of ["notes", ".env.example", ".", "deep", "gone.env"]) expect([mode, path, search(path, "allow", where)]).toEqual([mode, path, []])
	}
	// Where all reading is a question, what the user allowed for good counts for a search too.
	const first = { ...place, rules: asksAll }
	for (const path of ["notes", ...secrets]) for (const before of ["ask", "allow"] as const) expect([path, search(path, before, first)]).toEqual([path, []])
	const closed = { ...place, rules: [...asksAll, rule("read", "notes", "deny")] }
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
		for (const mode of ["accept_edits", "ask_first"] as const) {
			const where = { ...place, rules: rules(mode, []) }
			for (const path of secrets) expect([mode, action, path, step(action, path, where)]).toEqual([mode, action, path, ["ask"]])
			for (const path of ["notes", ".env.example", "."]) expect([mode, action, path, step(action, path, where)]).toEqual([mode, action, path, []])
		}
		// Rules that name nothing leave it to the user, and full access asks about nothing.
		for (const rulesOf of [asksAll, rules("full_access", [])]) expect([action, step(action, ".env", { ...place, rules: rulesOf })]).toEqual([action, []])
	}
	// Only a file whose reading is a question has secrets, not each that a role asks about.
	expect(step("edit", "notes", { ...place, rules: [...place.rules, rule("edit", "notes", "ask")] })).toEqual([])
	// Rules that let an agent change it do so.
	expect(step("edit", ".env", { ...place, rules: [...place.rules, rule("edit", "*", "allow")] })).toEqual([])
	expect(judged("read", ".env", place)).toEqual({ effect: "ask", named: true })
})

test("a change of what Git or OpenCode runs is asked about, whatever was allowed for good", () => {
	const step = (path: string, where = place, action = "edit") => protects({ action, paths: [path], before: "allow" }, where)
	mkdirSync(join(folder, ".git/hooks"), { recursive: true })
	symlinkSync(".git/hooks", join(folder, "scripts"))
	const git = [".git/config", ".git/hooks/pre-commit", "sub/.git", "sub/.git/config", ".git/modules/sub/config", "bare.git/config", ".GIT/config", join(folder, ".git/config"), "scripts/pre-commit", join(home, "other/.git/config")]
	const opencode = [".opencode/plugins/a.ts", "sub/.opencode/opencode.json", "opencode.json", "sub/opencode.jsonc", ".claude/skills/a/SKILL.md", ".agents/skills/a/SKILL.md"]
	for (const mode of ["accept_edits", "ask_first"] as const) {
		const where = { ...place, rules: rules(mode, []) }
		for (const [paths, why] of [[git, "Git runs programs that are named here."], [opencode, "OpenCode takes settings, programs or skills for agents from here."]] as const)
			for (const path of paths) {
				expect([mode, path, step(path, where)]).toEqual([mode, path, [{ effect: "ask", why }]])
				// Reading them stays free, but for what can hold the password of a remote.
				expect([mode, path, step(path, where, "read").length]).toEqual([mode, path, /git\/.*config$/i.test(path) && !path.startsWith(".GIT") ? 1 : 0])
			}
		for (const path of ["notes", ".gitignore", ".github/workflows/a.yml", "git/config", "src/opencode.rs", "digit"]) expect([mode, path, step(path, where)]).toEqual([mode, path, []])
	}
	for (const path of [...git, ...opencode]) {
		expect([path, step(path, { ...place, rules: rules("full_access", []), full: true })]).toEqual([path, []])
		// Without a mode the user's own rules hold, and OpenCode's allow every change.
		for (const own of [[rule("*", "*", "allow")], asksAll, []]) expect([path, step(path, { ...place, rules: own })[0]?.effect]).toEqual([path, "ask"])
	}
	// A role that may change only some places: it's asked about there, and nothing is said about the rest, which is denied.
	const role = rules("accept_edits", [rule("edit", "*", "deny"), rule("edit", "docs/*", "allow")])
	expect(step("docs/.git/config", { ...place, rules: role })).toHaveLength(1)
	expect(step(".git/config", { ...place, rules: role })).toEqual([])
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
