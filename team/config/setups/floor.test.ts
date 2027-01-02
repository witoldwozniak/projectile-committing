import { afterAll, beforeAll, expect, setDefaultTimeout, test } from "bun:test"
import { readFileSync, renameSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import type { Rule } from "./denied.ts"
import { isFloor, withFloor } from "./floor.ts"
import { Server } from "./stand-ins.ts"

setDefaultTimeout(60_000)
let server: Server
const agents = async (folder: string): Promise<{ id: string; permissions: Rule[] }[]> => (await server.call("GET", `agent?location%5Bdirectory%5D=${encodeURIComponent(folder)}`)).data ?? []
/** With what the agent may do by itself, and no rules of the conversation. */
const runs = async (folder: string, agent: string, how = "") => JSON.stringify(await server.shell(await server.session(folder, [], agent), `echo it-ran${how}`)).includes(`it-ran${how}\\\\n`)

beforeAll(async () => {
	server = await Server.start()
	server.settings({ agents: { builder: { description: "Builds", mode: "primary", permissions: [{ action: "shell", resource: "gh release *", effect: "deny" }] }, looker: { description: "Looks", mode: "primary", permissions: [{ action: "shell", resource: "echo it-ran-allowed", effect: "allow" }] } } })
	await server.restart()
})
afterAll(() => server.stop())

test("the settings that a test gives are kept, and the rule comes behind them", () => {
	const ask = { action: "shell", resource: "gh pr create *", effect: "ask" }
	const { model, permissions } = JSON.parse(withFloor(JSON.stringify({ model: "a/b", permissions: [ask] })))
	expect([model, permissions[0], permissions.length, isFloor(permissions[1])]).toEqual(["a/b", ask, 2, true])
	expect(JSON.parse(withFloor()).permissions.map(isFloor)).toEqual([true])
})

test("nobody meets the rule while the plugin runs, also not in the first moment of a project", async () => {
	for (let nth = 0; nth < 8; nth++) {
		const folder = server.project(`early-${nth}`)
		const seen = async () => {
			for (let there = 0; there < 30; ) {
				const all = await agents(folder)
				if (all.length > 0) there++
				expect(all.filter(({ permissions }) => permissions.some(isFloor)).map(({ id }) => id)).toEqual([])
			}
		}
		await Promise.all([seen(), seen(), seen()])
	}
	for (const agent of ["build", "builder"]) expect(await runs(server.project(`first-${agent}`), agent)).toBe(true)
})

test("without this folder OpenCode's own agents may do nothing, in no project", async () => {
	const open = server.project("open")
	expect(await runs(open, "build")).toBe(true)
	renameSync(join(server.home, "config"), join(server.home, "taken"))
	try {
		await Bun.sleep(3000)
		expect(await runs(open, "build")).toBe(false)
		expect(await runs(server.project("later"), "build")).toBe(false)
	} finally {
		renameSync(join(server.home, "taken"), join(server.home, "config"))
	}
})

test("a plugin that breaks while it runs goes on judging where it ran, and elsewhere only an agent's own rules allow something", async () => {
	const plugin = join(server.home, "config/plugins/setups.ts")
	const whole = readFileSync(plugin, "utf8")
	const open = server.project("open-when-it-broke")
	expect(await runs(open, "build")).toBe(true)
	writeFileSync(plugin, "export default {")
	try {
		await Bun.sleep(3000)
		expect(await runs(open, "build")).toBe(true)
		// Only the plugin sees the command that this one runs.
		const inside = JSON.stringify(await server.shell(await server.session(open, [], "builder"), "env gh release list"))
		expect(inside).toContain("nothing else can allow it")
		const later = server.project("opened-after-it-broke")
		expect([await runs(later, "looker", "-allowed"), await runs(later, "looker")]).toEqual([true, false])
	} finally {
		writeFileSync(plugin, whole)
	}
})

test("nor when the plugin doesn't load", async () => {
	const plugin = join(server.home, "config/plugins/setups.ts")
	writeFileSync(plugin, "export default {")
	await Bun.sleep(3000)
	expect(await runs(server.project("broken"), "build")).toBe(false)
})

test("nor when its start fails halfway, however late", async () => {
	// What it registers right after it began to take the rule away.
	for (const wait of [0, 1500]) {
		writeFileSync(join(server.home, "config/plugins/setups.ts"), `import plugin from ${JSON.stringify(join(import.meta.dir, "index.ts"))}
		const fails = { register: async () => { await Bun.sleep(${wait}); throw new Error("it fails") } }
		export default { ...plugin, setup: (ctx) => plugin.setup(new Proxy(ctx, { get: (all, name) => (name === "rpc" ? fails : all[name]) })) }\n`)
		await Bun.sleep(3000)
		const folder = server.project(`halfway-${wait}`)
		expect(await runs(folder, "build")).toBe(false)
		const plugins: { id: string; state: { error?: string } }[] = (await server.call("GET", `plugin?location%5Bdirectory%5D=${encodeURIComponent(folder)}`)).data
		expect(plugins.find(({ state }) => state.error?.includes("it fails"))).toBeDefined()
	}
})

test("nor when the plugin runs, and judging fails later", async () => {
	writeFileSync(join(server.home, "config/plugins/setups.ts"), `import plugin from ${JSON.stringify(join(import.meta.dir, "index.ts"))}
	const hook = (all) => (name, judges) => all.hook(name, name === "evaluate" ? (event) => { if (event.resources.some((resource) => resource.includes("-late"))) throw new Error("it fails late"); return judges(event) } : judges)
	const permission = (all) => new Proxy(all, { get: (all, name) => (name === "hook" ? hook(all) : all[name]) })
	export default { ...plugin, setup: (ctx) => plugin.setup(new Proxy(ctx, { get: (all, name) => (name === "permission" ? permission(all.permission) : all[name]) })) }\n`)
	await Bun.sleep(3000)
	const folder = server.project("late")
	expect([await runs(folder, "build"), await runs(folder, "build", "-late"), await runs(folder, "build")]).toEqual([true, false, true])
})
