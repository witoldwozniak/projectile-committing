import { afterEach, beforeEach, expect, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { SIGN_INS, standIns, without } from "./sign-ins.ts"

let home: string
beforeEach(() => void (home = mkdtempSync(join(tmpdir(), "projectile-committing-sign-ins-test-"))))
afterEach(() => rmSync(home, { recursive: true, force: true }))

/** Runs a test file with this body, as `bun test` runs those of this folder. */
function tried(body: string) {
	const file = join(home, "tried.test.ts")
	writeFileSync(file, `import { afterAll, test } from "bun:test"\nconst run = (name, env = process.env) => Bun.spawnSync([name, "info"], { env })\n${body}`)
	const { exitCode, stderr } = Bun.spawnSync([process.execPath, "test", file], { cwd: import.meta.dir })
	return { failed: exitCode !== 0, says: stderr.toString() }
}

test("the programs with sign-ins are known", () => {
	expect(SIGN_INS.toSorted()).toEqual(["cf", "gh", "pass-cli", "proton-drive", "protonvpn"])
})

test("here none of them is a real one", () => {
	for (const name of SIGN_INS) expect(readFileSync(Bun.which(name, { PATH: process.env.PATH! })!, "utf8")).toContain("without a stand-in")
})

test.each(SIGN_INS)("a test that would start the real %s fails", (name) => {
	const { failed, says } = tried(`test("starts it", () => void run("${name}"))`)
	expect([failed, says]).toEqual([true, expect.stringContaining(`would have been started: ${name} info.`)])
})

test("so does one that gives a server its PATH and a home of its own, and one whose server does it late", () => {
	expect(tried(`test("starts it", () => void Bun.spawnSync(["sh", "-c", "pass-cli info"], { env: { PATH: process.env.PATH, HOME: "${home}" } }))`).failed).toBe(true)
	expect(tried(`test("does nothing", () => {})\nafterAll(() => void run("pass-cli"))`).failed).toBe(true)
})

test("a test with stand-ins passes, and its own ones stay", () => {
	const bin = join(home, "bin")
	mkdirSync(bin)
	writeFileSync(join(bin, "gh"), "mine")
	standIns(bin)
	expect(readFileSync(join(bin, "gh"), "utf8")).toBe("mine")
	rmSync(join(bin, "gh"))
	standIns(bin)
	const { failed, says } = tried(`const env = { PATH: "${bin}:" + process.env.PATH }\ntest("starts them", () => { for (const name of ${JSON.stringify(SIGN_INS)}) Bun.spawnSync(["sh", "-c", name + " info"], { env }) })`)
	expect([failed, says]).toEqual([false, expect.any(String)])
	expect(Bun.spawnSync([join(bin, "pass-cli"), "--version"]).stdout.toString()).toBe("pass-cli 9.9.9\n")
	expect(Bun.spawnSync([join(bin, "pass-cli"), "info"]).exitCode).toBe(1)
})

test("where a program isn't to be installed, every folder with one is left out", () => {
	standIns(join(home, "a"))
	mkdirSync(join(home, "b"))
	expect(without(["pass-cli", "lamp"], `${home}/a:${home}/b:${home}/none`)).toBe(`${home}/b:${home}/none`)
	expect(Bun.which("pass-cli", { PATH: without(["pass-cli"]) })).toBeNull()
})

test("nothing stays of what stood in front", () => {
	const { says } = tried(`test("where", () => console.error("at " + Bun.which("gh", { PATH: process.env.PATH })))`)
	const program = /^at (.+)$/m.exec(says)![1]!
	expect([program.includes("projectile-committing-sign-ins-"), existsSync(dirname(program))]).toEqual([true, false])
})
