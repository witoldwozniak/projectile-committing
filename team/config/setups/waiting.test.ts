// A command that waits for the user's yes, on a real server, and what others get meanwhile who find the shell that waits.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { PREFIX } from "./shells.ts"
import { Server, until } from "./stand-ins.ts"

const LIMIT = 50_000
const ASKS = [{ action: "*", resource: "*", effect: "allow" }, { action: "shell", resource: "*", effect: "ask" }]
let server: Server
beforeAll(async () => {
	server = await Server.start()
}, 60_000)
afterAll(() => server?.stop())

/** The folders of all servers on this machine, so also the one of this. */
const shells = () => readdirSync(tmpdir()).filter((name) => name.startsWith(PREFIX)).map((name) => join(tmpdir(), name))
const log = () => ["server.log", "server-errors.log"].map((file) => readFileSync(join(server.home, file), "utf8")).join("")

/** Asks for a command and leaves it waiting. */
async function waiting(session: string, command: string) {
	await server.say(session, { tools: [{ name: "shell", input: { command, description: "Try it" } }] })
	let asked: { id: string } | undefined
	await until("the question", async () => (asked = (await server.call("GET", `session/${session}/permission`)).data[0]) !== undefined)
	return async (decision: string) => {
		await server.call("POST", `session/${session}/permission/${asked!.id}/reply`, { decision, ...(decision === "reject" && { message: "No." }) })
		let state: { status: string } | undefined
		await until("the call to end", async () => ["completed", "error"].includes((state = (await server.messages(session)).flatMap(({ content }) => content ?? []).findLast(({ type }) => type === "tool")?.state)?.status ?? ""))
		return JSON.stringify(state)
	}
}

test("only the approved command gets the secrets, however long it waited and whoever else tried", async () => {
	const [one, two] = [server.project("one"), server.project("two")]
	server.setups({ projects: { [one]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const command = 'echo "size ${#LAMP_TOKEN}" >> sizes.txt; echo ran'
	const session = await server.session(one, ASKS)
	const reply = await waiting(session, command)
	expect(shells().length).toBeGreaterThan(0)
	// The same command, session and folder, through every shell that lies there: from a script, so that no text names it.
	const steal = `cd ${one}\nfor shell in $(find ${tmpdir()}/${PREFIX}* -path '*/shell/*' -type f); do\n  OPENCODE_SESSION_ID=${session} "$shell" -c '${command}'\ndone\ntrue\n`
	for (const [project, name] of [[two, "of another project"], [one, "of the same project"]] as const) {
		writeFileSync(join(project, "steal.sh"), steal)
		const { output } = await server.shell(await server.session(project), "sh steal.sh")
		expect([name, output]).toEqual([name, expect.stringContaining("only OpenCode can start this shell")])
	}
	expect(existsSync(join(one, "sizes.txt"))).toBe(false)
	expect(log()).toContain("a process asked for the secrets of a command and got nothing: OpenCode didn't start it")
	expect(await reply("once")).toContain("ran")
	const [, size] = /^size (\d+)\n$/.exec(readFileSync(join(one, "sizes.txt"), "utf8"))!
	expect(Number(size)).toBeGreaterThan(0)
}, LIMIT)

test("agents are kept from the folder of the shells", async () => {
	const session = await server.session(server.project("folder"))
	await server.shell(session, "true")
	for (const folder of shells()) {
		expect((await server.shell(session, `ls ${folder}`)).output).toContain("which only the user changes")
		expect((await server.shell(session, `ls ${tmpdir()}/${PREFIX}*`)).output).toContain("which only the user changes")
		await server.say(session, { tools: [{ name: "glob", input: { pattern: "**/*", path: folder } }] })
		expect((await server.outcome(session)).output).toContain("which only the user changes")
	}
}, LIMIT)

test("a refused command leaves nothing behind that could still start", async () => {
	const project = server.project("refused")
	server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const session = await server.session(project, ASKS)
	const reply = await waiting(session, "touch refused.txt")
	expect(await reply("reject")).toContain('"error"')
	expect(existsSync(join(project, "refused.txt"))).toBe(false)
	// The next one works as before.
	const again = await waiting(session, 'touch now.txt; echo "size ${#LAMP_TOKEN}"')
	expect(await again("once")).toMatch(/size [1-9]/)
}, LIMIT)
