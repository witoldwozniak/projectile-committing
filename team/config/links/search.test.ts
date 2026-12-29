import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { World } from "../tasks/stand-ins.ts"
import { files, search } from "./search.ts"

const folder = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-search-")))
const ODD = ["a*.env", "a[b].env", "{x,y}.env", "what?.env", "back\\slash.env", "!not.env", " space .env", "-dash.env", "new\nline.env", "ż.env", "#hash.env"]
const put = (path: string, text: string) => {
	mkdirSync(dirname(join(folder, path)), { recursive: true })
	writeFileSync(join(folder, path), text)
}
for (const name of ODD) for (const at of [name, `deep/${name}`]) put(at, "lamp\n")
// Each looks like one of them when its name is taken for a pattern.
const NEAR = ["ab.env", "x.env", "whatx.env", "deep/a.env", "deep/y.env"]
for (const name of [...NEAR, "notes", ".hidden", ".git/kept", "deep/more/file"]) put(name, "lamp\n")

const found = async (without: string[], wanted: object = {}, most = 1000) => (await search(folder, { pattern: "lamp", ...wanted }, without, most)).map(({ entry }) => entry.path).sort()
let all: string[]
let world: World
const before = process.env.XDG_CACHE_HOME
beforeAll(async () => {
	// Where the computer has no such program, OpenCode unpacks its own at the first search.
	world = await World.start()
	world.quiet()
	const { folder: project } = await world.project("search")
	await world.use(await world.session(project, "builder"), "grep", { pattern: "lamp" })
	process.env.XDG_CACHE_HOME = join(world.home, ".cache")
	all = (await files(folder, undefined)).sort()
}, 90_000)
afterAll(async () => {
	if (before === undefined) delete process.env.XDG_CACHE_HOME
	else process.env.XDG_CACHE_HOME = before
	rmSync(folder, { recursive: true, force: true })
	await world?.stop()
})

test("it knows every file that it would open", async () => {
	expect(all).toContain(".hidden")
	expect(all).not.toContain(".git/kept")
	expect(all).toEqual(expect.arrayContaining(ODD))
	expect(await found([])).toEqual(all)
	expect((await files(folder, "*.env")).sort()).toEqual(await found([], { include: "*.env" }))
})

test("a file that is left out is not opened, whatever it is called, and every other one is", async () => {
	for (const name of [...ODD, ...ODD.map((name) => `deep/${name}`), "notes"]) {
		expect([name, await found([name])]).toEqual([name, all.filter((one) => one !== name)])
		expect([name, await found([name], { include: "**/*" })]).toEqual([name, all.filter((one) => one !== name)])
	}
	expect(await found(ODD, { include: "*.env" })).toEqual(all.filter((name) => name.endsWith(".env") && !ODD.includes(name)))
	expect(await found(all)).toEqual([])
})

test("it takes what the agent asks for", async () => {
	put("kinds/one", `Lamp.\nLampX\n${"x".repeat(5000)}needle${"y".repeat(5000)}\n`)
	const kinds = async (wanted: { pattern: string; literal?: boolean; caseSensitive?: boolean }) => (await search(join(folder, "kinds"), wanted, [], 1000)).map(({ line }) => line)
	expect(await kinds({ pattern: "Lamp." })).toEqual([1, 2])
	expect(await kinds({ pattern: "Lamp.", literal: true })).toEqual([1])
	expect(await kinds({ pattern: "lampx", caseSensitive: false })).toEqual([2])
	expect(await kinds({ pattern: "--files" })).toEqual([])
	const [long] = await search(join(folder, "kinds"), { pattern: "needle" }, [], 1)
	expect(long!.text).toContain("xneedley")
	expect(long!.text.length).toBe(2006)
	expect(long!.submatches).toEqual([{ text: "needle", start: 5000, end: 5006 }])
	expect((await found([], {}, 3)).length).toBe(3)
})

test("too many files to leave out are an error, and not a search with some of them", async () => {
	expect(search(folder, { pattern: "lamp" }, Array.from({ length: 5001 }, (_, at) => `${at}`), 1)).rejects.toThrow("Search in a smaller folder")
})
