// The agents' sign-in at Proton Pass, with a stand-in for it that knows vaults, items and agents. No real account is used, and the
// ways of `pass-cli` are those of its documentation.

import { afterEach, beforeEach, expect, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { markOf, OPENS, trialFolder } from "../config/setups/opens.ts"
import { AGENTS_TOKEN } from "../config/setups/setup.ts"
import { PASSWORD, Server } from "../config/setups/stand-ins.ts"
import { computer } from "../needs.ts"
import { carryOut, look, type At } from "./rows.ts"
import { here } from "./run.ts"

const LAMP = "pass://work/lamp/token"
const HORN = "pass://work/horn/key"
const SECRET = "lampoil-itself"

interface Agent {
	token: string
	items: string[]
	/** It was made by hand, for whole vaults. */
	vaults: string[]
}

let home: string
beforeEach(() => (home = mkdtempSync(join(tmpdir(), "projectile-committing-agents-"))))
afterEach(() => rmSync(home, { recursive: true, force: true }))

function world({ secrets = [LAMP], agents = {} as Record<string, Agent>, token = undefined as string | undefined } = {}) {
	const w = {
		/** What the server keeps. */
		secrets,
		place: AGENTS_TOKEN,
		/** Called each time the server is asked for that. */
		asked: () => {},
		/** What it answers in its place. */
		refuses: undefined as (() => Response) | undefined,
		agents,
		vaults: { work: ["lamp", "horn", "private"], Agents: ["command-center-github"] } as Record<string, string[]>,
		/** What the start would read. */
		saved: undefined as string | undefined,
		/** What the team uses. */
		used: token,
		ends: null as string | null,
		breaks: (_command: string): boolean => false,
		ran: [] as string[],
		envs: [] as (Record<string, string> | undefined)[],
		made: 0,
	}
	const ok = (out = "") => ({ code: 0, out, errors: "" })
	const fails = (errors: string) => ({ code: 1, out: "", errors })
	const pass = (args: string[], input?: string, env?: Record<string, string>) => {
		const command = args.join(" ")
		w.ran.push(command)
		w.envs.push(env)
		const of = (name: string) => args.find((arg) => arg.startsWith(`${name}=`))?.slice(name.length + 1) ?? args[args.indexOf(name) + 1]!
		if (w.breaks(command)) return fails(`it broke with ${input} and ${JSON.stringify(env)} and pst_${w.made}secret::KEY`)
		const session = env?.PROTON_PASS_SESSION_DIR
		if (session) {
			// The agent's own sign-in.
			const file = join(session, "in")
			if (args[0] === "login") {
				const agent = Object.values(w.agents).find(({ token }) => token === env.PROTON_PASS_PERSONAL_ACCESS_TOKEN)
				if (!agent) return fails("invalid token")
				writeFileSync(file, agent.token)
				return ok()
			}
			if (args[0] === "logout") return rmSync(file), ok()
			const agent = Object.values(w.agents).find(({ token }) => token === readFileSync(file, "utf8"))!
			const [, , vault, item] = args[2]!.split("/")
			return agent.items.includes(`${vault}/${item}`) ? ok(SECRET) : fails("no such item")
		}
		if (command === "vault list --output json") return ok(JSON.stringify({ vaults: Object.keys(w.vaults).map((name) => ({ name })) }))
		if (command.startsWith("item list")) return ok(JSON.stringify({ items: w.vaults[of("--vault-name")]!.map((title) => ({ title })) }))
		if (command.startsWith("item update")) return (w.vaults.Agents![w.vaults.Agents!.indexOf(of("--item-title"))] = of("--field").replace("title=", "")), ok()
		if (command.startsWith("item create")) {
			const { title, extra_fields } = JSON.parse(input!)
			w.vaults[of("--vault-name")]!.push(title)
			w.saved = extra_fields[0].value
			return ok()
		}
		if (command.startsWith("item view")) return ok(`${w.saved}\n`)
		if (command === "agent list --output human") return ok(Object.keys(w.agents).map((name) => `- [pat_1]: ${name} (expires: 2027-03-29)`).join("\n"))
		if (command.startsWith("agent create")) {
			const token = `pst_${++w.made}secret::KEY`
			w.agents[args[2]!] = { token, items: [], vaults: [] }
			return ok(JSON.stringify({ token: `PROTON_PASS_PERSONAL_ACCESS_TOKEN=${token}`, instruction: "…" }, null, 2))
		}
		if (command.startsWith("agent access grant")) {
			const [vault, item] = [of("--vault-name"), of("--item-title")]
			if (!w.vaults[vault]?.includes(item)) return fails("no such item")
			w.agents[args[3]!]!.items.push(`${vault}/${item}`)
			return ok()
		}
		if (command.startsWith("agent delete")) return delete w.agents[args[2]!] ? ok() : fails("no such agent")
		throw new Error(`pass-cli has no ${command}`)
	}
	const at: At = {
		home,
		// No program says its version: the real ones would be started at every look, Claude Code and Clang among them.
		computer: { ...computer, which: (program) => `/usr/bin/${program}`, version: () => "", complains: () => "" },
		read: here.read,
		real: (path) => path,
		write: here.write,
		server: { url: "http://127.0.0.1:1", password: "the-password" },
		run: async (command, _, how) => (command[0] === "pass-cli" ? pass(command.slice(1), how?.input, how?.env) : ok()),
		signedIn: async () => {},
		async fetch(address) {
			const { pathname } = new URL(address)
			if (pathname.endsWith("/check_sign_in")) {
				if (w.breaks("check_sign_in")) return new Response("no", { status: 400 })
				w.used = w.saved
				return Response.json({ output: {} })
			}
			if (pathname.endsWith("/token_place")) {
				w.asked()
				return w.refuses?.() ?? Response.json({ output: { place: w.place, secrets: [...w.secrets].sort() } })
			}
			if (pathname === "/api/project") return Response.json([])
			const note = existsSync(join(home, OPENS)) ? JSON.parse(readFileSync(join(home, OPENS), "utf8")) : undefined
			const opens = note && (note.mark === "none" || (w.used && note.mark === markOf(w.used))) ? note.items : null
			return Response.json({ output: { version: 1, closed: true, github: true, agents: { token: w.used !== undefined, ends: w.ends, opens } } })
		},
	}
	const row = async () => (await look(at)).find(({ id }) => id === "agents_pass")!
	const lines: string[] = []
	const click = async () => carryOut(at, { id: "agents_pass", given: {}, shown: (await row()).shows }, (line) => void lines.push(line))
	return { w, at, row, click, lines }
}

test("where no project names a secret nothing is offered, and a look never asks Proton Pass", async () => {
	const { w, row } = world({ secrets: [] })
	expect(await row()).toMatchObject({ state: "there", says: "No project names a secret, so agents need no sign-in." })
	w.secrets = [LAMP, HORN]
	const missing = await row()
	expect(missing).toMatchObject({ state: "missing", button: "Make it" })
	// Each item stands there before the click.
	expect(missing.shows).toContain("opens these items and nothing else: horn (in work), lamp (in work).")
	expect(w.ran).toEqual([])
})

test("a click makes a sign-in for exactly the items that are named, and its token shows nowhere", async () => {
	const { w, row, click, lines } = world({ secrets: [LAMP, "pass://work/lamp/other"] })
	// One from before was cut off.
	utimesSync(trialFolder(home), new Date(0), new Date(0))
	expect(await click()).toBeUndefined()
	const [[name, agent]] = Object.entries(w.agents) as [[string, Agent]]
	expect(name).toMatch(/^projectile-committing-\d{8}-\d{6}$/)
	expect(agent.items).toEqual(["work/lamp"])
	expect([w.saved, w.used]).toEqual([agent.token, agent.token])
	const now = await row()
	expect(now).toMatchObject({ state: "there", says: "Agents can open: lamp (in work)." })
	expect(JSON.stringify([w.ran, lines, now]) + readFileSync(join(home, OPENS), "utf8")).not.toMatch(/pst_|secret::|lampoil/)
	// Nothing of the trial is left.
	expect(readdirSync(home)).toEqual([OPENS])
	const trial = w.envs.filter((env) => env?.PROTON_PASS_SESSION_DIR)
	expect([trial.length, new Set(trial.map((env) => env!.PROTON_PASS_KEY_PROVIDER))]).toEqual([4, new Set(["fs"])])
	expect(w.ran.some((command) => command.includes("--vault ") || command.includes("grant") && command.includes("Agents"))).toBe(false)
})

test("an item that comes or goes needs one more click, and the one before is deleted", async () => {
	const { w, row, click } = world()
	await click()
	const [first] = Object.keys(w.agents)
	w.secrets = [HORN]
	const changed = await row()
	expect(changed).toMatchObject({ state: "missing", button: "Replace it" })
	expect(changed.says).toBe("Agents can't open these yet: horn (in work). No project names these any more: lamp (in work).")
	// So that both have names of their own.
	w.agents["projectile-committing-20260101-000000"] = w.agents[first!]!
	delete w.agents[first!]
	expect(await click()).toBeUndefined()
	expect(Object.values(w.agents).map(({ items }) => items)).toEqual([["work/horn"]])
	w.secrets = []
	expect(await row()).toMatchObject({ state: "missing", button: "Close it" })
	expect(await click()).toBeUndefined()
	expect(w.agents).toEqual({})
	expect(await row()).toMatchObject({ state: "there", says: "No project names a secret, and agents can open none." })
})

test("one that was made by hand is said to open more, and only a click replaces it", async () => {
	const { w, row, click } = world({ token: "pst_byhand::KEY", agents: { "projectile-committing": { token: "pst_byhand::KEY", items: [], vaults: ["Agents"] }, lamps: { token: "pst_other::KEY", items: [], vaults: [] }, "projectile-committing-mine": { token: "pst_mine::KEY", items: [], vaults: [] } } })
	const by_hand = await row()
	expect(by_hand).toMatchObject({ state: "unknown", button: "Replace it" })
	expect(by_hand.says).toContain("It may open a whole vault, which is more than your projects need.")
	expect(by_hand.shows).toContain('the agents "projectile-committing" and "projectile-committing-…" that were there before are deleted')
	expect(Object.keys(w.agents).length).toBe(3)
	expect(await click()).toBeUndefined()
	// Those of the user with other names stay.
	expect(Object.keys(w.agents).filter((name) => !/\d{6}$/.test(name))).toEqual(["lamps", "projectile-committing-mine"])
	expect(w.used).not.toBe("pst_byhand::KEY")
})

test("whatever goes wrong before it is saved leaves the one before, takes the new one back and shows no token", async () => {
	for (const broken of ["agent create", "agent access grant", "login", `item view ${LAMP}`, "vault list", "item list", "item create"]) {
		rmSync(join(home, OPENS), { force: true })
		const { w, click, row } = world({ token: "pst_byhand::KEY", agents: { "projectile-committing": { token: "pst_byhand::KEY", items: [], vaults: ["Agents"] } } })
		w.breaks = (command) => command.startsWith(broken)
		const problem = await click()
		expect([broken, problem]).toEqual([broken, expect.stringContaining("it broke")])
		expect(problem).not.toMatch(/pst_|secret::|lampoil/)
		if (broken !== "agent create") expect(Object.keys(w.agents)).toEqual(["projectile-committing"])
		expect(w.used).toBe("pst_byhand::KEY")
		w.breaks = () => false
		expect(await click()).toBeUndefined()
		expect((await row()).state).toBe("there")
		expect(Object.keys(w.agents).length).toBe(1)
	}
})

test("an agent without a saved token is said, and the next click makes a new one", async () => {
	const { w, click, row } = world()
	w.breaks = (command) => command.startsWith("item create") || command.startsWith("agent delete")
	const [problem, name] = [await click(), Object.keys(w.agents)[0]!]
	expect(problem).toContain(`The agent "${name}" may still be there at Proton Pass, without a saved token. The next click makes a new one and deletes it.`)
	const left = await row()
	expect(left.says).toStartWith(`An agent "${name}" was made at Proton Pass, and its token may not have been saved.`)
	expect(left).toMatchObject({ state: "missing", button: "Make it" })
	w.agents = { "projectile-committing-20260101-000000": w.agents[name]! }
	w.breaks = () => false
	expect(await click()).toBeUndefined()
	expect(Object.keys(w.agents)).not.toContain("projectile-committing-20260101-000000")
	expect((await row()).state).toBe("there")
})

test("one from before that can't be deleted is said until it is", async () => {
	const { w, click, row } = world({ token: "pst_byhand::KEY", agents: { "projectile-committing": { token: "pst_byhand::KEY", items: [], vaults: ["Agents"] } } })
	w.breaks = (command) => command.startsWith("agent delete")
	expect(await click()).toContain('The new sign-in works, but the agent "projectile-committing" from before couldn\'t be deleted.')
	expect((await row()).says).toStartWith("A sign-in from before couldn't be deleted, and may open more.")
	w.breaks = () => false
	expect(await click()).toBeUndefined()
	expect((await row()).state).toBe("there")
	expect(w.agents["projectile-committing"]).toBeUndefined()
})

test("a team that doesn't take the new one keeps the one before, which isn't deleted", async () => {
	const { w, click } = world({ token: "pst_byhand::KEY", agents: { "projectile-committing": { token: "pst_byhand::KEY", items: [], vaults: ["Agents"] } } })
	w.breaks = (command) => command === "check_sign_in"
	expect(await click()).toContain("The one before wasn't deleted.")
	expect([w.used, "projectile-committing" in w.agents]).toEqual(["pst_byhand::KEY", true])
})

test("the team's own sign-ins are never opened for agents", async () => {
	for (const own of ["pass://Agents/command-center-github/token", AGENTS_TOKEN]) {
		const { w, click } = world({ secrets: [own] })
		expect(await click()).toContain("agents may not open")
		expect(w.ran).toEqual([])
	}
})

test("an ID in the place of a name isn't taken, and a name that looks like an option is a name", async () => {
	const { w, click } = world({ secrets: ["pass://aBc123==/dEf456==/token"], token: "pst_byhand::KEY" })
	expect(await click()).toContain("not with their IDs")
	expect([w.agents, w.used]).toEqual([{}, "pst_byhand::KEY"])
	w.vaults["--role"] = ["--item-id", "lamp & horn; $(x)"]
	w.secrets = ["pass://--role/--item-id/token", "pass://--role/lamp & horn; $(x)/token"]
	expect(await click()).toBeUndefined()
	expect(Object.values(w.agents).map(({ items }) => items)).toEqual([["--role/--item-id", "--role/lamp & horn; $(x)"]])
	expect(w.ran.filter((command) => command.includes("grant")).every((command) => command.includes("--vault-name=--role --item-title="))).toBe(true)
})

test("no vault is made but the usual one", async () => {
	const { w, click } = world()
	w.place = "pass://mine/agents/token"
	expect(await click()).toContain("You have no vault called mine")
	expect([Object.keys(w.vaults), w.agents]).toEqual([["work", "Agents"], {}])
})

test("a sign-in that ends soon is offered anew, and nothing else is done than what was seen", async () => {
	const { w, at, row, click } = world()
	await click()
	const day = (days: number) => new Date(Date.now() + days * 24 * 60 * 60 * 1000).toISOString().slice(0, 10)
	w.ends = day(60)
	expect((await row()).says).toBe(`Agents can open: lamp (in work). Until ${w.ends}.`)
	w.ends = day(5)
	expect(await row()).toMatchObject({ state: "missing", says: `It ends on ${w.ends}.`, button: "Replace it" })
	const { shows: shown } = await row()
	w.secrets = [LAMP, HORN]
	const ran = w.ran.length
	expect(await carryOut(at, { id: "agents_pass", given: {}, shown }, () => {})).toContain("Something else is missing by now")
	expect(w.ran.length).toBe(ran)
})

test("what the server keeps is given only when it is what was seen, also when it changes right after the click", async () => {
	for (const change of [(w: any) => void (w.secrets = [LAMP, HORN]), (w: any) => void (w.secrets = []), (w: any) => void (w.place = "pass://work/horn/token")]) {
		const { w, at, row } = world()
		const { shows: saw } = await row()
		// The first look of the click still finds what was seen.
		let asked = 0
		w.asked = () => void (++asked === 2 && change(w))
		expect(await carryOut(at, { id: "agents_pass", given: {}, shown: saw }, () => {})).toContain("Look at it again, then click once more.")
		expect([asked, w.ran, w.agents, existsSync(join(home, OPENS))]).toEqual([2, [], {}, false])
		const anew = await row()
		expect(anew.shows).not.toBe(saw)
	}
})

test("without an answer of the server nothing is made, and the page says so", async () => {
	const answers: [() => Response, string][] = [
		[() => { throw new TypeError("Unable to connect.") }, "Unable to connect."],
		[() => new Response("busy", { status: 503 }), "The team's server answered 503."],
		[() => Response.json({ type: "refused", message: "setups.json has a mistake in it." }, { status: 400 }), "setups.json has a mistake in it."],
	]
	for (const [refuses, why] of answers) {
		const { w, at, row } = world()
		const { shows: saw } = await row()
		const click = () => carryOut(at, { id: "agents_pass", given: {}, shown: saw }, () => {})
		const words = `The team's server can't be asked which secrets your projects name, so a sign-in for agents can't be made now. ${why}`
		w.refuses = refuses
		const now = await row()
		expect(now).toMatchObject({ state: "unknown", says: words })
		expect(now.button).toBeUndefined()
		expect(await click()).toBe(words)
		// Or only after the first look.
		let asked = 0
		w.refuses = undefined
		w.asked = () => void (++asked === 2 && (w.refuses = refuses))
		expect(await click()).toBe(words)
		expect([w.ran, w.agents]).toEqual([[], {}])
	}
})

test("the team's own server takes the new sign-in, and says what it opens", async () => {
	const server = await Server.start({ pass: false })
	try {
		const project = join(server.home, ".local/share/projectile-committing/project")
		mkdirSync(project, { recursive: true })
		Bun.spawnSync(["git", "init", "-q", project])
		const [a, b] = [server.project("a"), server.project("b")]
		await server.setups({ projects: { [a]: { secrets: { LAMP_TOKEN: LAMP } }, [b]: { secrets: { LAMP_TOKEN: LAMP } } } })
		const { at, w } = world()
		const [run, own] = [at.run, join(server.home, ".local/share/projectile-committing")]
		at.home = own
		at.server = { url: server.url, password: PASSWORD }
		at.fetch = (address, init) => fetch(address, init)
		// What is saved here is what the server's own stand-in for Proton Pass finds and takes.
		at.run = async (command, say, how) => {
			const done = await run(command, say, how)
			if (command.includes("create") && w.saved) for (const file of ["pass-saved", "pass-good"]) server.standin(file, w.saved)
			return done
		}
		await server.look(project)
		const row = async () => (await look(at)).find(({ id }) => id === "agents_pass")!
		const before = await row()
		expect(before).toMatchObject({ state: "missing", button: "Make it" })
		// The page shows and gives what the server keeps, whatever the file says at that moment.
		const other = JSON.stringify({ agents_token: "pass://work/horn/token", projects: { [a]: { secrets: { LAMP_TOKEN: "pass://work/private/token" } } } })
		writeFileSync(server.setupFile, other)
		expect((await row()).shows).toBe(before.shows)
		writeFileSync(server.setupFile, other)
		expect(await carryOut(at, { id: "agents_pass", given: {}, shown: before.shows }, () => {})).toBeUndefined()
		expect(Object.values(w.agents).map(({ items }) => items)).toEqual([["work/lamp"]])
		expect(w.vaults.Agents).toContain("projectile-committing-agents")
		expect(await row()).toMatchObject({ state: "there", says: "Agents can open: lamp (in work)." })
		expect((await server.look(b)).pass).toMatchObject({ state: "works", opens: ["pass://work/lamp"] })
		expect((await server.shell(await server.session(b), 'echo "${#LAMP_TOKEN}"')).output).toContain('"22')
		expect(server.holding(w.saved!).filter((path) => !path.includes("/standins/"))).toEqual([])
	} finally {
		await server.stop()
	}
}, 60_000)
