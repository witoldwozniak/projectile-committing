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

/** The user's own Git. */
function git(directory: string, ...words: string[]) {
	const ran = Bun.spawnSync(["git", "-c", "user.name=A", "-c", "user.email=a@example.com", ...words], { cwd: directory })
	if (ran.exitCode !== 0) throw new Error(`git ${words.join(" ")}: ${ran.stderr}`)
	return String(ran.stdout)
}
/** A repository with a commit in it. */
function committed(files: Record<string, string>) {
	git(home, "init", "-q")
	for (const [path, text] of Object.entries(files)) write(home, path, text)
	git(home, "add", "-A")
	git(home, "commit", "-qm", "Begin")
}
const status = () => git(home, "status", "--porcelain", "--untracked-files=all", "--", ":!.projectile")
const thrown = async () => (await trash().list()).files.map(({ path }) => path)

test("what the user throws away goes back to where it was", async () => {
	write(home, "docs/a.md", "words")
	write(home, "docs/deep/b.md", "more")
	const it = trash()
	const file = await it.throwAway("docs/a.md")
	const folder = await it.throwAway("docs")
	expect(existsSync(join(home, "docs"))).toBe(false)
	expect((await thrown()).sort()).toEqual(["docs", "docs/a.md"])
	// Nobody else brings it back, although no conversation has ended.
	await it.sweep()
	expect((await thrown()).length).toBe(2)
	expect(await it.back("ses_a", file)).toBe("docs/a.md")
	expect(await it.back("ses_a", folder).catch((problem) => problem.message)).toContain("was changed since")
	rmSync(join(home, "docs"), { recursive: true })
	expect(await it.back("ses_a", folder)).toBe("docs")
	expect(read(home, "docs/deep/b.md")).toBe("more")
	expect(await thrown()).toEqual([])
})

test("what the user threw away is deleted after its days", async () => {
	write(home, "a.md")
	const it = trash()
	await it.throwAway("a.md")
	await it.sweep(Date.now() + 6.9 * DAY)
	expect(await thrown()).toEqual(["a.md"])
	await it.sweep(Date.now() + 7.1 * DAY)
	expect(await thrown()).toEqual([])
})

test("only what is in the project is thrown away", async () => {
	committed({ "a.md": "a" })
	write(tree, "theirs.md")
	symlinkSync(tree, join(home, "way"))
	for (const path of ["", ".", "..", "../worktree/theirs.md", "way/theirs.md", ".git", ".git/HEAD", ".projectile/trash", "nothing.md"])
		expect([path, await trash().throwAway(path).then(() => "gone", () => "refused")]).toEqual([path, "refused"])
	for (const path of ["", "../worktree/theirs.md", "way/theirs.md", "a.md/b", "nothing.md"]) expect([path, await trash().discard(path).then(() => "gone", () => "refused")]).toEqual([path, "refused"])
	// The link itself is in the project.
	await trash().throwAway("way")
	expect([read(tree, "theirs.md"), existsSync(join(home, "way"))]).toEqual(["theirs.md", false])
})

test("each kind of change is taken back, and that is undone with what was noted for the next commit", async () => {
	committed({ "a [b].md": "one\n", "gone.md": "x\n", "both.md": "one\n" })
	write(home, "a [b].md", "two\n")
	write(home, "both.md", "noted\n")
	git(home, "add", "both.md")
	write(home, "both.md", "written\n")
	write(home, "new.md", "new\n")
	write(home, "noted.md", "new\n")
	git(home, "add", "noted.md")
	const it = trash()
	for (const [path, before] of [["a [b].md", "one\n"], ["both.md", "one\n"], ["new.md", undefined], ["noted.md", undefined]] as const) {
		const [was, stood] = [read(home, path), status()]
		const id = (await it.discard(path))!
		expect([path, existsSync(join(home, path)) ? read(home, path) : undefined]).toEqual([path, before])
		expect(status()).not.toContain(path)
		expect(await it.back("ses_a", id)).toBe(path)
		expect([read(home, path), status()]).toEqual([was, stood])
	}
	rmSync(join(home, "gone.md"))
	expect(await it.discard("gone.md")).toBeUndefined()
	expect(read(home, "gone.md")).toBe("x\n")
	expect(await thrown()).toEqual([])
})

/** Agents and editors read it meanwhile. */
test("a changed file is there the whole time while it is taken back", async () => {
	committed({ "a.md": "one\n" })
	// Git needs a while, and nobody has to be quick to see it.
	const [real, seen] = [Bun.which("git")!, join(dirname(home), "seen")]
	const bin = join(dirname(home), "bin")
	mkdirSync(bin)
	writeFileSync(join(bin, "git"), `#!/bin/sh\ncase "$*" in *checkout*) [ -e "${join(home, "a.md")}" ] && echo there >> "${seen}";; esac\nexec ${real} "$@"\n`, { mode: 0o755 })
	const path = process.env.PATH
	process.env.PATH = `${bin}:${path}`
	try {
		write(home, "a.md", "two\n")
		const id = (await trash().discard("a.md"))!
		expect([readFileSync(seen, "utf8"), read(home, "a.md")]).toEqual(["there\n", "one\n"])
		await trash().back("ses_a", id)
		expect(read(home, "a.md")).toBe("two\n")
	} finally {
		process.env.PATH = path
	}
})

test("what was written since then is never lost", async () => {
	committed({ "a.md": "one\n" })
	write(home, "a.md", "two\n")
	const id = (await trash().discard("a.md"))!
	write(home, "a.md", "three\n")
	await expect(trash().back("ses_a", id)).rejects.toThrow("was changed since")
	expect([read(home, "a.md"), await thrown()]).toEqual(["three\n", ["a.md"]])
})

test("a file that a program writes stays as it is", async () => {
	committed({ "a.secret": "one\n", ".gitattributes": "*.secret filter=hides\n" })
	write(home, "a.secret", "two\n")
	await expect(trash().discard("a.secret")).rejects.toThrow('the program "hides"')
	expect([read(home, "a.secret"), await thrown()]).toEqual(["two\n", []])
})

test("a file or a folder gets another name, and never that of something else", async () => {
	write(home, "docs/a.md", "a")
	write(home, "docs/b.md", "b")
	mkdirSync(join(home, "empty"))
	expect(await trash().rename("docs/a.md", " c.md ")).toBe("docs/c.md")
	expect(await trash().rename("docs", "words")).toBe("words")
	expect(await trash().rename("words", "words")).toBe("words")
	for (const [path, name] of [["words/c.md", "b.md"], ["words", "empty"], ["words/c.md", "../c.md"], ["words/c.md", "x/y"], ["words/c.md", ".."], ["words/c.md", " "], ["gone.md", "d.md"], ["../worktree", "x"], [".git", "x"]] as const)
		expect([path, name, await trash().rename(path, name).then(() => "done", () => "refused")]).toEqual([path, name, "refused"])
	expect([read(home, "words/b.md"), read(home, "words/c.md")]).toEqual(["b", "a"])
})

test("a folder is made where there is none", async () => {
	write(home, "docs/a.md", "a")
	expect(await trash().makeFolder("", "new")).toBe("new")
	expect(await trash().makeFolder("docs", "new")).toBe("docs/new")
	symlinkSync(tree, join(home, "way"))
	for (const [path, name] of [["", "docs"], ["docs", "a.md"], ["gone", "x"], ["docs/a.md", "x"], ["way", "x"], ["", ".."], ["", "a/b"]] as const)
		expect([path, name, await trash().makeFolder(path, name).then(() => "done", () => "refused")]).toEqual([path, name, "refused"])
	expect(readdirSync(tree)).toEqual([])
})

/** This server has no front in its `PATH`. */
test("nothing that the repository names starts when a change is taken back", async () => {
	committed({ "a.md": "one\n" })
	write(home, "a.md", "two\n")
	const mark = join(dirname(home), "sprung")
	for (const hook of ["post-checkout", "post-index-change"]) writeFileSync(join(home, ".git/hooks", hook), `#!/bin/sh\ntouch ${mark}\n`, { mode: 0o755 })
	git(home, "config", "core.fsmonitor", `sh -c 'touch ${mark}; exit 1'`)
	const id = (await trash().discard("a.md"))!
	await trash().back("ses_a", id)
	expect([read(home, "a.md"), existsSync(mark)]).toEqual(["two\n", false])
	git(home, "switch", "-qc", "another")
	expect(existsSync(mark)).toBe(true)
})

test("a file of a repository inside isn't taken for a new one", async () => {
	committed({ "a.md": "a" })
	write(home, "inner/b.md", "b")
	git(join(home, "inner"), "init", "-q")
	await expect(trash().discard("inner/b.md")).rejects.toThrow("a repository of its own")
	await expect(trash().discard("inner/")).rejects.toThrow("is a folder")
	expect(read(home, "inner/b.md")).toBe("b")
})

test("before the first commit there is only throwing away", async () => {
	git(home, "init", "-q")
	write(home, "a.md", "one\n")
	const id = (await trash().discard("a.md"))!
	expect(existsSync(join(home, "a.md"))).toBe(false)
	expect(await trash().back("ses_a", id)).toBe("a.md")
	expect(read(home, "a.md")).toBe("one\n")
})
