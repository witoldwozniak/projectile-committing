// A server that started before Proton Pass gave its tokens, as team/start.ts starts it each time.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { COMES, inPlace, LATER } from "./ours.ts"
import { PASS_TOKEN, SECRET, Server, until } from "./stand-ins.ts"
import { gitHubIn, Tokens } from "./tokens.ts"

const TOKEN = "ghp_theLampOil0123456789"
const LIMIT = 60_000

// Whatever this process itself has, or got in another test.
const own = Object.getOwnPropertyDescriptor(process.env, "GH_TOKEN")
beforeAll(() => void (process.env.GH_TOKEN = ""))
afterAll(() => {
	delete process.env.GH_TOKEN
	if (own) process.env.GH_TOKEN = own.value
})

/** With the secret of a project, when it is to have one. */
async function early(secrets: object = {}) {
	const server = await Server.start({ pass: false, given: { GH_TOKEN: LATER, [COMES]: "github pass" } })
	const project = server.project("lamps")
	await server.setups({ projects: { [project]: { secrets } } })
	return { server, project, session: await server.session(project) }
}
const run = (command: string) => ({ tools: [{ name: "shell", input: { command, description: "Try it" } }] })
/** It writes down that it opened a pull request, and with which token. */
const push = (server: Server) => writeFileSync(join(server.home, "bin/gh"), `#!/bin/bash\n[ "$1" = pr ] && echo "\${#GH_TOKEN}" > "$HOME/pushed"\n`, { mode: 0o755 })

test("a command that needs GitHub waits for the token, and others don't", async () => {
	const { server, session, project } = await early()
	try {
		push(server)
		// Nothing holds back what works without.
		expect((await server.shell(session, 'echo "[$GH_TOKEN]"')).output).toContain("[]")
		expect(server.seen()).toContain("token for GitHub is still on its way")
		expect(server.seen()).not.toContain(LATER)
		await server.say(session, run("gh pr create --fill"))
		await Bun.sleep(1500)
		expect(existsSync(join(server.home, "pushed"))).toBe(false)
		await server.rpc("take_github_token", { token: TOKEN })
		expect((await server.outcome(session)).output).toContain("completed")
		expect(await Bun.file(join(server.home, "pushed")).text()).toBe(`${TOKEN.length}\n`)
		expect((await server.shell(await server.session(project), "true")).output).toContain("completed")
		expect(server.seen()).not.toContain("on its way")
		expect(server.holding(TOKEN)).toEqual([])
	} finally {
		await server.stop()
	}
}, LIMIT)

test("a command with secrets waits for the agents' sign-in", async () => {
	const { server, session } = await early({ LAMP_TOKEN: "pass://work/lamp/token" })
	try {
		await server.say(session, run('echo "${#LAMP_TOKEN}" > "$HOME/ran"'))
		await Bun.sleep(1500)
		expect(existsSync(join(server.home, "ran"))).toBe(false)
		await server.rpc("take_sign_in", { token: PASS_TOKEN })
		expect((await server.outcome(session)).output).toContain("completed")
		expect(await Bun.file(join(server.home, "ran")).text()).toBe(`${SECRET.length}\n`)
	} finally {
		await server.stop()
	}
}, LIMIT)

test("the commands for a new worktree wait for the agents' sign-in too, and fail with the reason without it", async () => {
	const { server, project } = await early()
	try {
		await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" }, worktree_made: ['echo "${#LAMP_TOKEN}" > made'] } } })
		const { projectID } = (await server.call("GET", `session/${await server.session(project)}`)).data
		const make = (name: string) => server.call("POST", "worktree", { projectID, name, directory: server.home })
		await server.rpc("expect_token", { which: "pass", stands: "silent" })
		const refused = await make("dark")
		expect([refused.status >= 400, JSON.stringify(refused)]).toEqual([true, expect.stringContaining("hasn't given the agents' sign-in yet")])
		await server.rpc("expect_token", { which: "pass", stands: "comes" })
		const made = make("lit")
		await Bun.sleep(1500)
		await server.rpc("take_sign_in", { token: PASS_TOKEN })
		const { directory } = await made
		expect(readFileSync(join(directory, "made"), "utf8")).toBe(`${SECRET.length}\n`)
	} finally {
		await server.stop()
	}
}, LIMIT)

test("the server says where the agents' token is kept, as the user set it", async () => {
	const { server } = await early()
	try {
		expect(await server.rpc("token_place", {})).toEqual({ place: "pass://Agents/projectile-committing-agents/token", secrets: [] })
		await server.setups({ agents_token: "pass://Lamps/agents/token", general: { secrets: { HORN: "pass://work/horn/key" } }, projects: { "/work/a": { secrets: { LAMP: "pass://work/lamp/token", HORN: "pass://work/horn/key" } } } })
		expect(await server.rpc("token_place", {})).toEqual({ place: "pass://Lamps/agents/token", secrets: ["pass://work/horn/key", "pass://work/lamp/token"] })
	} finally {
		await server.stop()
	}
}, LIMIT)

test("the server says which tokens the team itself handed over, and not the user", async () => {
	const { server } = await early()
	try {
		const team = async () => (await server.rpc("version", {})).team
		expect(await team()).toEqual([])
		await server.rpc("take_github_token", { token: TOKEN, team: true })
		await server.rpc("take_sign_in", { token: PASS_TOKEN, team: true })
		expect((await team()).sort()).toEqual(["github", "pass"])
		await server.rpc("take_github_token", { token: TOKEN })
		expect(await team()).toEqual(["pass"])
	} finally {
		await server.stop()
	}
}, LIMIT)

test("when Proton Pass doesn't answer, only what needs a token is refused, and says why", async () => {
	const { server, session } = await early()
	try {
		push(server)
		await server.say(session, run("git add . && gh pr create --fill"))
		await server.rpc("expect_token", { which: "github", stands: "silent" })
		const { output } = await server.outcome(session)
		expect(output).toContain("Proton Pass hasn't given the token for GitHub yet")
		expect(output).toContain("without ending your task")
		expect(existsSync(join(server.home, "pushed"))).toBe(false)
		expect((await server.shell(session, "git status")).output).toContain("completed")
		// Where there is none at all, it is as it always was: the program itself says what is missing.
		await server.rpc("expect_token", { which: "github", stands: "none" })
		expect((await server.shell(session, "gh pr create")).output).toContain("completed")
		expect(server.seen()).toContain("There is no token for GitHub yet")
		// And one that is there isn't said to be gone.
		await server.rpc("take_github_token", { token: TOKEN })
		await server.rpc("expect_token", { which: "github", stands: "silent" })
		expect(await server.rpc("version", {})).toMatchObject({ github: true })
		expect((await server.shell(session, "gh pr create")).output).toContain("completed")
	} finally {
		await server.stop()
	}
}, LIMIT)

test("an MCP server whose settings name the token starts again with it, without a word to an agent", async () => {
	const server = await Server.start({ pass: false, given: { GH_TOKEN: LATER, [COMES]: "github" }, settings: { mcp: { servers: { looks: { type: "local", command: ["looks"], environment: { LAMP_GITHUB: "{env:GH_TOKEN}" } } } } } })
	try {
		writeFileSync(join(server.home, "bin/looks"), `#!/bin/bash\necho "[$LAMP_GITHUB]" >> "$HOME/looked"\nexec sleep 60\n`, { mode: 0o755 })
		await server.session(server.home)
		await server.rpc("take_github_token", { token: TOKEN })
		const looked = join(server.home, "looked")
		await until("the MCP server", () => existsSync(looked) && readFileSync(looked, "utf8").endsWith(`[${TOKEN}]\n`))
		expect(server.holding(TOKEN)).toEqual([looked])
	} finally {
		await server.stop()
	}
}, LIMIT)

test("nobody says where the tokens are without the server's password", async () => {
	const { server } = await early()
	try {
		for (const authorization of [undefined, `Basic ${btoa("opencode:guess")}`]) {
			const answer = await fetch(`${server.url}/api/rpc/projectile-committing.setups/expect_token`, { method: "POST", headers: { "content-type": "application/json", ...(authorization && { authorization }) }, body: JSON.stringify({ input: { which: "github", stands: "none" } }) })
			expect(answer.status).toBe(401)
		}
		// The call itself can't bring a token.
		await expect(server.rpc("expect_token", { which: "github", stands: "there" })).rejects.toThrow()
		// OpenCode leaves out what a call doesn't know.
		await server.rpc("expect_token", { which: "github", stands: "comes", token: TOKEN })
		expect(await server.rpc("version", {})).toMatchObject({ github: false, agents: { token: false } })
	} finally {
		await server.stop()
	}
}, LIMIT)

test("whoever waits hears each end, and never waits for good", async () => {
	const tokens = new Tokens({ [COMES]: "github" })
	expect([tokens.stands("github"), tokens.stands("pass")]).toEqual(["comes", "none"])
	expect(await tokens.settled("pass")).toBe("none")
	expect(await tokens.settled("github", undefined, 20)).toBe("comes")
	const stopped = new AbortController()
	const waits = [tokens.settled("github"), tokens.settled("github", stopped.signal)]
	stopped.abort()
	expect(await waits[1]).toBe("comes")
	tokens.set("github", "silent")
	expect([await waits[0], tokens.expected("github")]).toEqual(["silent", true])
	tokens.set("github", "there")
	tokens.set("github", "none")
	expect(tokens.stands("github")).toBe("there")
})

test("which commands sign in at GitHub", () => {
	for (const [command, needs] of [
		["git push", "needs"],
		["git -C /tmp/lamp push -u origin fix", "needs"],
		["cd lamp && git add . && git push origin HEAD", "needs"],
		["gh pr create --fill", "needs"],
		["bash -c 'gh pr view 1'", "needs"],
		["git fetch origin", "may"],
		["git clone https://github.com/own/lamps", "may"],
		["git status", undefined],
		["git commit -m 'git push and gh pr create'", undefined],
		["echo gh pr create", undefined],
		["grep -rn 'git push' .", undefined],
		["gh --version", undefined],
		["git push --help", undefined],
		["cargo test", undefined],
	] as const) expect([command, gitHubIn(command)]).toEqual([command, needs])
})

test("without a token, what stood for it in the settings is empty", () => {
	expect(inPlace({ command: ["lamp"], environment: { A: LATER, B: "lit" }, headers: { C: `Bearer ${LATER}` }, timeout: 5, on: null as null })).toEqual({ command: ["lamp"], environment: { A: "", B: "lit" }, headers: { C: "Bearer " }, timeout: 5, on: null })
})
