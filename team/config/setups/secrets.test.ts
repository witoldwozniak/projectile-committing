// The agents' sign-in at Proton Pass, from the first secret to the end of its token. `pass-cli` is a stand-in.

import { afterEach, beforeEach, expect, test } from "bun:test"
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Token, TOKEN, Secrets } from "./secrets.ts"
import { AGENTS_TOKEN } from "./setup.ts"
import { PASS_TOKEN, PROGRAMS, SECRET } from "./stand-ins.ts"

const LAMP = { LAMP_TOKEN: "pass://work/lamp/token" }
const RENEWED = "pst_renewed::KEY"
let home: string
let shared: Token
const file = (name: string) => join(home, name)
const day = (from: number) => new Date(Date.now() + from * 86_400_000).toISOString().slice(0, 10)
const secrets = (token?: string) => new Secrets(() => ({ PATH: `${home}:${process.env.PATH}`, STANDINS: home, HOME: home, [TOKEN]: token }), join(home, "data/proton-pass"), () => AGENTS_TOKEN, shared)
const saves = (text: string) => writeFileSync(file("pass-saved"), `${text}\n`)
const calls = () => (existsSync(file("log")) ? readFileSync(file("log"), "utf8").trim().split("\n") : [])
/** Until when the stand-in's account has the agents. */
const agents = (...all: [string, string][]) => writeFileSync(file("pass-agents"), all.map(([name, ends], at) => `- [pat_${at}]: ${name} (expires: ${ends})\n`).join(""))
const problem = async (of: Promise<unknown>) => of.then(() => expect.unreachable("it worked"), (error: Error) => error.message)

beforeEach(() => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-secrets-"))
	mkdirSync(file("data"))
	writeFileSync(file("pass-cli"), `#!/bin/bash\necho "$*" >> "$STANDINS/log"\n${PROGRAMS["pass-cli"]}\n`)
	chmodSync(file("pass-cli"), 0o755)
	shared = { all: new Set() }
})
afterEach(() => rmSync(home, { recursive: true, force: true }))

test("without a token the message names the secret, what it stops, and the one place that helps", async () => {
	const said = await problem(secrets().read(LAMP))
	expect(said).toBe(`No command of an agent runs in this project now, because the secret for LAMP_TOKEN can't be read. Agents aren't signed in to Proton Pass, because their token isn't at ${AGENTS_TOKEN}. The page "What agents have to work with" of this project says under "Secrets" what to do.`)
	expect(await secrets().signIn()).toEqual({ state: "missing", why: expect.stringContaining("isn't at") })
})

test("a token that is saved while the team runs is used without a new start, by the next thread or a click", async () => {
	const one = secrets()
	await problem(one.read(LAMP))
	saves(`PROTON_PASS_PERSONAL_ACCESS_TOKEN=${PASS_TOKEN}`)
	// Not by each command that fails: the user's sign-in is asked once in a thread.
	const asked = calls().length
	await problem(one.read(LAMP))
	expect(calls().slice(asked).filter((call) => call.includes("projectile-committing-agents"))).toEqual([])
	one.forget()
	expect(await one.read(LAMP)).toEqual({ LAMP_TOKEN: SECRET })
	// The other folders of the server have it too, and hide it.
	const other = secrets()
	rmSync(file("data/proton-pass/in"))
	rmSync(file("pass-saved"))
	expect(await other.read(LAMP)).toEqual({ LAMP_TOKEN: SECRET })
	expect(other.values).toContain(PASS_TOKEN)
})

test("a check says that it works and until when, or what is wrong, and never shows what is at the place", async () => {
	const one = secrets()
	expect(await problem(one.check())).toBe(`Your own sign-in at Proton Pass can't read ${AGENTS_TOKEN}. It says: no such item`)
	saves("hunter2")
	const wrong = await problem(one.check())
	expect(wrong).toContain("doesn't hold a token")
	expect(wrong).not.toContain("hunter2")
	saves("pst_wrong::KEY")
	expect(await one.check()).toEqual({ state: "refused", why: expect.stringContaining("It may have ended") })
	expect((await one.check()).why).not.toContain("pst_wrong")
	saves(PASS_TOKEN)
	agents(["other", day(3)], ["lamps", day(90)])
	expect(await one.check()).toEqual({ state: "works", ends: day(90) })
	// Only looked: nothing was made, changed or deleted, and no token was an argument.
	for (const call of calls()) expect(call).toMatch(/^(info|login|logout|item view pass:\/\/\S+|agent list --output human)$/)
})

test("a renewed token takes the place of the one before, also while that one's sign-in still works", async () => {
	const one = secrets(PASS_TOKEN)
	await one.read(LAMP)
	saves(RENEWED)
	writeFileSync(file("pass-good"), `${RENEWED}\n`)
	writeFileSync(file("data/proton-pass/in"), `${new Bun.CryptoHasher("sha256").update(`${RENEWED}\n`).digest("hex")}  -\n`)
	expect(await one.check()).toMatchObject({ state: "works" })
	expect(calls()).toContain("logout")
	expect(shared.value).toBe(RENEWED)
	expect(one.values).toEqual(expect.arrayContaining([PASS_TOKEN, RENEWED]))
})

test("the user hears a week before that the token ends, and afterwards that it has ended", async () => {
	for (const [left, soon] of [[90, false], [8, false], [7, true], [0, true]] as const) {
		agents(["lamps", day(left)])
		shared.asked = undefined
		const one = secrets(PASS_TOKEN)
		expect(await one.signIn()).toEqual({ state: "works", ends: day(left) })
		expect([left, one.endsSoon()]).toEqual([left, soon ? day(left) : undefined])
	}
	agents(["lamps", day(-1)])
	shared.asked = undefined
	await secrets(PASS_TOKEN).signIn()
	// It isn't taken any more, also after a new start.
	writeFileSync(file("pass-good"), `${RENEWED}\n`)
	shared = { all: new Set() }
	const ended = secrets(PASS_TOKEN)
	expect(await ended.signIn()).toEqual({ state: "ended", ends: day(-1), why: `The agents' token for Proton Pass ended on ${day(-1)}.` })
	expect(await problem(ended.read(LAMP))).toContain(`the secret for LAMP_TOKEN can't be read. The agents' token for Proton Pass ended on ${day(-1)}. The page`)
	expect(ended.endsSoon()).toBeUndefined()
})

test("an unknown end stays unknown, and holds nothing up", async () => {
	for (const lists of ["", "something else\n", `- [pat_1]: lamps (expires: never)\n`]) {
		writeFileSync(file("pass-agents"), lists)
		shared.asked = undefined
		expect(await secrets(PASS_TOKEN).signIn()).toEqual({ state: "works" })
	}
	// Of two with one name, the first that ends.
	agents(["lamps", day(50)], ["lamps", day(20)])
	shared.asked = undefined
	expect((await secrets(PASS_TOKEN).signIn()).ends).toBe(day(20))
	// Asked once a day.
	const asked = calls().filter((call) => call.startsWith("agent list")).length
	await secrets(PASS_TOKEN).signIn()
	expect(calls().filter((call) => call.startsWith("agent list")).length).toBe(asked)
	const slow = readFileSync(file("pass-cli"), "utf8").replace('"agent list --output human")', '"agent list --output human") sleep 3;')
	writeFileSync(file("pass-cli"), slow)
	shared.asked = undefined
	const start = Date.now()
	expect(await secrets(PASS_TOKEN).read(LAMP)).toEqual({ LAMP_TOKEN: SECRET })
	expect(Date.now() - start).toBeLessThan(2000)
})
