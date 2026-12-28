// What the settings deny holds from the first action on, while a session rests, and while a file can't be read.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import type { Rule } from "./denied.ts"
import { Settings, strict } from "./settings.ts"
import { Server, until } from "./stand-ins.ts"

const LIMIT = 50_000
const deny = (resource: string, action = "shell"): Rule => ({ action, resource, effect: "deny" })
const BASE = { permissions: [deny("touch general*")], agents: { build: { permissions: [deny("touch build*")] } } }
const NO = "nothing else can allow it"

let server: Server
let project: string
beforeAll(async () => {
	server = await Server.start({ settings: BASE })
	mkdirSync(join(server.home, "config/agents"))
	writeFileSync(join(server.home, "config/agents/painter.md"), `---\ndescription: Paints: all of it\npermissions:\n  - { action: shell, resource: "touch painter*", effect: deny }\n---\n\nYou paint.\n`)
	project = server.project("work")
}, 60_000)
afterAll(() => server?.stop())
const there = (name: string) => existsSync(join(project, name))

test("the denials of one agent hold for the first action after a start", async () => {
	for (const [agent, name] of [["painter", "painter"], ["build", "build"]] as const) {
		await server.restart()
		// Every session here allows everything by its own rules.
		const { output } = await server.shell(await server.session(project, undefined, agent), `touch ${name}-first`)
		expect([agent, output]).toEqual([agent, expect.stringContaining(NO)])
		expect(there(`${name}-first`)).toBe(false)
	}
}, LIMIT)

test("a denial that is added while a session rests holds when something wakes it", async () => {
	const session = await server.session(project)
	expect((await server.shell(session, "touch rested-before")).output).toContain('"exit":0')
	server.settings({ ...BASE, permissions: [...BASE.permissions, deny("touch rested*")] })
	// At once, before OpenCode has seen the change.
	expect((await server.wake(session, "touch rested-woken")).output).toContain(NO)
	// The report of a thread that began before the next change.
	const prompt = "Take your time"
	server.answers.push({ said: prompt, turns: [{ text: "I did.", wait: 1500 }] })
	server.answers.push({ said: "<background-result", turns: [{ tools: [{ name: "shell", input: { command: "touch reported", description: "Try it" } }] }, { text: "Heard the report." }] })
	await server.say(session, { tools: [{ name: "subagent", input: { agent: "general", description: "Wait", prompt } }] })
	await Bun.sleep(700)
	server.settings({ ...BASE, permissions: [...BASE.permissions, deny("touch rested*"), deny("touch reported*")] })
	await until("the report", async () => JSON.stringify(await server.messages(session)).includes("Heard the report."))
	expect(there("reported")).toBe(false)
	// And one that is added while the server is gone.
	await server.restart(() => server.settings({ ...BASE, permissions: [deny("touch restarted*")] }))
	expect((await server.wake(session, "touch restarted")).output).toContain(NO)
	expect(["rested-before", "rested-woken", "restarted"].filter(there)).toEqual(["rested-before"])
	// Taking a denial away works as well.
	server.settings(BASE)
	await until("the change", async () => (await server.wake(session, "touch restarted")).output.includes('"exit":0'))
}, LIMIT)

test("a file that can't be read keeps what it said last, also over a restart", async () => {
	const session = await server.session(project)
	expect((await server.shell(session, "touch general-1")).output).toContain(NO)
	const whole = readFileSync(join(server.home, "config/opencode.json"), "utf8")
	const wrong: Record<string, string> = { "in the middle of being saved": whole.slice(0, 40), empty: "", "no JSON": "permissions: []", "with something behind it": `${whole} x`, "of another kind": '{"permissions": "none"}' }
	for (const [how, text] of Object.entries(wrong)) {
		server.settings(text)
		for (const [when, wait] of [["at once", 0], ["when OpenCode has seen it", 900]] as const) {
			await Bun.sleep(wait)
			const { output } = await server.shell(session, "touch general-2")
			expect([how, when, output]).toEqual([how, when, expect.stringContaining(NO)])
		}
		// The user is told which file it is, on the page.
		const { problems } = await server.look(project)
		expect([how, problems]).toEqual([how, [expect.stringContaining(`${join(server.home, "config/opencode.json")} can't be read`)]])
		// What isn't denied goes on.
		expect((await server.shell(session, "touch fine")).output).toContain('"exit":0')
	}
	server.settings(whole.slice(0, 40))
	await server.restart()
	const { output } = await server.shell(await server.session(project), "touch general-3")
	expect(output).toContain("can't be read now, so what it said last holds")
	// The same for an agent in a Markdown file.
	server.settings(whole)
	const painter = join(server.home, "config/agents/painter.md")
	const text = readFileSync(painter, "utf8")
	writeFileSync(painter, text.slice(0, 60))
	await Bun.sleep(900)
	expect((await server.shell(await server.session(project), "touch painter-is-fine-here")).output).toContain('"exit":0')
	await server.say(await server.session(project, undefined, "painter"), { tools: [{ name: "shell", input: { command: "touch painter-2", description: "x" } }] })
	await Bun.sleep(1500)
	writeFileSync(painter, text)
	expect(["general-1", "general-2", "general-3", "painter-2"].filter(there)).toEqual([])
}, LIMIT)

test("with nothing to remember, only what looks is allowed until the file can be read", async () => {
	const fresh = await Server.start({ settings: {} })
	try {
		const project = fresh.project("new")
		expect((await fresh.shell(await fresh.session(project), "touch allowed")).output).toContain('"exit":0')
		// Another file than the one that is known: this one was never read.
		writeFileSync(join(fresh.home, "config/opencode.jsonc"), '{"permissions": [')
		const session = await fresh.session(project)
		expect((await fresh.shell(session, "touch blind")).output).toContain("nobody knows what it denies")
		await fresh.say(session, { tools: [{ name: "write", input: { path: "blind", content: "x" } }] })
		expect((await fresh.outcome(session)).output).toContain("nobody knows what it denies")
		expect((await fresh.shell(session, "cat README.md && git status")).output).toContain('"exit":0')
		expect(existsSync(join(project, "blind"))).toBe(false)
		rmSync(join(fresh.home, "config/opencode.jsonc"))
		expect((await fresh.shell(session, "touch blind")).output).toContain('"exit":0')
		expect((await fresh.look(project)).problems).toEqual([])
	} finally {
		await fresh.stop()
	}
}, LIMIT)

test("changing the settings or a plugin is always asked for, reading them isn't", async () => {
	const session = await server.session(project)
	for (const command of [
		"echo '{}' > ../config/opencode.json",
		"cd ../config && echo '{}' > opencode.json",
		"cp README.md ../config/agents/new.md",
		"rm -rf ../config",
		"sed -i s/deny/allow/ ../config/opencode.json",
		"sh -c 'tee ../config/opencode.json < README.md'",
		`touch ${join(import.meta.dir, "index.ts")}`,
		"touch ../config/plugins/mine.ts",
	]) {
		const { asked } = await server.shell(session, command)
		expect([command, asked]).toEqual([command, expect.stringContaining("OpenCode's settings or a plugin")])
	}
	await server.say(session, { tools: [{ name: "write", input: { path: join(server.home, "config/agents/new.md"), content: "x" } }] })
	expect((await server.outcome(session)).asked).toContain("OpenCode's settings or a plugin")
	for (const command of ["cat ../config/opencode.json", "grep -c deny ../config/opencode.json", "ls ../config/agents"]) expect([command, (await server.shell(session, command)).asks]).toEqual([command, undefined])
	expect(existsSync(join(server.home, "config/agents/new.md"))).toBe(false)
}, LIMIT)

test("the settings of a project count where the server reads them, in OpenCode's older form too", async () => {
	const home = mkdtempSync(join(tmpdir(), "settings-"))
	const inside = join(home, "work/deep")
	mkdirSync(join(home, "work/.opencode/agent"), { recursive: true })
	mkdirSync(inside)
	writeFileSync(join(home, "work/opencode.jsonc"), '{ // old\n "permission": { "bash": { "git tag *": "deny" }, "write": "deny" }, "agent": { "build": { "tools": { "webfetch": false } } }, }')
	writeFileSync(join(home, "work/.opencode/agent/x.md"), "---\npermissions:\n  - { action: read, resource: ~/private, effect: deny }\n---\nHi")
	const memory = new Map<string, unknown>()
	const store = { get: async (key: string) => memory.get(key), set: async (key: string, value: unknown) => void memory.set(key, value), remove: async (key: string) => void memory.delete(key) }
	const settings = new Settings(store, inside, { HOME: home })
	const says = async (of: Settings, agent: string, action: string, resource: string) => (await of.denied(agent, [], { action, resources: [resource] })) !== undefined
	expect([await says(settings, "build", "shell", "git tag v1"), await says(settings, "build", "edit", "a"), await says(settings, "build", "webfetch", "x"), await says(settings, "x", "webfetch", "x")]).toEqual([true, true, true, false])
	expect([await says(settings, "x", "read", join(home, "private")), await says(settings, "build", "read", join(home, "private"))]).toEqual([true, false])
	// What OpenCode knows already, it judges itself: another file may allow it again.
	expect(await settings.denied("other", [deny("git tag *"), deny("*", "edit")], { action: "shell", resources: ["git tag v1"] })).toBeUndefined()
	const without = new Settings(store, inside, { HOME: home, OPENCODE_CONFIG_PROJECT_DISABLE: "1" })
	expect(await says(without, "build", "shell", "git tag v1")).toBe(false)
	expect([settings.isOne(join(home, "work/.opencode/new")), settings.isOne(join(inside, "opencode.json")), without.isOne(join(inside, "opencode.json")), settings.isOne(join(inside, "a"))]).toEqual([true, true, false, false])
	rmSync(home, { recursive: true })
})

test("settings are read as strictly as OpenCode reads them", () => {
	const reads = (text: string) => {
		try {
			return JSON.parse(strict(text))
		} catch {
			return "refused"
		}
	}
	for (const text of ['{"a": 1}', '{"a": 1,}', '{ // x\n "a": 1 }', '{"a": 1} // x', '/* , } */ {"a": 1 /* " */ , }', '\uFEFF{"a": 1}']) expect([text, reads(text)]).toEqual([text, { a: 1 }])
	expect(reads('{"a": "// no, } comment", "b": ["\\\\",]}')).toEqual({ a: "// no, } comment", b: ["\\"] })
	for (const text of ["", " ", '{"a": 1', '{"a": 1} x', '{"a": 1}{}', "{a: 1}", "{'a': 1}", '{"a": 1,,}', '{"a" 1}', '{"a": 1 "b": 2}', '{"a": 1 /* x']) expect([text, reads(text)]).toEqual([text, "refused"])
})

test("whoever connects can tell that the plugin is there", async () => {
	await server.look(project)
	const { output } = await server.call("POST", `rpc/projectile-committing.setups/version?location%5Bdirectory%5D=${encodeURIComponent(project)}`, { input: {} })
	expect(output).toEqual(JSON.parse(readFileSync(join(import.meta.dir, "../../../format/setups/version.json"), "utf8")).response.output)
}, LIMIT)
