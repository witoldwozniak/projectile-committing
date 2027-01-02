import { afterEach, beforeEach, expect, test } from "bun:test"
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, renameSync, rmSync, symlinkSync, unlinkSync, utimesSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { Recent, SHOWN, walk } from "./recent.ts"
import type { Storage } from "./store.ts"

let root: string
let home: string
let kept: Map<string, unknown>
let storage: Storage

beforeEach(() => {
	root = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-recent-")))
	home = join(root, "lighthouse")
	mkdirSync(home)
	kept = new Map()
	storage = {
		get: async (key) => kept.get(key),
		set: async (key, value) => void kept.set(key, value),
		remove: async (key) => void kept.delete(key),
		scan: async ({ prefix }) => ({ entries: [...kept.keys()].filter((key) => key.startsWith(prefix)).map((key) => ({ key })) }),
	}
})
afterEach(() => rmSync(root, { recursive: true }))

/** Writes files, each changed a minute after the one before. */
function write(...paths: string[]) {
	paths.forEach((path, at) => {
		mkdirSync(dirname(join(home, path)), { recursive: true })
		writeFileSync(join(home, path), path)
		utimesSync(join(home, path), 1_800_000_000 + at * 60, 1_800_000_000 + at * 60)
	})
}
function git(...words: string[]) {
	expect(Bun.spawnSync(["git", "-c", "user.name=A", "-c", "user.email=a@example.com", ...words], { cwd: home }).exitCode).toBe(0)
}
const recent = () => new Recent(home, storage, undefined, 20_000)
const paths = async (it = recent()) => (await it.list()).files.map(({ path }) => path)

test("what was changed last comes first, with its kind and a name without the ending", async () => {
	write(".projectile/new/Harbor.excalidraw", "docs/costs.sheet.json", "talk.slides.html", ".projectile/new/Document 2.md", "Pier.BLEND")
	const at = (minutes: number) => 1_800_000_000_000 + minutes * 60_000
	expect(await recent().list()).toEqual({
		files: [
			{ path: "Pier.BLEND", name: "Pier", kind: "3D build", changed: at(4) },
			{ path: ".projectile/new/Document 2.md", name: "Document 2", kind: "document", changed: at(3) },
			{ path: "talk.slides.html", name: "talk", kind: "presentation", changed: at(2) },
			{ path: "docs/costs.sheet.json", name: "costs", kind: "sheet", changed: at(1) },
			{ path: ".projectile/new/Harbor.excalidraw", name: "Harbor", kind: "whiteboard", changed: at(0) },
		],
		looking: false,
		more: false,
	})
})

for (const has of ["Git", "no Git"])
	test(`the files of the code don't bury what somebody made, with ${has}`, async () => {
		write("README.md", "docs/guide.md", "data/rooms.csv", "package.json", "src/lamp.html", "map.svg", "tests/board.excalidraw", "src/__tests__/a.sheet.json", "contest/plan.excalidraw")
		write("node_modules/lamp/logo.excalidraw", "dist/lamp.excalidraw", "src/target/lamp.excalidraw", "ignored/old.excalidraw", ".projectile/new/rooms.csv", ".projectile/new/lamp.png", ".projectile/new/tests/b.md")
		if (has === "Git") {
			write(".gitignore")
			writeFileSync(join(home, ".gitignore"), "node_modules\nignored\ndist\ntarget\n")
			git("init", "-q")
			git("add", "contest")
		}
		const ours = [".projectile/new/rooms.csv", ".projectile/new/tests/b.md", "contest/plan.excalidraw"]
		expect((await paths()).sort()).toEqual(has === "Git" ? ours : [...ours, "ignored/old.excalidraw"].sort())
	})

test("a document counts once an agent showed it or the user wrote in it, wherever it is", async () => {
	write("README.md", "docs/plan.md", "tests/board.excalidraw", "src/lamp.rs", ".projectile/new/Document.md")
	const it = recent()
	for (const path of ["docs/plan.md", "docs/plan.md", "tests/board.excalidraw", "src/lamp.rs", ".projectile/new/Document.md"]) await it.shown(path)
	// Only what has to be remembered is.
	expect(kept.get(SHOWN + home)).toEqual(["tests/board.excalidraw", "docs/plan.md"])
	expect(await paths(it)).toEqual([".projectile/new/Document.md", "tests/board.excalidraw", "docs/plan.md"])
	// It follows the file, and the folder that it is in.
	renameSync(join(home, "docs"), join(home, "papers"))
	await it.renamed("docs", "papers")
	expect(await paths(it)).toContain("papers/plan.md")
	// Another server starts.
	expect(await paths()).toContain("papers/plan.md")
	await Promise.all(Array.from({ length: 150 }, (_, at) => it.shown(`docs/${at}.md`)))
	// One that is in use isn't forgotten, however long ago it was shown first.
	await it.shown("papers/plan.md")
	await Promise.all(Array.from({ length: 150 }, (_, at) => it.shown(`more/${at}.md`)))
	const remembered = kept.get(SHOWN + home) as string[]
	expect(remembered).toHaveLength(200)
	expect(remembered.filter((path) => path === "papers/plan.md")).toHaveLength(1)
})

test("what is gone isn't there, nor what a link leads to outside of the project", async () => {
	writeFileSync(join(root, "secret.excalidraw"), "secret")
	mkdirSync(join(root, "elsewhere"))
	writeFileSync(join(root, "elsewhere/theirs.excalidraw"), "theirs")
	write("a.excalidraw", "gone.excalidraw", "docs/plan.md")
	symlinkSync(join(root, "secret.excalidraw"), join(home, "way-out.excalidraw"))
	symlinkSync(join(root, "elsewhere"), join(home, "folder"))
	symlinkSync(join(home, "a.excalidraw"), join(home, "way-in.excalidraw"))
	mkdirSync(join(home, "folder.excalidraw"))
	git("init", "-q")
	git("add", "gone.excalidraw")
	const it = recent()
	for (const path of ["docs/plan.md", "folder/theirs.excalidraw"]) await it.shown(path)
	for (const file of ["gone.excalidraw", "docs/plan.md"]) unlinkSync(join(home, file))
	expect((await paths(it)).sort()).toEqual(["a.excalidraw", "way-in.excalidraw"])
	// The folder for new files can be a link too.
	mkdirSync(join(home, ".projectile"))
	symlinkSync(join(root, "elsewhere"), join(home, ".projectile/new"))
	expect((await paths()).sort()).toEqual(["a.excalidraw", "way-in.excalidraw"])
})

test("nothing was made", async () => {
	expect(await recent().list()).toEqual({ files: [], looking: false, more: false })
})

test("nobody waits for a long search, and it is told once it ends", async () => {
	write(".projectile/new/Harbor.excalidraw", "a.excalidraw")
	let searches = 0
	let end = () => {}
	const ends = new Promise<void>((done) => (end = done))
	const find = async () => {
		searches++
		await ends
		return { paths: ["a.excalidraw"], all: false }
	}
	const it = new Recent(home, storage, find, 20)
	const start = performance.now()
	expect(await it.list()).toEqual({ files: [], looking: true, more: false })
	expect((await it.list()).looking).toBe(true)
	expect(performance.now() - start).toBeLessThan(5000)
	expect(searches).toBe(1)
	end()
	await Bun.sleep(200)
	const found = await it.list()
	expect([found.files.length, found.looking, found.more, searches]).toEqual([2, false, true, 1])
	// The next time it looks again.
	await it.list()
	expect(searches).toBe(2)
})

test("what a search found that ended unseen is there at once, also when it is looked for again", async () => {
	write("a.excalidraw")
	const find = async () => {
		await Bun.sleep(100)
		return { paths: ["a.excalidraw"], all: true }
	}
	// Nothing counts as fresh.
	const it = new Recent(home, storage, find, 10, -1)
	expect(await it.list()).toEqual({ files: [], looking: true, more: false })
	await Bun.sleep(500)
	const { files, looking } = await it.list()
	expect([files.map(({ path }) => path), looking]).toEqual([["a.excalidraw"], true])
})

test("a search that fails says so, and the next one begins anew", async () => {
	let fails = true
	const it = new Recent(home, storage, async () => {
		if (fails) throw new Error("no answer")
		return { paths: [], all: true }
	}, 20_000)
	await expect(it.list()).rejects.toThrow("no answer")
	fails = false
	expect((await it.list()).files).toEqual([])
})

test("of very many the newest come, and it is said that there are more", async () => {
	write(...Array.from({ length: 600 }, (_, at) => `.projectile/new/${at}.md`))
	const { files, more } = await recent().list()
	expect([files.length, files[0]!.name, more]).toEqual([500, "599", true])
})

test("without Git only so many folders are looked through, and those near the top first", async () => {
	write("a/b/c/deep.md", "a/b.md", "top.md")
	expect(await walk(home, "", 4)).toEqual({ paths: ["top.md", "a/b.md"], all: false })
	expect((await walk(home, "")).all).toBe(true)
	expect(await walk(home, "gone")).toEqual({ paths: [], all: true })
})

test("a file in a folder that nobody may read stops nothing", async () => {
	write("a.excalidraw", "shut/b.excalidraw")
	chmodSync(join(home, "shut"), 0)
	try {
		expect(await paths()).toEqual(["a.excalidraw"])
	} finally {
		chmodSync(join(home, "shut"), 0o755)
	}
})

test("what was shown in a folder that is gone is forgotten", async () => {
	write("docs/plan.md")
	await recent().shown("docs/plan.md")
	kept.set(`${SHOWN}${root}/worktree`, ["docs/plan.md"])
	await recent().forgetGone()
	expect([...kept.keys()]).toEqual([SHOWN + home])
})
