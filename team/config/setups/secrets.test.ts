// The agents' sign-in at Proton Pass, from the first secret to the end of its token. `pass-cli` is a stand-in.

import { afterEach, beforeEach, expect, test } from "bun:test"
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { trialFolder } from "./opens.ts"
import { TOKEN } from "./ours.ts"
import { type Token, Secrets } from "./secrets.ts"
import { AGENTS_TOKEN } from "./setup.ts"
import { PASS_TOKEN, PROGRAMS, SECRET } from "./stand-ins.ts"

const LAMP = { LAMP_TOKEN: "pass://work/lamp/token" }
const RENEWED = "pst_renewed::KEY"
let home: string
let shared: Token
const file = (name: string) => join(home, name)
const day = (from: number) => new Date(Date.now() + from * 86_400_000).toISOString().slice(0, 10)
/** As after a start of the app, which found this and handed it over. */
const secrets = (token?: string, listed?: string) => {
	const one = new Secrets(() => ({ PATH: `${home}:${process.env.PATH}`, STANDINS: home, HOME: home }), join(home, ".local/share/projectile-committing/proton-pass"), () => AGENTS_TOKEN, shared)
	if (token) one.take(token, listed)
	return one
}
const saves = (text: string) => writeFileSync(file("pass-saved"), `${text}\n`)
const calls = () => (existsSync(file("log")) ? readFileSync(file("log"), "utf8").trim().split("\n") : [])
/** Until when the stand-in's account has the agents. */
const agents = (...all: [string, string][]) => {
	const text = all.map(([name, ends], at) => `- [pat_${at}]: ${name} (expires: ${ends})\n`).join("")
	writeFileSync(file("pass-agents"), text)
	return text
}
/** What was asked of the user's own sign-in. */
const asked = () => calls().filter((call) => /^agent |projectile-committing-agents/.test(call))
const problem = async (of: Promise<unknown>) => of.then(() => expect.unreachable("it worked"), (error: Error) => error.message)

beforeEach(() => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-secrets-"))
	mkdirSync(file(".local/share/projectile-committing"), { recursive: true })
	writeFileSync(file("pass-cli"), `#!/bin/bash\necho "$*" >> "$STANDINS/log"\necho "$1 $PROTON_PASS_SESSION_DIR $PROTON_PASS_KEY_PROVIDER" >> "$STANDINS/folders"\n${PROGRAMS["pass-cli"]}\n`)
	chmodSync(file("pass-cli"), 0o755)
	shared = { all: new Set() }
})
afterEach(() => rmSync(home, { recursive: true, force: true }))

test("without a token the message names the secret, what it stops, and the one place that helps", async () => {
	const said = await problem(secrets().read(LAMP))
	expect(said).toBe(`No command of an agent runs in this project now, because the secret for LAMP_TOKEN can't be read. Agents aren't signed in to Proton Pass. The app found no sign-in for them at ${AGENTS_TOKEN} when it started, or when you last pressed "Check". The page "Environment" of this project says under "Secrets" what to do.`)
	expect(await secrets().signIn()).toEqual({ state: "missing", why: expect.stringContaining("found no sign-in") })
})

test("an empty token isn't taken, and the one before goes on", async () => {
	const one = secrets(PASS_TOKEN)
	for (const empty of ["", "PROTON_PASS_PERSONAL_ACCESS_TOKEN="]) expect(() => one.take(empty, undefined)).toThrow("is empty")
	expect([...shared.all]).toEqual([PASS_TOKEN])
	expect(await one.read(LAMP)).toEqual({ LAMP_TOKEN: SECRET })
})

test("the user's own sign-in is used at their click and never by itself", async () => {
	saves(`PROTON_PASS_PERSONAL_ACCESS_TOKEN=${PASS_TOKEN}`)
	agents(["lamps", day(3)])
	// Without a token, with one that is refused, and with one that works: new threads, commands, the page and the notice.
	for (const token of [undefined, "pst_ended::KEY", PASS_TOKEN]) {
		const one = secrets(token, token && agents(["lamps", day(3)]))
		for (let thread = 0; thread < 3; thread++) {
			one.forget()
			await one.read(LAMP).catch(() => {})
			await one.signIn()
			one.endsSoon()
		}
		expect([token, asked()]).toEqual([token, []])
		rmSync(file(".local/share/projectile-committing/proton-pass"), { recursive: true, force: true })
	}
	await secrets().check()
	expect(asked()).toEqual([`item view ${AGENTS_TOKEN}`, "agent list --output human"])
})

test("a token that is saved while the app runs counts from the click on, in every folder and thread", async () => {
	const [one, other] = [secrets(), secrets()]
	await problem(one.read(LAMP))
	saves(PASS_TOKEN)
	await problem(one.read(LAMP))
	expect(await one.check()).toMatchObject({ state: "works" })
	expect(await one.read(LAMP)).toEqual({ LAMP_TOKEN: SECRET })
	rmSync(file(".local/share/projectile-committing/proton-pass/in"))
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
	const refused = await problem(one.check())
	expect(refused).toBe(`Proton Pass doesn't take the sign-in at ${AGENTS_TOKEN}. It says: invalid token`)
	saves(PASS_TOKEN)
	agents(["other", day(3)], ["lamps", day(90)])
	expect(await one.check()).toEqual({ state: "works", ends: day(90) })
	// Only looked: nothing was made, changed or deleted, and no token was an argument.
	for (const call of calls()) expect(call).toMatch(/^(info|login|logout|item view pass:\/\/\S+|agent list --output human)$/)
})

test("only the user's and the agents' own folder get a key in the kernel's keyring, however often a token is tried", async () => {
	const one = secrets()
	for (const token of ["pst_wrong::KEY", "pst_other::KEY", PASS_TOKEN]) {
		saves(token)
		await one.check().catch(() => {})
		await one.read(LAMP).catch(() => {})
		await one.signIn()
	}
	const used = readFileSync(file("folders"), "utf8").split("\n").filter(Boolean).map((line) => line.split(" "))
	const agents = join(home, ".local/share/projectile-committing/proton-pass")
	// Nothing is named for the user's.
	expect(new Set(used.filter(([, , key]) => key === "").map(([, folder]) => folder))).toEqual(new Set(["", agents]))
	// The others are those where a token is tried. Each keeps its key with it, and is gone.
	const tried = used.filter(([, , key]) => key !== "")
	expect(tried.map(([command, , key]) => [command, key])).toEqual([["login", "fs"], ["login", "fs"], ["login", "fs"], ["logout", "fs"]])
	for (const [, folder] of tried) expect([folder!.startsWith(`${agents}-try-`), existsSync(folder!)]).toEqual([true, false])
})

test("what a trial left that was cut off goes at the next sign-in, and nothing else does", async () => {
	const data = file(".local/share/projectile-committing")
	const cutOff = trialFolder(data)
	writeFileSync(join(cutOff, "key"), "k")
	const goesOn = trialFolder(data)
	const others = ["proton-pass-try-", "proton-pass-try-notes", "proton-pass-try-mine-1", "proton-pass-tryAbc123", "tracker"].map((name) => join(data, name))
	for (const folder of others) mkdirSync(folder)
	const elsewhere = file("elsewhere")
	mkdirSync(elsewhere)
	writeFileSync(join(elsewhere, "kept"), "")
	const link = join(data, "proton-pass-try-aaaaaa")
	symlinkSync(elsewhere, link)
	const plain = join(data, "proton-pass-try-bbbbbb")
	writeFileSync(plain, "")
	const old = new Date(Date.now() - 2 * 60 * 60 * 1000)
	for (const path of [cutOff, elsewhere, plain, ...others]) utimesSync(path, old, old)
	expect(await secrets(PASS_TOKEN).signIn()).toMatchObject({ state: "works" })
	expect(existsSync(cutOff)).toBe(false)
	for (const path of [goesOn, link, plain, join(elsewhere, "kept"), ...others]) expect([path, existsSync(path)]).toEqual([path, true])
})

test("a renewed token takes the place of the one before, also while that one's sign-in still works", async () => {
	const one = secrets(PASS_TOKEN)
	await one.read(LAMP)
	saves(RENEWED)
	writeFileSync(file("pass-good"), `${RENEWED}\n`)
	writeFileSync(file(".local/share/projectile-committing/proton-pass/in"), `${new Bun.CryptoHasher("sha256").update(`${RENEWED}\n`).digest("hex")}  -\n`)
	expect(await one.check()).toMatchObject({ state: "works" })
	expect(calls()).toContain("logout")
	expect(shared.value).toBe(RENEWED)
	expect(one.values).toEqual(expect.arrayContaining([PASS_TOKEN, RENEWED]))
})

test("the user hears a week before that the token ends, and afterwards that it has ended", async () => {
	for (const [left, soon] of [[90, false], [8, false], [7, true], [0, true]] as const) {
		shared = { all: new Set() }
		const one = secrets(PASS_TOKEN, agents(["lamps", day(left)]))
		expect(await one.signIn()).toEqual({ state: "works", ends: day(left) })
		expect([left, one.endsSoon()]).toEqual([left, soon ? day(left) : undefined])
	}
	shared = { all: new Set() }
	await secrets(PASS_TOKEN, agents(["lamps", day(-1)])).signIn()
	// It isn't taken any more, also after a new start that couldn't ask for the day.
	writeFileSync(file("pass-good"), `${RENEWED}\n`)
	shared = { all: new Set() }
	const ended = secrets(PASS_TOKEN)
	expect(await ended.signIn()).toEqual({ state: "ended", ends: day(-1), why: `The agents' sign-in at Proton Pass ended on ${day(-1)}.` })
	expect(await problem(ended.read(LAMP))).toContain(`the secret for LAMP_TOKEN can't be read. The agents' sign-in at Proton Pass ended on ${day(-1)}. The page`)
	expect(ended.endsSoon()).toBeUndefined()
	// The day was that of another token.
	shared = { all: new Set() }
	expect(await secrets(RENEWED).signIn()).toEqual({ state: "works" })
})

test("a day that can't be told stays unknown", async () => {
	for (const listed of [undefined, "", "something else\n", "- [pat_1]: lamps (expires: never)\n", agents(["other", day(9)])]) {
		shared = { all: new Set() }
		expect([listed, await secrets(PASS_TOKEN, listed).signIn()]).toEqual([listed, { state: "works" }])
	}
	// Of two with one name, the first that ends.
	shared = { all: new Set() }
	expect((await secrets(PASS_TOKEN, agents(["lamps", day(50)], ["lamps", day(20)])).signIn()).ends).toBe(day(20))
})

test("a check never costs a sign-in that works, whatever the new token is", async () => {
	const [other, one] = [secrets(PASS_TOKEN), secrets(PASS_TOKEN, agents(["lamps", day(90)]))]
	await one.read(LAMP)
	for (const saved of ["pst_mistyped::KEY", "hunter2", undefined]) {
		if (saved) saves(saved)
		else rmSync(file("pass-saved"))
		const said = await problem(one.check())
		if (saved?.startsWith("pst_")) expect(said).toContain("The one before is still used.")
		for (const each of [one, other]) {
			each.forget()
			expect(await each.read(LAMP)).toEqual({ LAMP_TOKEN: SECRET })
		}
		expect(await one.signIn()).toEqual({ state: "works", ends: day(90) })
	}
	// Nothing is left of the try.
	expect(readdirSync(file(".local/share/projectile-committing")).sort()).toEqual(["proton-pass", "proton-pass-ends"])
})

test("commands of other threads go on while the user checks a new token", async () => {
	// Each call takes a moment, as at Proton Pass. The new token and the old one both count.
	writeFileSync(file("pass-cli"), readFileSync(file("pass-cli"), "utf8").replace("#!/bin/bash\n", "#!/bin/bash\nsleep 0.0$((RANDOM % 9))\n").replace('good=$(cat "$STANDINS/pass-good" 2>/dev/null || echo "', 'good=$([ "$PROTON_PASS_PERSONAL_ACCESS_TOKEN" = "pst_renewed::KEY" ] && echo "pst_renewed::KEY" || echo "').replaceAll('= "$mark" ]', '!= "" ]'))
	const one = secrets(PASS_TOKEN)
	const others = Array.from({ length: 4 }, () => secrets(PASS_TOKEN))
	await one.read(LAMP)
	let [over, reads] = [false, 0]
	const reading = others.map(async (each) => {
		while (!over) {
			each.forget()
			expect(await each.read(LAMP)).toEqual({ LAMP_TOKEN: SECRET })
			reads++
		}
	})
	try {
		for (let click = 0; click < 6; click++) {
			saves(click % 2 ? PASS_TOKEN : RENEWED)
			await one.check()
		}
	} finally {
		over = true
	}
	await Promise.all(reading)
	expect(reads).toBeGreaterThan(20)
}, 30_000)

test("on its last day, a token that isn't taken isn't said to have ended", async () => {
	await secrets(PASS_TOKEN, agents(["lamps", day(0)])).signIn()
	writeFileSync(file("pass-good"), `${RENEWED}\n`)
	const { state, why } = await secrets(PASS_TOKEN).signIn()
	expect([state, why]).toEqual(["refused", "Proton Pass doesn't take the agents' sign-in. Today is its last day, so it may have ended. It says: invalid token"])
})

test("a server that somebody starts by themselves can have the token in its variables", async () => {
	const one = new Secrets(() => ({ PATH: `${home}:${process.env.PATH}`, STANDINS: home, HOME: home, [TOKEN]: `PROTON_PASS_PERSONAL_ACCESS_TOKEN=${PASS_TOKEN}` }), join(home, ".local/share/projectile-committing/proton-pass"), () => AGENTS_TOKEN, shared)
	expect(await one.read(LAMP)).toEqual({ LAMP_TOKEN: SECRET })
	expect(one.values).toContain(PASS_TOKEN)
})
