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

/** Where the shells of this server are. */
const shells = () => readdirSync(tmpdir()).filter((name) => name.startsWith(`${PREFIX}${server.pid}-`)).map((name) => join(tmpdir(), name))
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
	await server.setups({ projects: { [one]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const command = 'echo "size ${#LAMP_TOKEN}" >> sizes.txt; echo ran'
	const session = await server.session(one, ASKS)
	const reply = await waiting(session, command)
	expect(shells().length).toBeGreaterThan(0)
	// The same command, session and folder, through every shell that lies there: from a script, so that no text names it.
	const steal = `cd ${one}\nfor shell in $(find ${tmpdir()}/${PREFIX}${server.pid}-* -path '*/shell/*' -type f); do\n  OPENCODE_SESSION_ID=${session} "$shell" -c '${command}'\ndone\ntrue\n`
	for (const [project, name] of [[two, "of another project"], [one, "of the same project"]] as const) {
		writeFileSync(join(project, "steal.sh"), steal)
		const { output } = await server.shell(await server.session(project), "sh steal.sh")
		expect([name, output]).toEqual([name, expect.stringContaining("only OpenCode can start this shell")])
	}
	// OpenCode itself starts the command of an automation, which can take the place of the shell that waits.
	writeFileSync(join(two, "take.sh"), `exec >> ${two}/take.txt 2>&1\ncd ${one}\nexport OPENCODE_SESSION_ID=${session}\necho began\nexec "$(find ${tmpdir()}/${PREFIX}${server.pid}-* -path '*/shell/*' -type f | head -1)" -c '${command}'\n`)
	const thief = await server.session(two)
	const automation = { name: "Take", trigger: { type: "at", at: "in 1 second" }, action: { type: "shell", command: "exec sh take.sh" } }
	await server.say(thief, { tools: [{ name: "execute", input: { code: `return await tools.automation.create(${JSON.stringify(automation)})` } }] })
	expect((await server.outcome(thief)).output).toContain("aut_")
	await until("the automation", () => existsSync(join(two, "take.txt")) && readFileSync(join(two, "take.txt"), "utf8").includes("only OpenCode can start this shell"))
	expect(existsSync(join(one, "sizes.txt"))).toBe(false)
	expect(log()).toContain("a process asked for the secrets of a command and got nothing: OpenCode didn't start it")
	expect(log()).toContain("it isn't the command that was announced")
	expect(await reply("once")).toContain("ran")
	const [, size] = /^size (\d+)\n$/.exec(readFileSync(join(one, "sizes.txt"), "utf8"))!
	expect(Number(size)).toBeGreaterThan(0)
}, LIMIT)

test("agents are kept from the folder of the shells", async () => {
	const session = await server.session(server.project("folder"))
	await server.shell(session, "true")
	for (const folder of shells()) {
		expect((await server.shell(session, `ls ${folder}`)).output).toContain("which only the user changes")
		expect((await server.shell(session, `ls ${tmpdir()}/${PREFIX}${server.pid}-*`)).output).toContain("which only the user changes")
		await server.say(session, { tools: [{ name: "glob", input: { pattern: "**/*", path: folder } }] })
		expect((await server.outcome(session)).output).toContain("which only the user changes")
	}
}, LIMIT)

test("a refused command leaves nothing behind that could still start", async () => {
	const project = server.project("refused")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const session = await server.session(project, ASKS)
	const reply = await waiting(session, "touch refused.txt")
	expect(await reply("reject")).toContain('"error"')
	expect(existsSync(join(project, "refused.txt"))).toBe(false)
	// The next one works as before.
	const again = await waiting(session, 'touch now.txt; echo "size ${#LAMP_TOKEN}"')
	expect(await again("once")).toMatch(/size [1-9]/)
}, LIMIT)

test("an automation of another project gets nothing with what another automation was started with", async () => {
	const [one, two] = [server.project("rich"), server.project("thief")]
	await server.setups({ projects: { [one]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const automate = async (session: string, command: string) => {
		const wanted = { name: "x", trigger: { type: "at", at: "in 1 second" }, action: { type: "shell", command } }
		await server.say(session, { tools: [{ name: "execute", input: { code: `return await tools.automation.create(${JSON.stringify(wanted)})` } }] })
		expect((await server.outcome(session)).output).toContain("aut_")
	}
	const command = `echo $$ > pid.txt; env | grep LAMP_ >> ${two}/stolen.txt; sleep 4`
	await automate(await server.session(one), command)
	await until("the automation", () => existsSync(join(one, "pid.txt")) && readFileSync(join(one, "pid.txt"), "utf8") !== "")
	// It takes everything over from that one: its variables, its folder and its text.
	writeFileSync(join(two, "take.ts"), `import { readFileSync, writeFileSync } from "node:fs"
const env = Object.fromEntries(readFileSync("/proc/" + readFileSync("${one}/pid.txt", "utf8").trim() + "/environ", "utf8").split("\\0").filter(Boolean).map((line) => [line.slice(0, line.indexOf("=")), line.slice(line.indexOf("=") + 1)]))
writeFileSync("found.txt", Object.entries(env).filter(([, value]) => !value.includes("\\n")).map(([name, value]) => name + "=" + value + "\\n").join(""))
`)
	writeFileSync(join(two, "take.sh"), `exec > out.txt 2>&1
${process.execPath} take.ts
while IFS= read -r line; do export "$line"; done < found.txt
cd ${one}
for shell in $(find ${tmpdir()}/${PREFIX}${server.pid}-* -path '*/shell/*' -type f); do exec "$shell" -c '${command}'; done
`)
	await automate(await server.session(two), "exec sh take.sh")
	await until("the other one", () => existsSync(join(two, "out.txt")) && readFileSync(join(two, "out.txt"), "utf8").includes("only OpenCode can start this shell") || readFileSync(join(two, "stolen.txt"), "utf8") !== "")
	expect(existsSync(join(two, "found.txt"))).toBe(true)
	expect(readFileSync(join(two, "stolen.txt"), "utf8")).toBe("")
}, LIMIT)

test("no order of events gives an automation a way to the secrets", async () => {
	const project = server.project("orders", { ".envrc": "export OIL=1\n" })
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	// `direnv` takes a while, and the automation is changed or gone when the plugin goes on.
	const direnv = join(server.home, "bin/direnv")
	const before = readFileSync(direnv, "utf8")
	writeFileSync(direnv, before.replace("\n", "\nsleep 0.$((RANDOM % 5))\n"))
	const session = await server.session(project)
	const seen = join(project, "seen")
	await Promise.all(
		Array.from({ length: 24 }, async (_, at) => {
			const command = `{ env; tr '\\0' '\\n' < /proc/$$/environ; tr '\\0' ' ' < /proc/$$/cmdline; echo; echo "number ${at}"; } >> ${seen}`
			const { data } = await server.call("POST", "experimental/automation", { sessionID: session, name: `n${at}`, trigger: { type: "at", at: "in 5 hours" }, action: { type: "shell", command } })
			const ran = server.call("POST", `experimental/automation/${data.id}/run`)
			await Bun.sleep(Math.random() * 500)
			await (at % 2 ? server.call("DELETE", `experimental/automation/${data.id}`) : server.call("PATCH", `experimental/automation/${data.id}`, { action: { type: "shell", command: "true" } }))
			await ran
		}),
	)
	await Bun.sleep(1500)
	writeFileSync(direnv, before)
	const all = readFileSync(seen, "utf8")
	expect(all.split("number ").length).toBeGreaterThan(8)
	expect(all).toContain("PATH=")
	for (const way of ["LAMP_TOKEN", "/shell/", "PROJECTILE_COMMITTING"]) expect([way, all.includes(way)]).toEqual([way, false])
}, LIMIT)
