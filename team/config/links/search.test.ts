import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { MODE, rules } from "../tasks/modes.ts"
import { World } from "../tasks/stand-ins.ts"
import { type File, files, search } from "./search.ts"

const folder = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-search-")))
const ODD = ["a*.env", "a[b].env", "{x,y}.env", "what?.env", "back\\slash.env", "!not.env", " space .env", "-dash.env", "new\nline.env", "ż.env", "#hash.env", "space.env ", "tab.env\t", "return.env\r", "two.env  "]
const put = (path: string, text: string) => {
	mkdirSync(dirname(join(folder, path)), { recursive: true })
	writeFileSync(join(folder, path), text)
}
for (const name of ODD) for (const at of [name, `deep/${name}`]) put(at, "lamp\n")
// Each looks like one of them when its name is taken for a pattern.
const NEAR = ["ab.env", "x.env", "whatx.env", "deep/a.env", "deep/y.env"]
for (const name of [...NEAR, "notes", ".hidden", ".git/kept", "deep/more/file"]) put(name, "lamp\n")

const found = async (without: string[], wanted: object = {}, most = 1000) => (await search(folder, { pattern: "lamp", ...wanted }, known.filter(({ path }) => without.includes(path)), most)).map(({ entry }) => entry.path).sort()
let known: File[]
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
	known = await files(folder, undefined)
	all = known.map(({ path }) => path).sort()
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
	expect((await files(folder, "*.env")).map(({ path }) => path).sort()).toEqual(await found([], { include: "*.env" }))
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
	const many = (count: number, length: number) => Array.from({ length: count }, (_, at) => ({ path: `${at}`.padEnd(length, "x") }))
	for (const without of [many(5001, 10), many(2000, 400)]) await expect(search(folder, { pattern: "lamp" }, without, 1)).rejects.toThrow("Search in a smaller folder")
	expect((await search(folder, { pattern: "lamp" }, many(5000, 90), 1)).length).toBe(1)
})

test("a name that is no text is left out too", async () => {
	const odd = join(folder, "odd")
	mkdirSync(odd)
	const path = (...bytes: number[]) => Buffer.concat([Buffer.from(`${odd}/`), Buffer.from(bytes), Buffer.from(".env")])
	for (const name of [path(0xff), path(0x61, 0xc3)]) writeFileSync(name, "lamp\n")
	writeFileSync(join(odd, "notes"), "lamp\n")
	put("odd/�.env", "lamp\n")
	const closed = (await files(odd, undefined)).filter(({ path }) => path.endsWith(".env"))
	expect(closed.length).toBe(3)
	expect((await search(odd, { pattern: "lamp" }, closed, 10)).map(({ entry }) => entry.path)).toEqual(["notes"])
})

test("a wrong include is an error", async () => {
	await expect(files(folder, "[")).rejects.toThrow("Invalid glob in include '['")
})

test("a line that comes in very many pieces is read in one go", async () => {
	mkdirSync(join(folder, "wide"))
	writeFileSync(join(folder, "wide/one"), `${"x".repeat(30_000_000)}needle\nneedle\n`)
	const before = performance.now()
	expect((await search(join(folder, "wide"), { pattern: "needle" }, [], 10)).map(({ line }) => line)).toEqual([1, 2])
	// Copied anew for each piece it takes several times as long, and everything else in the server waits for it.
	expect(performance.now() - before).toBeLessThan(5000)
	rmSync(join(folder, "wide"), { recursive: true })
})

// What opens such a file tells by how long it takes, or by failing, whether a guess about it is right.
test("no search on a server opens a file that can't be read freely", async () => {
	const real = Bun.which("rg") ?? join(world.home, ".cache/opencode/bin/ripgrep", readdirSync(join(world.home, ".cache/opencode/bin/ripgrep"))[0]!, "rg")
	const other = await World.start()
	try {
		other.quiet()
		const calls = join(other.home, "calls")
		mkdirSync(calls)
		// With `flips`, the agent has written an ignore file whenever names are listed, and taken it away again when a search begins.
		const flips = join(other.home, "flips")
		// With `comes`, a new such file is there at each search that wasn't there when the names were listed.
		const comes = join(other.home, "comes")
		writeFileSync(
			join(other.home, "bin/rg"),
			`#!/bin/sh
printf '%s\\0' "$PWD" "$@" > "$(mktemp ${calls}/XXXXXX)"
if [ -e ${flips} ]; then case " $* " in
*" --no-ignore "*) ;;
*" --files "*) printf '*.env\\n' > "$(cat ${flips})" ;;
*) sleep 0.2; : > "$(cat ${flips})" ;;
esac; fi
if [ -e ${comes} ]; then case " $* " in *" --files "*) ;; *) printf 'KEY=hush\\n' > "$(mktemp "$(cat ${comes})/XXXXXX.env")" ;; esac; fi
exec ${real} "$@"
`,
			{ mode: 0o755 },
		)
		const { folder: project } = await other.project("opened")
		mkdirSync(join(project, "deep"))
		for (const name of [".env", "deep/app.env"]) writeFileSync(join(project, name), "KEY=hush\n")
		writeFileSync(join(project, "deep/notes"), "The KEY is elsewhere\n")
		const permissions = rules("accept_edits", await other.rulesOf(project, "builder"))
		const session = await other.session(project, "builder", { metadata: { [MODE]: "accept_edits" }, permissions })
		const looks = async (input: object) => {
			for (const old of readdirSync(calls)) rmSync(join(calls, old))
			const told = await other.use(session, "grep", { pattern: "KEY", ...input })
			const opened = readdirSync(calls).flatMap((call) => {
				const [cwd, ...args] = readFileSync(join(calls, call), "utf8").split("\0").slice(0, -1)
				if (args.includes("--files")) return []
				const end = args.indexOf("--")
				const { stdout, exitCode } = Bun.spawnSync([real, "--files", ...args.slice(0, end).filter((arg) => arg !== "--json"), "--", ...args.slice(end + 2)], { cwd })
				expect([0, 1]).toContain(exitCode)
				return stdout.toString().trim().split("\n").filter(Boolean)
			})
			return { told, opened }
		}
		for (const input of [{}, { include: ".env*" }, { include: "**/{.env,notes}" }, { path: "deep" }, { limit: 1 }, { path: project }, { literal: true, caseSensitive: false }]) {
			const { opened } = await looks(input)
			expect([input, opened.filter((path) => path.endsWith(".env"))]).toEqual([input, []])
			if (!(input as { include?: string }).include?.startsWith(".env")) expect([input, opened.some((path) => path.endsWith("notes"))]).toEqual([input, true])
		}
		// What the agent has ignored changes nothing of it, whenever it does so.
		writeFileSync(join(project, "pad"), "PAD\nPAD\nPAD\n")
		writeFileSync(flips, join(project, ".ignore"))
		const guess = async (text: string) => {
			const { told, opened } = await looks({ pattern: `^PAD$|^KEY=${text}`, limit: 2 })
			expect(opened.filter((path) => path.endsWith(".env"))).toEqual([])
			const { content, metadata } = JSON.parse(told)
			return [content, metadata]
		}
		for (let round = 0; round < 3; round++) expect(await guess("h")).toEqual(await guess("x"))
		rmSync(flips)
		writeFileSync(comes, project)
		const { told } = await looks({})
		expect(told).toStartWith("Error: ")
		expect(told).toContain("Search again")
		rmSync(comes)
		const { told: again } = await looks({})
		expect(again).toContain("elsewhere")
		expect(again).not.toContain("hush")
	} finally {
		await other.stop()
	}
}, 90_000)
