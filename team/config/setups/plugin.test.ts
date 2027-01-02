// What the plugin does when something in it goes wrong, which a real server can't be brought to do. It runs with a
// stand-in for OpenCode's side of it.

import { afterAll, beforeAll, expect, mock, test } from "bun:test"
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { standIns } from "../../sign-ins.ts"
import { Direnv } from "./direnv.ts"
import * as judging from "./judge.ts"
import { withFloor } from "./floor.ts"
import { patience } from "./patience.ts"
import { dataFolder } from "./setup.ts"
import { Settings } from "./settings.ts"

const { judge } = judging
mock.module("./judge.ts", () => ({
	...judging,
	judge: (question: judging.Question) => {
		if (question.whole?.includes("break-the-judge")) throw new Error("a defect")
		return judge(question)
	},
}))
const { default: plugin } = await import("./index.ts")

let home: string
const path = process.env.PATH
beforeAll(() => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-plugin-")))
	// The plugin runs in this process, and asks each tool whether it is signed in.
	standIns(join(home, "stand-ins"))
	process.env.PATH = `${join(home, "stand-ins")}:${path}`
})
afterAll(() => {
	process.env.PATH = path
	rmSync(home, { recursive: true, force: true })
})

/** Starts the plugin, with `broken` as a part of OpenCode that fails. */
async function started(broken?: string, waits?: Promise<void>) {
	const hooks = new Map<string, (event: any) => unknown>()
	const methods: Record<string, (input: unknown, context: unknown) => Promise<unknown>> = {}
	const order: string[] = []
	const breaks: { part?: string; waits?: Promise<void> } = { part: broken, waits }
	const agents = [{ id: "build", permissions: [{ action: "*", resource: "*", effect: "allow" }] }]
	/** What is registered now. */
	const there: string[] = []
	const registered = (name: string) => {
		there.push(name)
		return { dispose: async () => void there.splice(there.indexOf(name), 1) }
	}
	const kept = new Map<string, unknown>()
	const fails = (part: string) => {
		order.push(part)
		if (part === breaks.part) throw new Error(`${part} is broken`)
	}
	/** All that are there run, one after the other. */
	const add = (name: string, run: (event: any) => unknown) => {
		const before = hooks.get(name)
		hooks.set(name, before ? async (event) => (await before(event), run(event)) : run)
	}
	const domain = (name: string) => ({
		hook: async (event: string, run: (event: any) => unknown) => (fails(`${name}.${event}`), add(`${name}.${event}`, run), registered(`${name}.${event}`)),
		transform: async () => (fails(`${name}.transform`), await breaks.waits, registered(`${name}.transform`)),
		reload: async () => {},
		list: async () => ({ data: agents }),
	})
	const context = {
		location: { directory: home, project: { id: "one", canonical: home } },
		storage: { scan: async () => ({ entries: [] }), get: async (key: string) => (fails("storage"), kept.get(key)), set: async (key: string, value: unknown) => (fails("storage"), void kept.set(key, value)), remove: async () => {} },
		...Object.fromEntries(["tool", "permission", "shell", "command", "worktree", "mcp", "skill"].map((name) => [name, domain(name)])),
		agent: {
			list: async () => (fails("agent.list"), { data: agents }),
			transform: async (change: (editor: object) => void) => {
				fails("agent.transform")
				change({ list: () => agents, update: (id: string, by: (agent: object) => void) => by(agents.find((one) => one.id === id)!) })
			},
		},
		session: { ...domain("session"), get: async () => ({ agent: "build" }) },
		experimental: { automation: { list: async () => (fails("automation.list"), []) } },
		event: { subscribe: async function* () {} },
		plugin: { list: async () => ({ data: [] }) },
		rpc: { register: async (_: unknown, given: typeof methods) => (fails("rpc"), Object.assign(methods, given)) },
	}
	const stop = (await plugin.setup(context as any)) as () => void
	/** What a tool meets before it runs, as OpenCode does it: a hook that comes only then isn't asked any more. */
	const begin = async (tool: string, input: object, id = "call"): Promise<unknown> => hooks.get("tool.execute.before")?.({ id, sessionID: "ses_one", agent: "build", tool, input })
	const decide = async (command: string) => {
		const call = { id: `call-${command}` }
		// A tool that is stopped here never gets to ask.
		await Promise.resolve(begin("shell", { command }, call.id)).catch(() => {})
		const event = { action: "shell", resources: [command], sessionID: "ses_one", source: { id: call.id }, effect: "allow", message: "" }
		await hooks.get("permission.evaluate")!(event)
		return event
	}
	const look = () => methods.look!({}, { error: (_: string, message: string) => new Error(message) })
	return { agents, stop, begin, decide, look, order, breaks, there, hooks }
}

test("what decides is there before all else", async () => {
	const { stop, decide, order } = await started()
	expect(order.slice(0, 2)).toEqual(["permission.evaluate", "tool.execute.before"])
	expect((await decide("ls")).effect).toBe("allow")
	stop()
})

test("a plugin that doesn't start allows nothing, and says why", async () => {
	writeFileSync(join(home, "opencode.json"), "{}")
	for (const broken of ["storage", "tool.execute.before", "command.transform", "worktree.transform", "session.prompt", "tool.transform"]) {
		const { stop, decide, look } = await started(broken)
		expect([broken, await decide("ls")]).toEqual([broken, expect.objectContaining({ effect: "deny", message: expect.stringContaining(`didn't start (${broken} is broken)`) })])
		await expect(look()).rejects.toThrow(`${broken} is broken`)
		stop()
	}
})

test("until the plugin has started, no tool runs, whether it asks for something or not", async () => {
	for (const broken of ["storage", "tool.execute.after", "command.transform", "session.prompt", "tool.transform"]) {
		const { stop, begin, breaks } = await started(broken)
		for (const [tool, input] of [["opencode_session_prompt", { sessionID: "ses_other", prompt: "x" }], ["canvas_show", { file: "a.md" }], ["read", { path: "a.md" }], ["shell", { command: "ls" }]] as const) {
			const why = await Promise.resolve(begin(tool, input)).then(() => "it ran", (problem: Error) => problem.message)
			expect([broken, tool, why]).toEqual([broken, tool, expect.stringMatching(new RegExp(`nothing is allowed: .*${broken} is broken.*Tell the user`))])
		}
		breaks.part = undefined
		stop()
	}
	const { stop, begin } = await started()
	expect(await begin("canvas_show", { file: "a.md" })).toBeUndefined()
	stop()
})

test("a call that waited for the start meets what the start brought", async () => {
	const { stop, begin, breaks } = await started("tool.transform")
	breaks.part = undefined
	await Bun.sleep(3100)
	// This one starts it again, and the stand-in knows no thread that it may reach.
	const why = await Promise.resolve(begin("opencode_session_prompt", { sessionID: "ses_other", prompt: "x" })).then(() => "it ran", (problem: Error) => problem.message)
	expect(why).toContain("What that thread may do can't be told")
	stop()
}, 15_000)

test("what keeps the rule from outside in place is said, and the next call takes it away", async () => {
	const before = process.env.OPENCODE_CONFIG_CONTENT
	process.env.OPENCODE_CONFIG_CONTENT = withFloor()
	try {
		for (const broken of ["agent.list", "agent.transform"]) {
			const { stop, agents, begin, look, breaks } = await started(broken)
			// It comes late, when nobody waits for it any more.
			agents[0]!.permissions.push(JSON.parse(withFloor()).permissions[0])
			await Bun.sleep(20)
			const call = () => Promise.resolve(begin("canvas_show", { file: "a.md" })).then(() => "it ran", (problem: Error) => problem.message)
			expect([broken, await call()]).toEqual([broken, expect.stringMatching(new RegExp(`nothing is allowed: .*${broken} is broken.*Tell the user`))])
			expect([broken, ((await look()) as { problems: string[] }).problems[0]]).toEqual([broken, expect.stringContaining(`${broken} is broken`)])
			breaks.part = undefined
			expect([broken, await call(), agents[0]!.permissions.length]).toEqual([broken, "it ran", 1])
			stop()
		}
	} finally {
		if (before === undefined) delete process.env.OPENCODE_CONFIG_CONTENT
		else process.env.OPENCODE_CONFIG_CONTENT = before
	}
}, 15_000)

test("while a start is tried again, no other one begins", async () => {
	const { order: usual, stop: end } = await started()
	const { stop, begin, breaks, order } = await started("command.transform")
	const go = Promise.withResolvers<void>()
	Object.assign(breaks, { part: undefined, waits: go.promise })
	await Bun.sleep(3100)
	const first = begin("canvas_show", { file: "a.md" })
	await Bun.sleep(3100)
	const second = begin("canvas_show", { file: "a.md" })
	await Bun.sleep(20)
	go.resolve()
	await Promise.all([first, second])
	const starts = (parts: string[]) => parts.filter((part) => part === "command.transform").length
	expect([starts(order), starts(usual)]).toEqual([2, 1])
	stop()
	end()
}, 15_000)

test("a start that never ends counts as failed, and the next one leaves nothing of it", async () => {
	const { there: usual, stop: end } = await started()
	const before = patience.start_ms
	patience.start_ms = 50
	const hangs = Promise.withResolvers<void>()
	try {
		const { stop, begin, breaks, there } = await started(undefined, hangs.promise)
		expect(await begin("canvas_show", { file: "a.md" })!.then(() => "it ran", (problem: Error) => problem.message)).toContain("it took longer than 0.05 seconds")
		breaks.waits = undefined
		patience.start_ms = before
		await Bun.sleep(3100)
		expect(await begin("canvas_show", { file: "a.md" })).toBeUndefined()
		hangs.resolve()
		await Bun.sleep(20)
		expect(there.toSorted()).toEqual(usual.toSorted())
		stop()
	} finally {
		patience.start_ms = before
		end()
	}
}, 15_000)

test("a start that failed is tried again once its cause is gone, and leaves nothing twice", async () => {
	const { there: usual, stop: end } = await started()
	const { stop, decide, breaks, there } = await started("tool.transform")
	breaks.part = undefined
	// Not at once, or every call would start it.
	expect(await decide("ls")).toMatchObject({ effect: "deny", message: expect.stringContaining("The next call tries again by itself") })
	await Bun.sleep(3100)
	expect((await decide("ls")).effect).toBe("allow")
	expect(there.toSorted()).toEqual(usual.toSorted())
	stop()
	end()
}, 15_000)

test("a judge that fails leads to a question", async () => {
	const { stop, decide } = await started()
	expect(await decide("echo break-the-judge")).toMatchObject({ effect: "ask", message: expect.stringContaining("can't be told: Error: a defect") })
	expect((await decide("echo fine")).effect).toBe("allow")
	stop()
})

test("a changed .envrc keeps nothing of the one before", async () => {
	const project = join(home, "envrc")
	const programs = join(home, "bin")
	for (const folder of [project, programs]) mkdirSync(folder)
	// Like `direnv`, it says only what is different from what is set already.
	writeFileSync(join(programs, "direnv"), `#!/bin/bash\necho "{$(while IFS== read -r name value; do [ "\${!name}" = "$value" ] || printf '%s"%s":"%s"' "$comma" "$name" "$value"; [ "\${!name}" = "$value" ] || comma=,; done < .envrc)}"\n`)
	chmodSync(join(programs, "direnv"), 0o755)
	const direnv = new Direnv(() => true)
	const read = async (text: string) => {
		writeFileSync(join(project, ".envrc"), text)
		const found = await direnv.read(project, { PATH: `${programs}:${process.env.PATH}` })
		return found.state === "loaded" && found.variables
	}
	expect(await read("LAMP=on\nOIL=full\n")).toEqual({ LAMP: "on", OIL: "full" })
	expect(await read("LAMP=on\nOIL=full\n")).toEqual({ LAMP: "on", OIL: "full" })
	expect(await read("LAMP=off\n")).toEqual({ LAMP: "off" })
})

test("an .envrc counts as allowed where the user allows it, also in the team's server", async () => {
	const project = join(home, "allowed")
	const programs = join(home, "asked")
	for (const folder of [project, programs]) mkdirSync(folder)
	writeFileSync(join(project, ".envrc"), "")
	writeFileSync(join(programs, "direnv"), `#!/bin/bash\necho "{\\"PLACE\\":\\"\${XDG_DATA_HOME:-the usual one}\\"}"\n`)
	chmodSync(join(programs, "direnv"), 0o755)
	const place = async (data: string) => {
		const found = await new Direnv(() => true).read(project, { PATH: `${programs}:${process.env.PATH}`, XDG_DATA_HOME: data })
		return found.state === "loaded" && found.variables.PLACE
	}
	expect(await place(join(dataFolder(), "data"))).toBe("the usual one")
	expect(await place("/elsewhere")).toBe("/elsewhere")
})

test("what a file of the settings said isn't forgotten while it can't be read", async () => {
	const folder = join(home, "settings")
	mkdirSync(folder)
	const file = join(folder, "opencode.json")
	const kept = new Map<string, unknown>()
	const memory = { get: async (key: string) => kept.get(key), set: async (key: string, value: unknown) => void kept.set(key, value), remove: async (key: string) => void kept.delete(key) }
	const fresh = () => new Settings(memory, folder, { HOME: home, OPENCODE_CONFIG_DIR: folder, OPENCODE_CONFIG_PROJECT_DISABLE: "1" })
	const denied = async (settings: Settings) => settings.denied("build", [], { action: "shell", resources: ["gh pr merge 7"] }, "gh pr merge 7")
	writeFileSync(file, JSON.stringify({ permissions: [{ action: "shell", resource: "gh pr merge *", effect: "deny" }] }))
	const first = fresh()
	await first.remember()
	for (const text of ["", '{ "permissions": [', "[]"]) {
		writeFileSync(file, text)
		for (const settings of [first, fresh()]) {
			await settings.remember()
			await settings.remember()
			expect([text, await denied(settings)]).toEqual([text, expect.stringContaining("can't be read now, so what it said last holds")])
		}
	}
	// Once it can be read again, that counts.
	writeFileSync(file, "{}")
	await first.remember()
	expect(await denied(fresh())).toBeUndefined()
})

test("two agents that start the same command each get their own shell, whichever OpenCode prepares first", async () => {
	const { stop, hooks, breaks } = await started()
	const command = 'echo "here $OPENCODE_SESSION_ID"'
	const call = (id: string, sessionID: string) => ({ id, sessionID, tool: "shell", input: { command } })
	const [one, two] = [call("call_0", "ses_one"), call("call_0", "ses_two")]
	for (const each of [one, two]) await hooks.get("tool.execute.before")!(each)
	/** OpenCode doesn't say for which session it makes a shell. */
	const prepared = async () => {
		const event = { command, cwd: home, shell: "/bin/bash", timeout: 0, env: { PATH: process.env.PATH, HOME: home } as Record<string, string | undefined> }
		await hooks.get("shell.create.before")!(event)
		return event
	}
	const run = async ({ shell, env }: Awaited<ReturnType<typeof prepared>>, session: string) => {
		const child = Bun.spawn([shell, "-c", command], { cwd: home, env: { ...env, OPENCODE_SESSION_ID: session }, stdout: "pipe", stderr: "pipe" })
		return (await new Response(child.stdout).text()) + (await new Response(child.stderr).text())
	}
	const [first, second] = [await prepared(), await prepared()]
	expect(await run(first, "ses_two")).toBe("here ses_two\n")
	// The end of one, also a refused one, takes nothing from the other.
	await hooks.get("tool.execute.after")!({ ...two, status: "error", error: { message: "No." } })
	expect(await run(second, "ses_one")).toBe("here ses_one\n")
	await hooks.get("tool.execute.after")!({ ...one, status: "error", error: { message: "No." } })
	// A shell that couldn't be started is named in the error, and is worth nothing from then on. The other one still is.
	for (const each of [one, two]) await hooks.get("tool.execute.before")!(each)
	const [named, waits] = [await prepared(), await prepared()]
	await hooks.get("tool.execute.after")!({ ...one, status: "error", error: { message: `failed to spawn ${named.shell}` } })
	expect(await run(named, "ses_one")).toContain("only OpenCode can start this shell")
	expect(await run(waits, "ses_two")).toBe("here ses_two\n")
	await hooks.get("tool.execute.after")!({ ...two, status: "error", error: { message: "No." } })
	// One that ended well may still start its command in the background, also when the last one was refused.
	for (const each of [one, two]) await hooks.get("tool.execute.before")!(each)
	const background = await prepared()
	await hooks.get("tool.execute.after")!({ ...one, status: "completed", result: {} })
	await hooks.get("tool.execute.after")!({ ...two, status: "error", error: { message: "No." } })
	expect(await run(background, "ses_one")).toBe("here ses_one\n")
	// Once all of them ended, nothing of them can start any more.
	for (const each of [one, two]) await hooks.get("tool.execute.before")!(each)
	const late = await prepared()
	for (const each of [one, two]) await hooks.get("tool.execute.after")!({ ...each, status: "error", error: { message: "No." } })
	expect(await run(late, "ses_one")).toContain("only OpenCode can start this shell")
	// When nobody knows whether an automation asks, nothing starts.
	breaks.part = "automation.list"
	await expect(prepared()).rejects.toThrow("It can't be told whether this is an automation")
	stop()
}, 15_000)
