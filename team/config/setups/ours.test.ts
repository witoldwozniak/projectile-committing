// Which program gets what of ours: on OpenCode itself, with programs that write down what they were started with.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { chmodSync, existsSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { PASS_TOKEN, PASSWORD, Server, until } from "./stand-ins.ts"

const LIMIT = 40_000
const GITHUB_TOKEN = "ghp_standInForTheTeamsOwn"
/** Something that nobody put on a list yet. */
const NEW_SIGN_IN = "opens-something-new"
/** All that opens something. */
const OURS = { OPENCODE_SERVER_PASSWORD: PASSWORD, GH_TOKEN: GITHUB_TOKEN, PROJECTILE_COMMITTING_PASS_TOKEN: PASS_TOKEN, A_NEW_SIGN_IN: NEW_SIGN_IN }

let server: Server
/** A program that writes down what it was started with, and does something then. */
const looks = (name: string) => join(server.home, "bin", `looks-${name}`)
const program = (name: string, then = "true") => {
	writeFileSync(looks(name), `#!/bin/bash\nenv -0 > "${got(name)}.new" && mv "${got(name)}.new" "${got(name)}"\n${then}\n`)
	chmodSync(looks(name), 0o755)
}
const got = (name: string) => join(server.home, "standins", `got-${name}`)
/** What it got: each variable, and the names of those that hold one of ours. */
async function told(name: string) {
	await until(`the program ${name}`, () => existsSync(got(name)))
	const all = Object.fromEntries(readFileSync(got(name), "utf8").split("\0").filter(Boolean).map((line) => [line.slice(0, line.indexOf("=")), line.slice(line.indexOf("=") + 1)]))
	const ours = Object.keys(all).filter((name) => name.startsWith("PROJECTILE_COMMITTING_") || name in OURS || Object.values(OURS).some((value) => all[name]!.includes(value)))
	return { all, ours: ours.sort() }
}
const local = (name: string, environment?: Record<string, string>) => ({ type: "local", command: [looks(name)], ...(environment && { environment }) })
const NAMED = { GH_TOKEN: "{env:GH_TOKEN}", GITHUB_PERSONAL_ACCESS_TOKEN: "{env:GH_TOKEN}", LAMP: "lit" }
const settings = (servers: object) => ({
	mcp: { servers },
	formatter: { lamps: { command: [looks("formatter"), "$FILE"], extensions: [".lamp"] } },
	commands: { lamps: { description: "Looks", template: `See !\`${looks("template")}\`` } },
})

beforeAll(async () => {
	server = await Server.start({ given: { GH_TOKEN: GITHUB_TOKEN, A_NEW_SIGN_IN: NEW_SIGN_IN } })
	for (const name of ["mcp", "mcp-named", "mcp-later", "mcp-later-named"]) program(name, "exec sleep 60")
	for (const name of ["formatter", "template", "terminal", "daemon", "hook", "made"]) program(name)
	await server.restart(() => server.settings(settings({ first: local("mcp"), named: local("mcp-named", NAMED) })))
}, 60_000)
afterAll(() => server?.stop())

test("an MCP server gets nothing of ours, unless its settings name it", async () => {
	const project = server.project("servers")
	await server.session(project)
	const plain = await told("mcp")
	expect(plain.ours).toEqual([])
	// The rest is there: it is a program of the user.
	expect(plain.all).toMatchObject({ HOME: server.home, OPENCODE_CONFIG_DIR: join(server.home, "config") })
	const named = await told("mcp-named")
	expect(named.ours).toEqual(["GH_TOKEN", "GITHUB_PERSONAL_ACCESS_TOKEN"])
	expect(named.all).toMatchObject({ GH_TOKEN: GITHUB_TOKEN, GITHUB_PERSONAL_ACCESS_TOKEN: GITHUB_TOKEN, LAMP: "lit" })
	// Also when the settings are read again, long after the plugin took them away.
	server.settings(settings({ first: local("mcp-later"), named: local("mcp-later-named", NAMED) }))
	// OpenCode takes them in once somebody asks for the servers.
	await until("the settings", async () => (await server.call("GET", `mcp?location%5Bdirectory%5D=${encodeURIComponent(project)}`)) && existsSync(got("mcp-later")))
	expect((await told("mcp-later")).ours).toEqual([])
	expect((await told("mcp-later-named")).ours).toEqual(["GH_TOKEN", "GITHUB_PERSONAL_ACCESS_TOKEN"])
}, LIMIT)

test("a formatter, a command's template and a terminal get nothing of ours", async () => {
	const project = server.project("others")
	const session = await server.session(project)
	await server.say(session, { tools: [{ name: "write", input: { path: join(project, "one.lamp"), content: "lit\n" } }] })
	await server.outcome(session)
	expect((await told("formatter")).ours).toEqual([])
	server.answers.push({ said: "lamps", turns: [{ text: "Seen." }] })
	expect((await server.call("POST", `session/${session}/command`, { name: "lamps", text: "/lamps" })).status).toBeLessThan(300)
	expect((await told("template")).ours).toEqual([])
	expect((await server.call("POST", `pty?location%5Bdirectory%5D=${encodeURIComponent(project)}`, { command: looks("terminal"), args: [] })).status).toBe(200)
	expect((await told("terminal")).ours).toEqual([])
	// The window's own terminals run in a program that outlives the server.
	expect((await server.call("POST", `experimental/session/${session}/terminal`, { title: "T", cwd: project, command: looks("daemon"), args: [], env: {} })).status).toBe(200)
	expect((await told("daemon")).ours).toEqual([])
}, LIMIT)

test("agents, the project's commands and Git's hooks get the sign-in at GitHub and nothing else of ours", async () => {
	const project = server.project("commands")
	writeFileSync(join(project, ".git/hooks/post-checkout"), `#!/bin/sh\nexec ${looks("hook")}\n`)
	chmodSync(join(project, ".git/hooks/post-checkout"), 0o755)
	await server.setups({ projects: { [project]: { worktree_made: [looks("made")] } } })
	const session = await server.session(project)
	const { output } = await server.shell(session, `echo "[\${#GH_TOKEN}] $GH_TOKEN"; env | cut -d= -f1 | sort | tr '\\n' ' '`)
	expect(output).toContain(`[${GITHUB_TOKEN.length}] [hidden]`)
	for (const name of Object.keys(OURS)) if (name !== "GH_TOKEN") expect(output).not.toContain(name)
	const { projectID } = (await server.call("GET", `session/${session}`)).data
	expect((await server.call("POST", "worktree", { projectID, name: "tree", directory: server.home })).directory).toBe(join(server.home, "tree"))
	expect((await told("made")).ours).toEqual(["GH_TOKEN"])
	// The hooks of a repository run for what an agent does there, and not for what the server does (../../front).
	await server.shell(session, "git switch -q -c another")
	expect((await told("hook")).ours).toEqual(["GH_TOKEN"])
	// The page says that `gh` has one.
	expect((await server.look(project)).tools.find(({ name }: any) => name === "gh").installed.token).toBe(true)
}, LIMIT)

test("a sign-in at GitHub that comes later reaches the commands that need it, and nothing else", async () => {
	const without = await Server.start()
	try {
		const project = without.project("later")
		const session = await without.session(project)
		const print = `echo "[\${#GH_TOKEN}] $GH_TOKEN"`
		expect((await without.shell(session, print)).output).toContain("[0]")
		expect(without.seen()).toContain("There is no token for GitHub yet")
		const take = (token: string) => without.call("POST", `rpc/projectile-committing.setups/take_github_token?location%5Bdirectory%5D=${encodeURIComponent(project)}`, { input: { token } })
		for (const wrong of ["", "hunter2 and more", `${GITHUB_TOKEN}\nLAMP=1`]) {
			const answer = JSON.stringify(await take(wrong))
			expect(answer).toContain("That isn't a token of GitHub")
			expect(answer).not.toContain("hunter2")
		}
		expect((await take(GITHUB_TOKEN)).status).toBe(200)
		expect((await without.shell(session, print)).output).toContain(`[${GITHUB_TOKEN.length}] [hidden]`)
		// A new one takes the place of the old one, and both stay hidden.
		const renewed = "github_pat_aNewOneForTheTeam"
		await take(renewed)
		expect((await without.shell(session, print)).output).toContain(`[${renewed.length}] [hidden]`)
		writeFileSync(join(project, "old.txt"), `It was ${GITHUB_TOKEN}.\n`)
		expect((await without.shell(session, "cat old.txt")).output).toContain("It was [hidden].")
		rmSync(join(project, "old.txt"))
		const looks = join(without.home, "bin/looks")
		writeFileSync(looks, `#!/bin/bash\nenv > "${without.home}/got.new" && mv "${without.home}/got.new" "${without.home}/got"\n`)
		chmodSync(looks, 0o755)
		await without.call("POST", `pty?location%5Bdirectory%5D=${encodeURIComponent(project)}`, { command: looks, args: [] })
		await until("the terminal", () => existsSync(join(without.home, "got")))
		expect(readFileSync(join(without.home, "got"), "utf8")).not.toContain("GH_TOKEN")
		expect(without.holding(GITHUB_TOKEN)).toEqual([])
	} finally {
		await without.stop()
	}
}, LIMIT)

test("no other program of the user reads what the server was started with, and those that it starts are as open as ever", async () => {
	const open = join(import.meta.dir, "ours.ts")
	const script = join(server.home, "closes.ts")
	writeFileSync(script, `import { close } from ${JSON.stringify(open)}
const [, , closes] = process.argv
if (closes) console.log(close())
const child = Bun.spawn(["sleep", "20"], { env: { CHILD: "opens-nothing" } })
await Bun.sleep(200)
console.log(process.pid + " " + child.pid)
await child.exited
`)
	// Root may read everything. Without its special rights it is a user like any other.
	const isRoot = process.getuid!() === 0
	const plain = isRoot ? ["setpriv", "--bounding-set=-all", "--inh-caps=-all"] : []
	const environ = (pid: string) => {
		const { exitCode, stdout } = Bun.spawnSync([...plain, "cat", `/proc/${pid}/environ`])
		return exitCode === 0 ? stdout.toString() : undefined
	}
	for (const closes of [false, true]) {
		const started = Bun.spawn([...plain, process.execPath, script, ...(closes ? ["closes"] : [])], { env: { ...process.env, LAMP: "opens-a-lamp" }, stdout: "pipe" })
		let said = ""
		for await (const piece of started.stdout) {
			said += Buffer.from(piece).toString()
			if (/\d+ \d+\n/.test(said)) break
		}
		const [own, child] = said.trim().split("\n").at(-1)!.split(" ") as [string, string]
		if (closes) expect(said).toStartWith("true\n")
		expect([closes, environ(own)?.includes("opens-a-lamp")]).toEqual([closes, closes ? undefined : true])
		expect([closes, environ(child)]).toEqual([closes, "CHILD=opens-nothing\0"])
		// Its name and its place among the others are told all the same: "What runs in your terminals" needs them.
		expect(readFileSync(`/proc/${own}/cmdline`, "utf8")).toContain("closes.ts")
		started.kill()
		process.kill(Number(child))
	}
	if (!isRoot) expect(environ(String(server.pid))).toBeUndefined()
}, LIMIT)
