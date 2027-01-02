// Proton Pass and GitHub's token on the page "Set up", with stand-ins for both and for the team's server. No real account is
// used, and the ways of `pass-cli` are those of its documentation.

import { afterAll, afterEach, beforeEach, expect, test } from "bun:test"
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { PASSWORD, Server } from "../config/setups/stand-ins.ts"
import { computer } from "../needs.ts"
import { pageOf } from "./accounts.ts"
import { carryOut, look, type At, type Link } from "./rows.ts"
import { here } from "./run.ts"

const TOKEN = "github_pat_lampoil0123456789lampoil"
const ANSWERS = "Resource not accessible by personal access token"

interface Item {
	title: string
	token: string
}

/** A computer with `pass-cli`, whose vaults are `vaults`, GitHub, and a server that runs. */
function world({ vaults = { Agents: [] } as Record<string, Item[]>, signedIn = true, gitHub = (_path: string): [number, string?] => [200], breaks = (_command: string): boolean => false, login = "", projects = ["/work/lighthouse"] } = {}) {
	const w = { vaults, signedIn, ran: [] as string[][], inputs: [] as string[], asked: [] as { address: string; method: string; body?: string; authorization: string }[], taken: undefined as string | undefined, serverTakes: true, closed: true, told: 0 }
	const ok = (out = "") => ({ code: 0, out, errors: "" })
	const fails = (errors: string) => ({ code: 1, out: "", errors })
	const pass = (args: string[], input: string | undefined, say?: (line: string) => void) => {
		const command = args.join(" ")
		const of = (name: string) => args.find((arg) => arg.startsWith(`${name}=`))?.slice(name.length + 1) ?? args[args.indexOf(name) + 1]!
		if (args[0] === "login") {
			for (const line of login.split("\n")) say?.(line)
			return w.signedIn ? ok() : fails(login)
		}
		if (!w.signedIn) return fails("there is no session")
		if (breaks(command)) return fails(`it broke at https://account.proton.me/x?code=lamp`)
		if (command === "vault list --output json") return ok(JSON.stringify({ vaults: Object.keys(vaults).map((name) => ({ name, share_id: "s" })) }))
		if (command.startsWith("vault create")) return (vaults[of("--name")] = []), ok()
		if (command.startsWith("item list")) return ok(JSON.stringify({ items: vaults[of("--vault-name")]!.map(({ title }) => ({ title, folder_id: null })), folders: [] }))
		if (command.startsWith("item update")) {
			vaults[of("--vault-name")]!.find(({ title }) => title === of("--item-title"))!.title = of("--field").replace("title=", "")
			return ok()
		}
		if (command.startsWith("item create note")) {
			const { title, extra_fields: [field] } = JSON.parse(input!)
			expect([field.kind, field.title]).toEqual(["hidden", "token"])
			vaults[of("--vault-name")]!.push({ title, token: field.value })
			return ok()
		}
		if (command.startsWith("item view pass://")) {
			const [, vault, title] = args[2]!.match(/^pass:\/\/([^/]+)\/([^/]+)\/token$/)!
			return ok(`${vaults[vault!]!.find((item) => item.title === title)!.token}\n`)
		}
		return ok()
	}
	const at: At = {
		home: "/data",
		// No program says its version: the real ones would be started at every look, Claude Code and Clang among them.
		computer: { ...computer, which: (program) => `/usr/bin/${program}`, version: () => "", complains: () => "" },
		read: () => undefined,
		real: (path) => path,
		write: () => {},
		server: { url: "http://127.0.0.1:1", password: "the-password" },
		signedIn: async () => void w.told++,
		async run(command, say, how) {
			w.ran.push(command)
			if (how?.input) w.inputs.push(how.input)
			if (command[0] === "pass-cli") return pass(command.slice(1), how?.input, say)
			return ok(`https://github.com/ada${command[2]}.git\n`.replace("/work", ""))
		},
		async fetch(address, init) {
			const { pathname, host } = new URL(address)
			w.asked.push({ address, method: init.method!, body: init.body as string | undefined, authorization: (init.headers as Record<string, string>).authorization! })
			if (host === "api.github.com") {
				const [status, message] = gitHub(pathname)
				return Response.json({ message }, { status })
			}
			if (pathname === "/api/project") return Response.json([{ canonical: "/" }, ...projects.map((canonical) => ({ canonical }))])
			if (pathname === "/api/integration") return Response.json({ data: [] })
			if (pathname.endsWith("/version")) return Response.json({ output: { version: 1, closed: w.closed, github: w.taken !== undefined, agents: { token: false, ends: null, opens: null } } })
			if (pathname.endsWith("/token_place")) return Response.json({ output: { place: "pass://Agents/projectile-committing-agents/token", secrets: [] } })
			if (!w.serverTakes) return Response.json({ message: `refused ${TOKEN}` }, { status: 400 })
			w.taken = JSON.parse(init.body as string).input.token
			return Response.json({ output: {} })
		},
	}
	const row = async (id: string) => (await look(at)).find((row) => row.id === id)!
	const lines: string[] = []
	const links: Link[] = []
	const click = async (id: string, given: Record<string, string> = {}) => {
		const say = Object.assign((line: string) => void lines.push(line), { link: (link: Link) => void links.push(link) })
		return carryOut(at, { id, given, shown: (await row(id)).shows }, say)
	}
	return { ...w, w, at, row, click, lines, links }
}

test("a server that other programs can read is said, and otherwise the page has no line for it", async () => {
	const { at, w } = world()
	const closed = async () => (await look(at)).find(({ id }) => id === "closed")
	expect(await closed()).toBeUndefined()
	w.closed = false
	expect(await closed()).toMatchObject({ state: "missing", says: expect.stringContaining("can read the app's password") })
	at.server = undefined
	expect(await closed()).toBeUndefined()
})

test("the pages for providers and tools are linked, and say how many are connected", async () => {
	const { at, row, ran } = world()
	expect(await row("models")).toMatchObject({ state: "missing", goes: { page: "accounts" } })
	const { fetch } = at
	at.fetch = async (address, init) => (address.includes("/api/integration?") ? Response.json({ data: [{ name: "OpenAI", connections: [{}] }, { name: "xAI", connections: [] }, { name: "browser", source: "mcp", connections: [{}] }] }) : fetch(address, init))
	expect(await row("models")).toMatchObject({ state: "there", says: "Connected: OpenAI." })
	expect(await row("tools")).toMatchObject({ goes: { page: "tools" } })
	delete at.server
	for (const id of ["models", "tools"]) expect([(await row(id)).state, (await row(id)).goes]).toEqual(["unknown", undefined])
	expect(passes(ran)).toEqual([])
})

/** Everything under `folder` that some program could read, and what this process has open. */
const files = (folder: string) => readdirSync(folder, { recursive: true, withFileTypes: true }).filter((file) => file.isFile()).map((file) => join(file.parentPath, file.name))

test("the address of a sign-in is in no file, and only a step that says so outlives the app", async () => {
	for (const [id, program, ask, line] of [
		["proton_pass", "pass-cli", "info", "https://account.proton.me/login?code=lampoil"],
		["claude", "claude", "auth status", "https://claude.com/oauth/authorize?state=lampoil"],
	] as const) {
		const temporary = join(home, "tmp")
		mkdirSync(temporary, { recursive: true })
		// It prints the address and then looks at what its output is.
		writeFileSync(join(home, "bin", program), `#!/bin/sh
case "$*" in
--version) echo "2.1.300 (Claude Code)"; exit;;
"${ask}") echo '{"loggedIn": false}'; exit 1;;
esac
echo "Open ${line}"
out=$(readlink /proc/$$/fd/1 /proc/$$/fd/2); echo "$out" > "${home}/outputs"
sleep 0.3
exit 1
`)
		chmodSync(join(home, "bin", program), 0o755)
		const child = Bun.spawn([process.execPath, join(import.meta.dir, "run.ts")], { env: { PATH: `${join(home, "bin")}:${process.env.PATH}`, HOME: home, TMPDIR: temporary, HTTPS_PROXY: "http://127.0.0.1:9" }, stdio: ["pipe", "pipe", "inherit"] })
		let told = ""
		const reading = (async () => { for await (const part of child.stdout) told += new TextDecoder().decode(part) })()
		const asks = async (ask: object, tell: string) => {
			told = ""
			child.stdin.write(`${JSON.stringify(ask)}\n`)
			child.stdin.flush()
			const end = Date.now() + 10_000
			while (!told.includes(`"tell":"${tell}"`)) {
				if (Date.now() > end) throw new Error(`no ${tell}`)
				await Bun.sleep(10)
			}
			return told.trim().split("\n").map((line) => JSON.parse(line))
		}
		const shown = async () => (await asks({ ask: "check" }, "rows")).at(-1).rows.find((row: { id: string }) => row.id === id).shows
		if (id === "proton_pass") await asks({ ask: "do", id, given: {}, shown: await shown() }, "ended")
		const before = await shown()
		await asks({ ask: "do", id, given: {}, shown: before }, "link")
		expect(files(home).filter((file) => !file.startsWith(join(home, "bin")) && readFileSync(file, "utf8").includes("lampoil"))).toEqual([])
		const end = Date.now() + 10_000
		while (!told.includes('"tell":"ended"') && Date.now() < end) await Bun.sleep(10)
		// Pipes or sockets, and no file that was deleted while it is still open.
		expect(readFileSync(join(home, "outputs"), "utf8")).toMatch(/^(pipe|socket):\S+\n(pipe|socket):\S+\n$/)
		child.stdin.end()
		await child.exited
		await reading
	}
	await expect(here.run(["true"], undefined, { whole: true, limit: 5 })).rejects.toThrow("no limit")
}, 30_000)

const passes = (ran: string[][]) => ran.filter(([program]) => program === "pass-cli").map((command) => command.slice(1).join(" "))

test("a look at the page never uses the user's sign-in at Proton Pass", async () => {
	const { row, ran, click } = world()
	for (let i = 0; i < 3; i++) expect(await row("proton_pass")).toMatchObject({ state: "unknown", button: "Check" })
	expect(passes(ran)).toEqual([])
	expect(await click("proton_pass")).toBeUndefined()
	expect(passes(ran)).toEqual(["info"])
	expect(await row("proton_pass")).toMatchObject({ state: "there", says: "You are signed in." })
	expect(passes(ran)).toEqual(["info"])
})

test("signing in names only a page of Proton, and what pass-cli writes isn't repeated", async () => {
	const { click, row, w, links, lines, ran } = world({ signedIn: false, login: "Open https://evil.example/login\nOpen this: https://account.proton.me/desktop/login?app=pass#code=lamp" })
	expect(await click("proton_pass")).toBeUndefined()
	expect(await row("proton_pass")).toMatchObject({ state: "missing", button: "Sign in" })
	const problem = await click("proton_pass")
	expect(problem).toStartWith("The sign-in didn't work.")
	expect(problem).not.toContain("lamp")
	expect(links).toEqual([{ label: "Open Proton's page", address: "https://account.proton.me/desktop/login?app=pass#code=lamp" }])
	expect(lines).toEqual([])
	expect(w.told).toBe(0)
	w.signedIn = true
	expect(await click("proton_pass")).toBeUndefined()
	expect(await row("proton_pass")).toMatchObject({ state: "there" })
	// The team asks for its tokens again by itself.
	expect(w.told).toBe(1)
	expect(passes(ran)).toEqual(["info", "login", "info", "login", "info"])
})

test("an extra password is a matter for a terminal", async () => {
	const { click, row, w } = world({ signedIn: false, login: "Enter your extra password:" })
	await click("proton_pass")
	expect(await click("proton_pass")).toBeUndefined()
	expect(await row("proton_pass")).toMatchObject({ state: "missing", copy: "pass-cli login", button: "Check" })
	w.signedIn = true
	await click("proton_pass")
	expect(await row("proton_pass")).toMatchObject({ state: "there" })
})

test("only addresses of Proton count", () => {
	for (const good of ["https://account.proton.me/x", "https://proton.me/", "Go to https://pass.proton.me/login?a=b now"]) expect(pageOf(["proton.me"], good)).toBeDefined()
	for (const bad of ["http://account.proton.me/x", "https://proton.me.evil.example/", "https://evilproton.me/", "https://account.proton.me@evil.example/", "https://me@account.proton.me/", "https://account.proton.me:8443/", "nothing", "https://"])
		expect([bad, pageOf(["proton.me"], bad)]).toEqual([bad, undefined])
})

test("a token is tried, saved, read again and handed to the team, and shows nowhere", async () => {
	const { click, row, vaults, w, ran, inputs, asked, lines } = world({ vaults: {} })
	const before = await row("github_token")
	expect(before.state).toBe("missing")
	expect(before.steps!.join()).toContain("exactly ada/lighthouse")
	const page = new URL(before.link!.address)
	expect([page.origin + page.pathname, page.searchParams.get("contents"), page.searchParams.get("pull_requests"), page.searchParams.get("actions")]).toEqual(["https://github.com/settings/personal-access-tokens/new", "write", "write", "read"])
	expect(page.searchParams.get("name")!.length).toBeLessThanOrEqual(40)
	expect(await click("github_token", { token: ` ${TOKEN}\n` })).toBeUndefined()
	expect(vaults).toEqual({ Agents: [{ title: "command-center-github", token: TOKEN }] })
	expect(w.taken).toBe(TOKEN)
	const after = await row("github_token")
	expect(after.state).toBe("there")
	// Never on a command line, and never in what is said or shown.
	expect(JSON.stringify([ran, lines, before, after])).not.toContain("lampoil")
	expect(inputs.length).toBe(1)
	// GitHub alone gets it as a sign-in, and nothing is sent that could make something there.
	for (const { address, authorization, body } of asked) {
		expect(address).not.toContain("lampoil")
		if (address.startsWith("https://api.github.com/")) expect([authorization, body ?? "{}"]).toEqual([`Bearer ${TOKEN}`, "{}"])
		else expect(authorization).toBe(`Basic ${btoa("opencode:the-password")}`)
	}
	expect(asked.filter(({ body }) => body?.includes(TOKEN)).map(({ address }) => new URL(address).pathname)).toEqual(["/api/rpc/projectile-committing.setups/take_github_token"])
})

test("one that is no token, or that opens everything, goes nowhere", async () => {
	const { click, ran, asked } = world()
	for (const [given, why] of [["", "That isn't a token"], ["hunter2", "That isn't a token"], [`${TOKEN} x`, "That isn't a token"], ["ghp_lampoil", "opens everything"], ["gho_lampoil", "opens everything"]] as const) {
		const problem = await click("github_token", { token: given })
		expect(problem).toContain(why)
		if (given) expect(problem).not.toContain(given)
	}
	expect(passes(ran)).toEqual([])
	expect(asked.filter(({ address }) => address.includes("api.github.com"))).toEqual([])
})

test("a token that GitHub doesn't take, or that surely lacks something, isn't saved", async () => {
	const tries = async (gitHub: (path: string) => [number, string?]) => {
		const { click, vaults, w } = world({ gitHub })
		const problem = await click("github_token", { token: TOKEN })
		if (problem) expect([vaults.Agents, w.taken]).toEqual([[], undefined])
		return problem
	}
	const only = (part: string, status: number, message?: string) => (path: string): [number, string?] => (path.endsWith(part) ? [status, message] : [200])
	expect(await tries(only("/user", 401))).toContain("doesn't know this token")
	expect(await tries(only("/user", 503, "Busy."))).toContain("503")
	expect(await tries(only("/repos/ada/lighthouse", 404))).toContain("doesn't open ada/lighthouse")
	expect(await tries((path) => (/refs|pulls/.test(path) ? [403, ANSWERS] : [200]))).toContain("It lacks: Contents: Read and write, Pull requests: Read and write.")
	expect(await tries(only("/actions/runs", 403, ANSWERS))).toContain("It lacks: Actions: Read-only.")
	// An empty request is refused for being empty, and whatever else isn't clear is left to the first use.
	expect(await tries((path) => (/refs|pulls/.test(path) ? [422, "Invalid request."] : [200]))).toBeUndefined()
	expect(await tries(only("/actions/runs", 403, "API rate limit exceeded"))).toBeUndefined()
	const { click, at, vaults } = world()
	const { fetch } = at
	at.fetch = (address, init) => (address.includes("github.com") ? Promise.reject(new Error(`no ${TOKEN}`)) : fetch(address, init))
	expect(await click("github_token", { token: TOKEN })).toBe("GitHub can't be reached, so the token wasn't tried and isn't saved.")
	expect(vaults.Agents).toEqual([])
})

test("an old token keeps its item under another name, and the user is reminded to delete it at GitHub", async () => {
	const { click, row, vaults } = world({ vaults: { Agents: [{ title: "other", token: "x" }, { title: "command-center-github", token: "old" }] } })
	expect((await row("github_token")).shows).toContain("stays under another name")
	expect(await click("github_token", { token: TOKEN })).toBeUndefined()
	const [other, old, now] = vaults.Agents!
	expect([other!.title, old!.token, now]).toEqual(["other", "old", { title: "command-center-github", token: TOKEN }])
	expect(old!.title).toStartWith("command-center-github, replaced 2")
	expect(await row("github_token")).toMatchObject({ state: "there", link: { label: "Open your tokens on GitHub", address: "https://github.com/settings/personal-access-tokens" } })
	expect((await row("github_token")).says).toContain("delete it on GitHub")
})

test("when it can't be saved, the old one stays where the start reads it", async () => {
	for (const broken of ["vault list", "vault create", "item list", "item update", "item create"]) {
		const had = broken !== "vault create"
		const { click, vaults, w } = world({ vaults: had ? { Agents: [{ title: "command-center-github", token: "old" }] } : {}, breaks: (command) => command.startsWith(broken) })
		const problem = await click("github_token", { token: TOKEN })
		expect(problem).toContain("it broke at (an address)")
		expect([vaults.Agents, w.taken]).toEqual([had ? [{ title: "command-center-github", token: "old" }] : undefined, undefined])
	}
	const { click, at, vaults } = world()
	const { run } = at
	at.run = async (command, ...more) => (command.includes("json") ? { code: 0, out: "- Agents", errors: "" } : run(command, ...more))
	expect(await click("github_token", { token: TOKEN })).toContain("nothing was changed")
	expect(vaults.Agents).toEqual([])
})

test("a program or a service that repeats the token shows it to nobody", async () => {
	for (const broken of ["vault list", "item list", "item create", "item view"]) {
		const { click, at, lines } = world()
		const { run } = at
		// Long, so that only the end of it is said, and that begins in the middle of a token.
		const repeats = `${TOKEN} `.repeat(40)
		at.run = async (command, say, how) => (command.join(" ").includes(broken) ? (say?.(repeats), { code: 1, out: repeats, errors: `can't read ${how?.input}: ${repeats}` }) : run(command, say, how))
		const problem = await click("github_token", { token: TOKEN })
		expect(problem).toContain("[hidden]")
		expect(problem + lines.join()).not.toMatch(/lampoil|github_pat|0123456789/)
	}
	const { click } = world({ gitHub: () => [500, `Bad header: ${TOKEN}`] })
	const problem = await click("github_token", { token: TOKEN })
	expect(problem).toContain("500")
	expect(problem).not.toContain("lampoil")
})

test("when the old item can't get its name back, the page says what it is called now", async () => {
	let renamed = 0
	const { click, vaults } = world({ vaults: { Agents: [{ title: "command-center-github", token: "old" }] }, breaks: (command) => command.startsWith("item create") || (command.startsWith("item update") && renamed++ > 0) })
	const problem = await click("github_token", { token: TOKEN })
	expect(problem).toStartWith("Proton Pass didn't save the token.")
	expect(problem).toContain(`"${vaults.Agents![0]!.title}"`)
	expect(problem).toContain("command-center-github")
})

test("a team that doesn't take the token gets it at its next start, and the answer isn't repeated", async () => {
	const { click, w, vaults } = world()
	w.serverTakes = false
	const problem = await click("github_token", { token: TOKEN })
	expect(problem).toContain("works from the next start")
	expect(problem).not.toContain("lampoil")
	expect(vaults.Agents!.length).toBe(1)
})

test("Claude Code says itself whether it is new enough and signed in", async () => {
	const { at, row, click, links, lines } = world()
	const says = (version: string, status: string, login = 0) => {
		at.computer = { ...at.computer, version: () => version }
		at.run = async (command, say) => {
			if (command[2] === "status") return { code: 1, out: status, errors: "" }
			expect(command).toEqual(["claude", "auth", "login"])
			say?.("If the browser doesn't open, visit: https://claude.com/oauth/authorize?state=lampoil")
			return { code: login, out: "", errors: "lampoil" }
		}
	}
	says("2.1.248 (Claude Code)", '{"loggedIn": true, "email": "ada@example.com"}')
	const there = await row("claude")
	expect(there.state).toBe("there")
	expect(JSON.stringify(there)).not.toContain("ada@")
	says("2.1.99 (Claude Code)", "")
	expect(await row("claude")).toMatchObject({ state: "missing", copy: "claude update" })
	for (const [version, status] of [["", ""], ["2.1.300 (Claude Code)", "no JSON"], ["2.1.300 (Claude Code)", "{}"]] as const) {
		says(version, status)
		expect((await row("claude")).state).toBe("unknown")
	}
	says("2.1.300 (Claude Code)", '{"loggedIn": false}')
	expect(await click("claude")).toBeUndefined()
	expect(links).toEqual([{ label: "Open Claude's page", address: "https://claude.com/oauth/authorize?state=lampoil" }])
	says("2.1.300 (Claude Code)", '{"loggedIn": false}', 1)
	const problem = await click("claude")
	expect(problem).toContain("didn't work")
	expect(problem + lines.join()).not.toContain("lampoil")
	at.computer = { ...at.computer, which: () => null }
	expect(await row("claude")).toMatchObject({ state: "missing", link: { address: "https://code.claude.com/docs/en/setup" } })
})

test("before there is a team nothing is asked", async () => {
	const { at, asked } = world()
	delete at.server
	const row = (await look(at)).find(({ id }) => id === "github_token")!
	expect([row.state, row.button, row.fields]).toEqual(["unknown", undefined, undefined])
	expect(asked).toEqual([])
})

// The real program that the window talks with, a real server of the team, and a `pass-cli` that writes down how it was called.

let home: string
let server: Server | undefined
beforeEach(() => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-accounts-"))
	mkdirSync(join(home, "bin"))
})
afterEach(() => rmSync(home, { recursive: true, force: true }))
afterAll(() => server?.stop())

test("what is secret reaches a program over its input alone", async () => {
	const program = join(home, "bin/pass-cli")
	writeFileSync(program, `#!/bin/sh\ntr '\\0' '\\n' < /proc/$$/cmdline > "${home}/called"; env > "${home}/env"; cat > "${home}/read"\n`)
	chmodSync(program, 0o755)
	const { code } = await here.run([program, "item", "create"], undefined, { input: TOKEN })
	expect([code, readFileSync(join(home, "read"), "utf8")]).toEqual([0, TOKEN])
	expect(readFileSync(join(home, "called"), "utf8") + readFileSync(join(home, "env"), "utf8")).not.toContain("lampoil")
	const slow = await here.run(["sleep", "20"], undefined, { limit: 50 })
	expect(slow.code).not.toBe(0)
})

test("the team's own server says whether there is a token, and takes one", async () => {
	server = await Server.start()
	const project = join(home, "project")
	mkdirSync(project)
	Bun.spawnSync(["git", "init", "-q", project])
	Bun.spawnSync(["git", "-C", project, "remote", "add", "origin", "git@github.com:ada/lighthouse.git"])
	const { w } = world()
	const kept = world().at
	const at: At = { ...kept, home, server: { url: server.url, password: PASSWORD }, run: (command, say, how) => (command[0] === "git" ? here.run(command, say, how) : kept.run(command, say, how)) }
	at.fetch = (address, init) => (address.startsWith(server!.url) ? fetch(address, init) : kept.fetch(address, init))
	await server.look(project)
	const row = async () => (await look(at)).find(({ id }) => id === "github_token")!
	const before = await row()
	expect(before).toMatchObject({ state: "missing" })
	// OpenCode has a list of its own for the providers. Here the stand-in is named in the settings, and nobody signed in.
	expect(await look(at).then((rows) => rows.find(({ id }) => id === "models"))).toMatchObject({ state: "missing", says: "None is connected, so no agent can answer yet." })
	expect(await carryOut(at, { id: "github_token", given: { token: TOKEN }, shown: before.shows }, () => {})).toBeUndefined()
	expect((await row()).state).toBe("there")
	expect(w.taken).toBeUndefined()
	expect(existsSync(join(home, "project"))).toBe(true)
}, 60_000)

test("the password of the server comes in a line, which is never repeated", async () => {
	const child = Bun.spawn([process.execPath, join(import.meta.dir, "run.ts")], {
		env: { PATH: process.env.PATH, HOME: home },
		stdio: [new Blob(['{"ask":"server","url":"http://127.0.0.1:1","password":"lampoil"}\n{"ask":"check"}\n']), "pipe", "pipe"],
	})
	const [out, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
	expect(out.trim().split("\n").length).toBe(1)
	const row = JSON.parse(out).rows.find(({ id }: { id: string }) => id === "github_token")
	expect(row.state).toBe("unknown")
	expect(out + errors).not.toContain("lampoil")
})
