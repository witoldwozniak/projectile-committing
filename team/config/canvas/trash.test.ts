import { afterEach, beforeEach, expect, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import type { Storage } from "./store.ts"
import { rescue, Trash } from "./trash.ts"

const DAY = 24 * 60 * 60_000
const PLAN = ".projectile/new/Document.md"
let home: string
let tree: string
let storage: Storage
let ended: Set<string>
/** Conversations that OpenCode doesn't know. */
let unknown: Set<string>
/** What the issue "Lamps" says. Nothing: the tracker isn't there. */
let written: string | undefined
let heirs: Map<string, string>

beforeEach(() => {
	const root = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-trash-")))
	home = join(root, "lighthouse")
	tree = join(root, "worktree")
	for (const folder of [home, tree]) mkdirSync(folder)
	const kept = new Map<string, unknown>()
	storage = {
		get: async (key) => kept.get(key),
		set: async (key, value) => void kept.set(key, value),
		remove: async (key) => void kept.delete(key),
		// In parts, as OpenCode does it.
		scan: async ({ prefix, after }) => {
			const [first, second] = [...kept.keys()].filter((key) => key.startsWith(prefix) && (after === undefined || key > after)).sort()
			return { entries: first === undefined ? [] : [{ key: first }], ...(second !== undefined && { next: first }) }
		},
	}
	ended = new Set()
	unknown = new Set()
	written = ""
	heirs = new Map()
})
afterEach(() => rmSync(dirname(home), { recursive: true }))

const trash = (directory = home) =>
	new Trash(directory, home, 7, storage, {
		stands: async (session) => (unknown.has(session) ? "unknown" : ended.has(session) ? "ended" : "goes on"),
		heir: async (_, path) => heirs.get(path),
		written: async (of) => {
			if (written === undefined) throw new Error("no tracker")
			return of === home ? [{ name: 'the issue "Lamps"', text: written }] : []
		},
	})
function write(directory: string, path: string, text = path) {
	mkdirSync(dirname(join(directory, path)), { recursive: true })
	writeFileSync(join(directory, path), text)
}
const read = (directory: string, path: string) => readFileSync(join(directory, path), "utf8")

test("a new file goes to the trash after its conversation, and is deleted a week after the user knows", async () => {
	write(home, PLAN, "words")
	const it = trash()
	await it.made("ses_a", PLAN)
	// Who shows it later doesn't matter.
	await it.made("ses_b", PLAN)
	ended.add("ses_b")
	await it.sweep(DAY)
	expect(existsSync(join(home, PLAN))).toBe(true)
	ended.add("ses_a")
	await it.sweep(DAY)
	expect(existsSync(join(home, PLAN))).toBe(false)
	write(home, ".projectile/new/Sheet.sheet.json")
	const { folder, days, files, new: fresh } = await it.list()
	expect(fresh).toEqual([{ path: ".projectile/new/Sheet.sheet.json" }])
	expect([folder, days, files]).toEqual([join(home, ".projectile/trash"), 7, [{ id: files[0]!.id, path: PLAN }]])
	const { id } = files[0]!
	expect(readFileSync(join(folder, id, "file"), "utf8")).toBe("words")
	expect(read(home, ".projectile/trash/.gitignore")).toBe("*\n")
	// Nobody was told for a year.
	await it.sweep(365 * DAY)
	expect((await it.list()).files).toHaveLength(1)
	await it.told([id, "another"], 366 * DAY)
	// The first time counts.
	await it.told([id], 370 * DAY)
	expect((await it.list()).files).toEqual([{ id, path: PLAN, until: 373 * DAY }])
	await it.sweep(373 * DAY - 1)
	expect((await it.list()).files).toHaveLength(1)
	await it.sweep(373 * DAY)
	expect(readdirSync(folder)).toEqual([".gitignore"])
})

test("nothing else is touched", async () => {
	write(home, PLAN)
	write(home, "docs/guide.md")
	const theirs = ".projectile/trash/mine/letter.md"
	write(home, theirs)
	const it = trash()
	await it.made("ses_a", "docs/guide.md")
	ended.add("ses_a")
	await it.sweep(100 * DAY)
	// Nobody knows whose the new one is.
	for (const path of [PLAN, "docs/guide.md", theirs]) expect(read(home, path)).toBe(path)
	expect((await it.list()).files).toEqual([])
})

test("a file stays while an issue or a report leads to it, and while nobody can say", async () => {
	const path = ".projectile/new/Document 2.md"
	write(home, path)
	const it = trash()
	await it.made("ses_a", path)
	ended.add("ses_a")
	written = undefined
	await expect(it.sweep()).rejects.toThrow("no tracker")
	expect((await it.list()).new).toEqual([{ path }])
	for (written of [`See ${path}.`, "[the plan](.projectile/new/Document%202.md)"]) {
		await it.sweep()
		expect(existsSync(join(home, path))).toBe(true)
		expect((await it.list()).new).toEqual([{ path, linked: 'the issue "Lamps"' }])
	}
	written = "See .projectile/new/Document.md."
	await it.sweep()
	expect(existsSync(join(home, path))).toBe(false)
})

test("a file that another conversation shows is that one's then", async () => {
	write(home, PLAN)
	const it = trash()
	await it.made("ses_a", PLAN)
	ended.add("ses_a")
	heirs.set(PLAN, "ses_b")
	await it.sweep()
	heirs.clear()
	await it.sweep()
	expect(existsSync(join(home, PLAN))).toBe(true)
	ended.add("ses_b")
	await it.sweep()
	expect(existsSync(join(home, PLAN))).toBe(false)
})

test("a file of a conversation that hasn't begun goes only when nobody touches it for long", async () => {
	write(home, PLAN)
	const it = trash()
	unknown.add("ses_a")
	await it.made("ses_a", PLAN)
	const now = Date.now()
	await it.sweep(now + 6 * DAY)
	expect(existsSync(join(home, PLAN))).toBe(true)
	await it.sweep(now + 8 * DAY)
	expect(existsSync(join(home, PLAN))).toBe(false)
	// It began after all.
	unknown.clear()
	await it.sweep()
	expect(existsSync(join(home, PLAN))).toBe(true)
})

test("a file goes at once when its conversation was deleted, whoever saw it begin", async () => {
	for (const see of [(it: Trash) => it.sweep(), (it: Trash) => it.deleted("ses_a")]) {
		write(home, PLAN)
		const it = trash()
		unknown.add("ses_a")
		await it.made("ses_a", PLAN)
		unknown.delete("ses_a")
		await see(it)
		unknown.add("ses_a")
		await it.sweep()
		expect(existsSync(join(home, PLAN))).toBe(false)
	}
})

test("what was made in a worktree outlives it", async () => {
	write(tree, PLAN, "words")
	await trash(tree).made("ses_a", PLAN)
	ended.add("ses_a")
	// Nothing runs in the worktree any more.
	await trash(home).sweep()
	rmSync(tree, { recursive: true })
	write(home, PLAN, "another")
	const [file] = (await trash(home).list()).files
	expect(await trash(home).back("ses_b", file!.id)).toBe(".projectile/new/Document 2.md")
	expect([read(home, PLAN), read(home, ".projectile/new/Document 2.md")]).toEqual(["another", "words"])
	expect((await trash(home).list()).files).toEqual([])
	await expect(trash(home).back("ses_b", file!.id)).rejects.toThrow("isn't in the trash any more")
	// It is that conversation's now.
	ended.add("ses_b")
	await trash(home).sweep()
	expect((await trash(home).list()).files).toHaveLength(1)
})

test("a conversation that goes on has its files again", async () => {
	write(tree, PLAN, "words")
	const it = trash(tree)
	await it.made("ses_a", PLAN)
	ended.add("ses_a")
	await it.sweep()
	expect(existsSync(join(tree, PLAN))).toBe(false)
	ended.clear()
	await it.sweep()
	expect(read(tree, PLAN)).toBe("words")
	expect((await it.list()).files).toEqual([])
})

test("two folders of a project that look at once lose nothing", async () => {
	for (let number = 1; number <= 20; number++) {
		write(tree, `.projectile/new/Document ${number}.md`)
		await trash(tree).made("ses_a", `.projectile/new/Document ${number}.md`)
	}
	ended.add("ses_a")
	await Promise.all([trash(tree).sweep(), trash(home).sweep()])
	const { files } = await trash(home).list()
	expect(new Set(files.map(({ path }) => path)).size).toBe(20)
	expect(readdirSync(join(home, ".projectile/trash"))).toHaveLength(21)
})

test("a file is kept in the project, and never over another one", async () => {
	const it = trash()
	for (const [path, as, kept] of [
		[PLAN, undefined, "Document.md"],
		[PLAN, undefined, "Document 2.md"],
		[PLAN, "docs/plans/lamp.md", "docs/plans/lamp.md"],
		[".projectile/new/Sheet 2.sheet.json", undefined, "Sheet 2.sheet.json"],
		[".projectile/new/Sheet 2.sheet.json", undefined, "Sheet 3.sheet.json"],
	] as const) {
		write(home, path, String(kept))
		await it.made("ses_a", path)
		expect(await it.keep(path, as)).toBe(kept)
		expect([read(home, kept), existsSync(join(home, path))]).toEqual([kept, false])
	}
	// The trash has nothing to do with them any more.
	ended.add("ses_a")
	await it.sweep()
	expect((await it.list()).files).toEqual([])
})

test("what can't be kept stays and is said", async () => {
	write(home, PLAN, "words")
	write(home, "taken.md")
	write(home, "a file")
	symlinkSync(tree, join(home, "out"))
	const it = trash()
	for (const [as, why] of [
		["taken.md", "There is a"],
		["../plan.md", "outside the project"],
		["out/plan.md", "outside the project"],
		["a file/plan.md", "is no folder"],
		[".github/plan.md", "begins with a dot"],
		["docs/.git/plan.md", "begins with a dot"],
		["plan.txt", 'with ".md" at its end'],
	]) {
		await expect(it.keep(PLAN, as)).rejects.toThrow(why)
		expect(read(home, PLAN)).toBe("words")
	}
	await expect(it.keep("taken.md")).rejects.toThrow("in the project already")
	await expect(it.keep(".projectile/new/none.md")).rejects.toThrow("There is no file")
})

test("a linked file leaves its worktree, so that the link still leads to it when that is removed", async () => {
	writeFileSync(join(tree, ".git"), "gitdir: elsewhere")
	write(tree, PLAN, "words")
	const it = trash(tree)
	await it.made("ses_a", PLAN)
	written = `See ${PLAN}.`
	await it.sweep()
	expect(existsSync(join(tree, PLAN))).toBe(true)
	ended.add("ses_a")
	// Another file has the name, and it isn't replaced.
	write(home, PLAN, "another")
	await it.sweep()
	expect([read(tree, PLAN), read(home, PLAN)]).toEqual(["words", "another"])
	rmSync(join(home, PLAN))
	await it.sweep()
	expect([existsSync(join(tree, PLAN)), read(home, PLAN)]).toEqual([false, "words"])
	await it.sweep()
	expect(read(home, PLAN)).toBe("words")
	// It is still a new file of that conversation.
	written = ""
	await it.sweep()
	expect((await it.list()).files.map(({ path }) => path)).toEqual([PLAN])
})

test("a linked file stays when the link names the worktree, and in a folder of the project", async () => {
	writeFileSync(join(tree, ".git"), "gitdir: elsewhere")
	const inner = join(home, "docs")
	for (const directory of [tree, inner]) {
		write(directory, PLAN, "words")
		await trash(directory).made("ses_a", PLAN)
	}
	ended.add("ses_a")
	written = `See ${join(tree, PLAN)}.`
	await trash().sweep()
	expect([existsSync(join(tree, PLAN)), existsSync(join(inner, PLAN)), existsSync(join(home, PLAN))]).toEqual([true, true, false])
})

test("nothing goes with a worktree that is removed by force", async () => {
	write(tree, PLAN, "words")
	write(home, PLAN, "another")
	await rescue(tree, home)
	expect([read(home, PLAN), read(home, ".projectile/new/Document 2.md")]).toEqual(["another", "words"])
	expect(existsSync(join(tree, PLAN))).toBe(false)
})

test("a file of a conversation that goes on is never deleted, wherever it came from", async () => {
	for (const gone of [false, true]) {
		mkdirSync(tree, { recursive: true })
		write(tree, PLAN, "words")
		await trash(tree).made("ses_a", PLAN)
		ended.add("ses_a")
		await trash(home).sweep()
		const { files } = await trash(home).list()
		await trash(home).told(files.map(({ id }) => id), DAY)
		ended.clear()
		if (gone) rmSync(tree, { recursive: true })
		// Nobody has opened the worktree since, so only the main folder's plugin looks.
		await Promise.all([trash(home).sweep(100 * DAY), trash(home).sweep(100 * DAY)])
		expect(read(gone ? home : tree, PLAN)).toBe("words")
		expect((await trash(home).list()).files).toEqual([])
	}
	// It is still that conversation's.
	ended.add("ses_a")
	await trash(home).sweep()
	expect((await trash(home).list()).files).toHaveLength(1)
})

test("only the numbers of the app's own names are counted on", async () => {
	for (const [name, next] of [["Budget 2026.md", "Budget 2026 (2).md"], ["Sheet 2.sheet.json", "Sheet 3.sheet.json"], ["3D build.blend", "3D build 2.blend"]]) {
		write(home, name!)
		write(home, `.projectile/new/${name}`)
		expect(await trash().keep(`.projectile/new/${name}`)).toBe(next!)
	}
	write(home, PLAN)
	await expect(trash().keep(PLAN, "docs/a\nb.md")).rejects.toThrow("can't be read")
})

test("the trash looks once more before it deletes, and waits anew when nobody can say", async () => {
	const thrown = async () => {
		written = ""
		write(home, PLAN, "words")
		await trash().made("ses_a", PLAN)
		// It may have gone over to the other one before.
		for (const session of ["ses_a", "ses_b"]) ended.add(session)
		await trash().sweep(DAY)
		await trash().told((await trash().list()).files.map(({ id }) => id), DAY)
	}
	const isBack = async () => existsSync(join(home, PLAN)) && (await trash().list()).files.length === 0
	await thrown()
	written = `See ${PLAN}.`
	await trash().sweep(8 * DAY)
	expect(await isBack()).toBe(true)
	await thrown()
	heirs.set(PLAN, "ses_b")
	await trash().sweep(8 * DAY)
	expect(await isBack()).toBe(true)
	heirs.clear()
	await thrown()
	written = undefined
	await trash().sweep(8 * DAY)
	expect((await trash().list()).files.map(({ until }) => until)).toEqual([15 * DAY])
	written = ""
	await trash().sweep(15 * DAY - 1)
	expect((await trash().list()).files).toHaveLength(1)
	await trash().sweep(15 * DAY)
	expect((await trash().list()).files).toEqual([])
	expect(existsSync(join(home, PLAN))).toBe(false)
})

test("a file that is kept while others throw it away is in one place", async () => {
	for (let round = 0; round < 150; round++) {
		const path = `.projectile/new/Round ${round} a.md`
		write(tree, path, "words")
		await trash(tree).made("ses_a", path)
		ended.add("ses_a")
		await Promise.allSettled([trash(tree).keep(path), trash(home).sweep(), trash(tree).sweep(), trash(home).sweep()])
		const { files } = await trash(home).list()
		const places = [existsSync(join(tree, path)), existsSync(join(tree, `Round ${round} a.md`)), files.some((file) => file.path === path)]
		expect(places.filter(Boolean)).toHaveLength(1)
	}
	expect(readdirSync(join(tree, ".projectile/new")).filter((name) => name !== ".gitignore")).toEqual([])
})
