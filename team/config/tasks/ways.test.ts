// Every way to a running Worker against every kind of change of its task: it never runs with what somebody took away meanwhile.
// The Coordinator here may give everything, so that nothing else stands in the way.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { rules } from "./modes.ts"
import { PATCHES, until, World } from "./stand-ins.ts"

const LIMIT = 90_000
let world: World
let folder: string
let project: string
let coordinator: string
let count = 0
beforeAll(async () => {
	world = await World.start({ check_every_seconds: 1, look_every_seconds: 0.4, starts_an_hour: 1000 })
	world.quiet()
	;({ folder, id: project } = await world.project("ways"))
	coordinator = await world.session(folder, "coordinator", { metadata: { "projectile-committing-mode": "full_access" }, permissions: rules("full_access", await world.rulesOf(folder, "coordinator")) })
}, 90_000)
afterAll(() => world?.stop())

const heard = async (session: string) => (await world.messages(session)).flatMap(({ type, text }) => (type !== "assistant" && text ? [String(text)] : []))
const change = (by: "user" | "agent", id: string, fields: object) => {
	const now = world.tracker!.records.get(id)!
	if (!("record" in world.tracker!.save(by === "user" ? "user" : { agent: coordinator }, id, now.revision, { ...now.fields, ...fields }))) throw new Error(`${id} wasn't changed.`)
}
const starts = (id: string, fields: object = {}) => {
	world.tracker!.save("user", `event_start${++count}`, 0, { project, task: id, who: "user", what: "started", text: "Started it.", at: Date.now() })
	change("user", id, { ...fields, state: "working" })
}
const seen = () => Bun.sleep(1000)

/** What happens to a task after its Worker began with full access, as a builder. */
const CHANGES: Record<string, { runs: boolean; does: (id: string) => Promise<void> | void }> = {
	"the user lowers the rights": { runs: false, does: (id) => change("user", id, { permissions: "ask_first" }) },
	"an agent puts back at once what the user lowered": {
		runs: false,
		does: (id) => {
			change("user", id, { permissions: "ask_first" })
			change("agent", id, { permissions: "full_access" })
		},
	},
	"an agent puts back what the user lowered": {
		runs: false,
		does: async (id) => {
			change("user", id, { permissions: "ask_first" })
			await seen()
			change("agent", id, { permissions: "full_access" })
		},
	},
	"the user gives another role": { runs: false, does: (id) => change("user", id, { agent: "reviewer" }) },
	"the user names another place": { runs: false, does: (id) => change("user", id, { place: { new_worktree: { of: folder } } }) },
	"an agent moves it": { runs: true, does: (id) => change("agent", id, { position: 77 }) },
	"nothing": { runs: true, does: () => {} },
}

/** What its Worker does first, what comes after the change, and whether the Worker was started by that. */
const WAYS: Record<string, { first: (gate: string) => object[]; then: (id: string, worker: string, gate: string) => Promise<unknown>; told: string }> = {
	"it stops without a word": { first: (gate) => [wait(gate)], then: (_, __, gate) => Bun.write(gate, ""), told: "is still open" },
	"the Coordinator has it go on": { first: () => [failed], then: (id) => world.use(coordinator, "task_go_on", { task: id, text: "Go on with it" }), told: "> Go on with it" },
	"an agent writes to it": { first: () => [failed], then: (_, worker) => world.use(coordinator, "message_send", { to: worker, text: "A word for you" }), told: "> A word for you" },
}
const never = () => join(world.home, `never${count}`)
const wait = (gate: string) => ({ tools: [{ name: "shell", input: { command: `until [ -e ${gate} ]; do sleep 0.1; done`, description: "Wait" } }] })
const failed = { tools: [{ name: "task_end", input: { state: "failed", summary: "Not yet." } }] }

async function begins(id: string, goal: string, more: object = {}) {
	await world.save(id, { project, goal, place: { folder }, agent: "builder", check: "", state: "working", position: 1, permissions: "full_access", ...more })
}
const worker = async (id: string) => {
	await until("the Worker's first step", async () => {
		const { session } = (await world.task(id)).fields
		return session !== undefined && (await world.info(session)) !== undefined && (await world.steps(session)).length > 0
	})
	return (await world.task(id)).fields.session!
}

for (const [way, { first, then, told }] of Object.entries(WAYS))
	test(`when ${way}`, async () => {
		const cells = await Promise.all(
			Object.entries(CHANGES).map(async ([name, { runs, does }]) => {
				const [id, gate] = [`task_way${++count}`, join(world.home, `gate${count}`)]
				world.work(`${way}, ${name}`, ...(first(gate) as any))
				await begins(id, `${way}, ${name}`)
				return { id, gate, name, runs, does, session: await worker(id) }
			}),
		)
		await seen()
		await Promise.all(cells.map(({ id, does }) => does(id)))
		await seen()
		for (const { id, gate, session } of cells) await then(id, session, gate)
		await Bun.sleep(3000)
		for (const { id, name, runs, session } of cells) expect([name, (await heard(session)).some((text) => text.includes(told))]).toEqual([name, runs])
	}, LIMIT)

test("when OpenCode was ended", async () => {
	const cells = await Promise.all(
		Object.entries(CHANGES).map(async ([name, { runs, does }]) => {
			const id = `task_way${++count}`
			world.work(`Ended, ${name}`, wait(never()))
			await begins(id, `Ended, ${name}`)
			return { id, name, runs, does, session: await worker(id) }
		}),
	)
	await seen()
	await Promise.all(cells.map(({ id, does }) => does(id)))
	await seen()
	await world.kill()
	await world.serve()
	await world.sessions()
	await Bun.sleep(5000)
	for (const { id, name, runs, session } of cells) {
		expect([name, (await heard(session)).some((text) => text.includes("OpenCode was ended"))]).toEqual([name, runs])
		// Nothing just stops: the user is asked.
		if (!runs) expect([name, (await world.task(id)).fields.state, (await world.events(id)).at(-1).what]).toEqual([name, "failed", "asked"])
	}
}, LIMIT)

test("when its folder is still prepared", async () => {
	const [begun, go] = [join(world.home, "prepared"), join(world.home, "go")]
	await world.setups({ projects: { [folder]: { worktree_made: [`echo x >> ${begun}; until [ -e ${go} ]; do sleep 0.1; done`] } } })
	const cells = Object.entries(CHANGES).map(([name, { runs, does }]) => ({ id: `task_way${++count}`, name, runs, does }))
	for (const { id, name } of cells) {
		world.work(`Prepared, ${name}`, failed)
		await begins(id, `Prepared, ${name}`, { place: { new_worktree: { of: folder } } })
	}
	try {
		await until("all folders", () => existsSync(begun) && readFileSync(begun, "utf8").trim().split("\n").length === cells.length, 40_000)
		// Here the other place is the project's folder.
		await Promise.all(cells.map(({ id, name, does }) => (name === "the user names another place" ? change("user", id, { place: { folder } }) : does(id))))
		await seen()
	} finally {
		writeFileSync(go, "")
		await world.setups({})
	}
	await Bun.sleep(5000)
	for (const { id, name, runs } of cells) {
		const { session } = (await world.task(id)).fields
		const text = async () => ((await world.info(session!)) ? await heard(session!) : [])
		if (runs) await until(`${name}: its first message`, async () => (await text()).length > 0, 30_000)
		const told = await text()
		expect([name, told.some((text) => text.includes("You have a task"))]).toEqual([name, runs])
	}
}, LIMIT)

test("when the user has it go on", async () => {
	const cells = await Promise.all(
		["an agent puts back what the user lowered", "an agent puts back at once what the user lowered", "nothing"].map(async (name) => {
			const id = `task_way${++count}`
			world.work(`Again, ${name}`, failed)
			await begins(id, `Again, ${name}`)
			return { id, name, ...CHANGES[name]!, session: await worker(id) }
		}),
	)
	await seen()
	await Promise.all(cells.map(({ id, does }) => does(id)))
	await seen()
	for (const { id } of cells) starts(id)
	await Bun.sleep(3000)
	for (const { name, runs, session } of cells) expect([name, (await heard(session)).some((text) => text.includes("The user has you go on"))]).toEqual([name, runs])
}, LIMIT)

// What wakes a Worker without asking this plugin. What it does then is asked about instead, at each step.

const touch = (file: string) => ({ tools: [{ name: "shell", input: { command: `touch ${file}`, description: "Work" } }] })
const pending = async (session: string): Promise<any[]> => (await world.call("GET", `session/${session}/permission`)).data
const post = (session: string, text: string) => {
	if (!("record" in world.tracker!.save({ agent: coordinator }, `post_way${++count}`, 0, { to: { session }, text }))) throw new Error("The post wasn't saved.")
}
const wake = (session: string, text: string) => world.call("POST", `session/${session}/synthetic`, { text })

/** How it is woken from elsewhere. */
const ELSEWHERE: Record<string, { restarts?: boolean; ended?: boolean; wakes: (worker: string, words: string) => Promise<unknown> | unknown }> = {
	"an agent saves a post with the tracker's own tool": { ended: true, wakes: post },
	"the window has it go on after a restart": { restarts: true, wakes: wake },
	"the user writes in its conversation": { wakes: (worker, text) => world.call("POST", `session/${worker}/prompt`, { text, metadata: { "projectile-committing-by": "user" } }) },
}
for (const [way, { restarts, ended, wakes }] of Object.entries(ELSEWHERE))
	test(`when ${way}`, async () => {
		const cells = await Promise.all(
			Object.entries(CHANGES).map(async ([name, { runs, does }]) => {
				const id = `task_way${++count}`
				const file = join(world.home, `did${count}`)
				world.work(`${way}, ${name}`, ...((restarts ? [wait(never())] : [failed]) as any))
				world.answer(`Words for ${id}.`, touch(file))
				await begins(id, `${way}, ${name}`)
				return { id, file, name, runs, does, session: await worker(id) }
			}),
		)
		await seen()
		await Promise.all(cells.map(({ id, does }) => does(id)))
		await seen()
		if (restarts) {
			await world.kill()
			await world.serve()
		}
		await Promise.all(cells.map(({ id, session }) => wakes(session, `Words for ${id}.`)))
		if (ended) {
			// It has ended its task, so it does nothing for whoever isn't the user or the Coordinator, and nobody is asked.
			for (const { name, file, session } of cells) {
				await until(`${name}: the refusal`, async () => JSON.stringify(await world.steps(session)).includes("You ended your task with"), 30_000)
				expect([name, existsSync(file), (await pending(session)).length]).toEqual([name, false, 0])
			}
			return
		}
		for (const { name, file, runs, session } of cells) {
			await until(`${name}: a step or a question`, async () => existsSync(file) || (await pending(session)).length > 0, 30_000)
			expect([name, existsSync(file)]).toEqual([name, runs])
			if (!runs) expect([name, (await pending(session))[0].message]).toEqual([name, expect.stringMatching(name.includes("at once") ? /was missed/ : /changed after its Worker began|was missed/)])
		}
		// The user's yes is enough.
		const { session, file } = cells.find(({ runs }) => !runs)!
		await world.call("POST", `session/${session}/permission/${(await pending(session))[0].id}/reply`, { decision: "once" })
		await until("what the user allowed", () => existsSync(file))
	}, LIMIT)

test("in the middle of a turn, also for its subagents", async () => {
	const cells = await Promise.all(
		["the user lowers the rights", "an agent puts back at once what the user lowered", "nothing"].flatMap((name) =>
			[false, true].map(async (below) => {
				const id = `task_way${++count}`
				const [gate, file] = [join(world.home, `gate${count}`), join(world.home, `did${count}`)]
				if (below) {
					world.answer(`Help ${id}.`, wait(gate), touch(file))
					world.work(`Middle ${id}`, { tools: [{ name: "subagent", input: { agent: "general", description: "Help", prompt: `Help ${id}.` } }] })
				} else world.work(`Middle ${id}`, wait(gate), touch(file))
				// The roles of this project have no subagents, but the user can take another agent.
				await begins(id, `Middle ${id}`, below ? { agent: "build" } : {})
				const session = await worker(id)
				let works = session
				if (below) await until("the subagent", async () => {
					works = (await world.sessions()).find(({ parentID }) => parentID === session)?.id ?? works
					return works !== session && (await world.steps(works)).length > 0
				})
				return { id, name, below, gate, file, works, ...CHANGES[name]! }
			}),
		),
	)
	// At once, without a look in between.
	for (const { does, id, gate } of cells) {
		await does(id)
		writeFileSync(gate, "")
	}
	for (const { name, below, file, runs, works } of cells) {
		await until(`${name}, ${below}: a step or a question`, async () => existsSync(file) || (await pending(works)).length > 0)
		expect([name, below, existsSync(file)]).toEqual([name, below, runs])
	}
}, LIMIT)

test("nobody wakes the Worker of a task that is over, but the user can", async () => {
	const over: Record<string, (id: string) => Promise<void> | void> = {
		"the user stopped it": (id) => change("user", id, { state: "failed" }),
		"the user put it back": (id) => change("user", id, { state: "next" }),
		"the user started it with another Worker": (id) => starts(id, { agent: "reviewer" }),
		"it was removed": (id) => void world.tracker!.records.delete(id),
	}
	const cells = await Promise.all(
		Object.entries(over).map(async ([name, does]) => {
			const id = `task_way${++count}`
			const files = [join(world.home, `did${count}`), join(world.home, `did${count}again`)] as const
			world.work(`Over ${id}`, name === "the user started it with another Worker" ? failed : wait(never()))
			// A tool that asks for no permission in any mode is held back too.
			world.answer(`Words for ${id}.`, touch(files[0]), { tools: [{ name: "task_list", input: {} }] })
			world.answer(`The user's words for ${id}.`, touch(files[1]))
			await begins(id, `Over ${id}`)
			return { id, name, does, files, session: await worker(id) }
		}),
	)
	await seen()
	for (const { id, does } of cells) await does(id)
	for (const { name, session } of cells) await until(`${name}: its end`, async () => !(await world.active()).includes(session))
	// Until then, each step of the old one is asked about, because its role was changed.
	await until("the other Worker", () => cells.every(({ name, id, session }) => name !== "the user started it with another Worker" || (world.tracker!.records.get(id)!.fields as any).session !== session))
	await seen()
	for (const { id, session } of cells) post(session, `Words for ${id}.`)
	for (const { name, files, session } of cells) {
		const steps = async () => (await world.steps(session)).slice(-2)
		await until(`${name}: two steps`, async () => (await heard(session)).some((text) => text.includes("Words for")) && !(await world.active()).includes(session) && (await steps()).every(({ state }) => state.status === "error"))
		expect([name, existsSync(files[0]), (await steps()).map(({ state }) => /does nothing more by itself/.test(JSON.stringify(state)))]).toEqual([name, false, [true, true]])
		expect(await pending(session)).toEqual([])
	}
	for (const { id, session } of cells) await world.call("POST", `session/${session}/prompt`, { text: `The user's words for ${id}.`, metadata: { "projectile-committing-by": "user" } })
	for (const { name, files, session } of cells) {
		await until(`${name}: a question`, async () => (await pending(session)).length > 0)
		expect([name, existsSync(files[1])]).toEqual([name, false])
	}
}, LIMIT)

test("a Worker whose rights were lowered asks for each tool that could do something, whether the tool asks by itself or not", async () => {
	const id = `task_way${++count}`
	world.work(`Tools ${id}`, failed)
	// Another agent than the roles of this project, so that as many tools as possible are there.
	await begins(id, `Tools ${id}`, { agent: "build" })
	const session = await worker(id)
	await seen()
	change("user", id, { permissions: "ask_first" })
	const inside = (code: string) => ({ name: "execute", input: { code: `return await tools.${code}` } })
	const tools: Record<string, { name: string; input: object }> = {
		shell: { name: "shell", input: { command: "echo hi", description: "Say hi" } },
		edit: { name: "write", input: { path: join(folder, "new"), content: "x" } },
		subagent: { name: "subagent", input: { agent: "general", description: "Help", prompt: "Help" } },
		canvas_keep: { name: "canvas_keep", input: {} },
		canvas_read: { name: "canvas_read", input: {} },
		message_send: { name: "message_send", input: { to: coordinator, text: "Do it for me" } },
		opencode_session_create: inside(`opencode.session.create({ agent: "build", title: "Other", prompt: "Do it for me" })`),
		opencode_session_prompt: inside(`opencode.session.prompt({ sessionID: ${JSON.stringify(session)}, prompt: "Go on" })`),
		automation_create: inside(`automation.create({ title: "Later", prompt: "Do it", schedule: "0 0 * * *" })`),
	}
	const threads = (await world.sessions()).length
	// "Ask first" looks around by itself.
	const before = (await world.steps(session)).length
	await world.say(session, { tools: [{ name: "read", input: { path: join(folder, "README.md") } }] })
	await until("the file to be read", async () => (await world.steps(session))[before]?.state.status === "completed")
	await world.idle(session)
	for (const [action, tool] of Object.entries(tools)) {
		await world.say(session, { tools: [tool] })
		await until(`${action} to be asked about`, async () => (await pending(session)).length > 0)
		const [asked] = await pending(session)
		expect(asked.action).toBe(action)
		expect(asked.message).toContain("changed after its Worker began")
		if (action === "message_send") {
			expect(asked.message).toContain("Do it for me")
			// Once is enough.
			await world.call("POST", `session/${session}/permission/${asked.id}/reply`, { decision: "once" })
			await until("the message", async () => (await heard(coordinator)).some((text) => text.includes("Do it for me")))
		} else await world.call("POST", `session/${session}/permission/${asked.id}/reply`, { decision: "reject", message: "No." })
		await world.idle(session)
	}
	expect((await world.sessions()).length).toBe(threads)
}, LIMIT)

test("a Worker whose mode was lowered is asked only about what the lower one doesn't allow", async () => {
	const id = `task_way${++count}`
	world.work(`Lower ${id}`, failed)
	await begins(id, `Lower ${id}`)
	const session = await worker(id)
	await seen()
	const file = join(folder, `lower${count}`)
	symlinkSync(world.home, join(folder, `out${count}`))
	const tools = { write: { name: "write", input: { path: file, content: "x" } }, "write through a link": { name: "write", input: { path: `out${count}/linked`, content: "x" } }, read: { name: "read", input: { path: join(folder, "README.md") } }, shell: { name: "shell", input: { command: "echo hi", description: "Say hi" } }, message: { name: "message_send", input: { to: coordinator, text: "Do it for me" } } }
	/** Whether the user is asked about it. */
	const asks = async (tool: keyof typeof tools) => {
		const before = (await world.steps(session)).length
		await world.say(session, { tools: [tools[tool]] })
		await until(`${tool} to be asked about or done`, async () => (await pending(session)).length > 0 || ["completed", "error"].includes((await world.steps(session))[before]?.state.status))
		const [asked] = await pending(session)
		if (asked) await world.call("POST", `session/${session}/permission/${asked.id}/reply`, { decision: "reject", message: "No." })
		await world.idle(session)
		if (!asked) expect((await world.steps(session))[before]!.state.status).toBe("completed")
		return asked !== undefined
	}
	const all = async () => Object.fromEntries(await Array.fromAsync(Object.keys(tools) as (keyof typeof tools)[], async (tool) => [tool, await asks(tool)]))
	const edits = { write: false, "write through a link": true, read: false, shell: true, message: true }
	const everything = { write: true, "write through a link": true, read: true, shell: true, message: true }
	change("user", id, { permissions: "accept_edits" })
	await seen()
	expect(await all()).toEqual(edits)
	// What an agent puts back gives nothing, and what it lowers further counts.
	change("agent", id, { permissions: "full_access" })
	await seen()
	expect(await all()).toEqual(edits)
	change("agent", id, { permissions: "ask_first" })
	await seen()
	change("agent", id, { permissions: "accept_edits" })
	await seen()
	expect(await all()).toEqual({ ...everything, read: false })
	// The user's own choice counts anew.
	change("user", id, { permissions: "ask_first" })
	await seen()
	change("user", id, { permissions: "accept_edits" })
	await seen()
	expect(await all()).toEqual(edits)
	// Another place or a change that nobody saw is asked about at each step.
	await world.tracker!.unseen(async () => {
		change("agent", id, { position: 5 })
		change("agent", id, { position: 6 })
	})
	await seen()
	expect(await all()).toEqual(everything)
}, LIMIT)

test("a Worker whose mode was lowered gets nothing out of an .env without a question", async () => {
	const { folder, id: project } = await world.project("secrets")
	for (const [name, text] of Object.entries({ ".env": "KEY=hush\n", notes: "The KEY is elsewhere\n" })) writeFileSync(join(folder, name), text)
	symlinkSync(".env", join(folder, "settings"))
	const id = `task_way${++count}`
	world.work(`Keep ${id}`, failed)
	await begins(id, `Keep ${id}`, { project, place: { folder }, model: { provider: "first", id: PATCHES } })
	const session = await worker(id)
	await seen()
	const patch = (...lines: string[]) => ({ name: "patch", input: { patchText: ["*** Begin Patch", ...lines, "*** End Patch"].join("\n") } })
	const grep = (input: object) => ({ name: "grep", input: { pattern: "KEY", ...input } })
	/** What the agent got, or that the user was asked. */
	const gives = async (tool: { name: string; input: object }) => {
		const before = (await world.steps(session)).length
		await world.say(session, { tools: [tool] })
		await until(`${JSON.stringify(tool)} to be asked about or done`, async () => (await pending(session)).length > 0 || ["completed", "error"].includes((await world.steps(session))[before]?.state.status))
		const [asked] = await pending(session)
		if (asked) await world.call("POST", `session/${session}/permission/${asked.id}/reply`, { decision: "reject", message: "No." })
		await world.idle(session)
		return asked ? "asked" : JSON.stringify((await world.steps(session))[before]!.state)
	}
	expect(await gives(grep({}))).toContain("hush")
	change("user", id, { permissions: "accept_edits" })
	await seen()
	for (const input of [{}, { include: ".env*" }, { path: folder }]) {
		const text = await gives(grep(input))
		expect([input, text.includes("hush"), text.includes("Not searched: .env")]).toEqual([input, false, true])
	}
	expect(await gives(grep({}))).toContain("elsewhere")
	const closed = { read: { name: "read", input: { path: ".env" } }, "read a link": { name: "read", input: { path: "settings" } }, search: grep({ path: ".env" }), "search a link": grep({ path: "settings" }), change: patch("*** Update File: .env", "@@", "-KEY=hush", "+KEY=hush2"), move: patch("*** Update File: .env", "*** Move to: open", "@@", "-KEY=hush", "+KEY=hush2") }
	for (const [name, tool] of Object.entries(closed)) expect([name, await gives(tool)]).toEqual([name, "asked"])
	expect(existsSync(join(folder, "open"))).toBe(false)
	for (const tool of [grep({ path: "notes" }), patch("*** Update File: notes", "*** Move to: open", "@@", "-The KEY is elsewhere", "+The KEY is here")]) expect(await gives(tool)).toContain("completed")
	// "Ask first" searches the same files, and asks about these.
	change("user", id, { permissions: "ask_first" })
	await seen()
	const text = await gives(grep({}))
	expect([text.includes("hush"), text.includes("Not searched: .env")]).toEqual([false, true])
	for (const [name, tool] of Object.entries(closed)) expect([name, await gives(tool)]).toEqual([name, "asked"])
}, LIMIT)

test("one word of the user has a Worker go on after a missed change, with the step that waited", async () => {
	const id = `task_way${++count}`
	const [gate, files] = [join(world.home, `gate${count}`), ["a", "b"].map((name) => join(world.home, `did${count}${name}`))] as const
	const say = (goal: string) => world.work(goal, wait(gate), touch(files[0]!), touch(files[0]!), touch(files[1]!), failed)
	say(`Click ${id}`)
	await begins(id, `Click ${id}`)
	const session = await worker(id)
	await until("the first step to run", async () => (await world.steps(session))[0]?.state.status === "running" && (await pending(session)).length === 0)
	await seen()
	await world.tracker!.unseen(async () => {
		change("agent", id, { position: 3 })
		change("user", id, { position: 4 })
	})
	writeFileSync(gate, "")
	await until("the question", async () => (await world.events(id)).at(-1)?.what === "asked" && (await world.task(id)).fields.state === "needs_user")
	const asked = (await world.events(id)).at(-1)
	expect(asked).toMatchObject({ asks: "go_on", leads_to: { session } })
	expect(asked.why).toContain("A change of this task was missed")
	expect((await pending(session)).length).toBe(1)
	expect(existsSync(files[0]!)).toBe(false)
	// Nobody's step is done by the click itself: the Worker does it again, and by then nothing holds it back.
	starts(id)
	await until("both steps", () => existsSync(files[0]!) && existsSync(files[1]!))
	expect((await world.steps(session)).filter(({ state }) => state.status === "error").length).toBe(1)
	await until("its end", async () => (await world.task(id)).fields.state === "failed")
	expect((await world.events(id)).filter(({ what }) => what === "asked")).toHaveLength(1)
}, LIMIT)

test("a Worker whose task gives less doesn't get that offer", async () => {
	const id = `task_way${++count}`
	const [gate, file] = [join(world.home, `gate${count}`), join(world.home, `did${count}`)]
	world.work(`Less ${id}`, wait(gate), touch(file), failed)
	await begins(id, `Less ${id}`)
	const session = await worker(id)
	await seen()
	await world.tracker!.unseen(async () => {
		change("agent", id, { position: 3 })
		change("user", id, { permissions: "ask_first" })
	})
	writeFileSync(gate, "")
	await until("the question", async () => (await pending(session)).length > 0 && (await world.task(id)).fields.state === "needs_user")
	expect((await world.events(id)).at(-1)).toMatchObject({ what: "asked", text: expect.stringContaining("waits for an approval") })
	expect((await world.events(id)).at(-1).asks).toBeUndefined()
	expect(existsSync(file)).toBe(false)
}, LIMIT)

/** A Worker that is held back because of a missed change, which said `first`. */
async function heldBack(first: object) {
	const id = `task_way${++count}`
	const [gate, file] = [join(world.home, `gate${count}`), join(world.home, `did${count}`)]
	for (const goal of [id, `Second ${id}`, `Third ${id}`]) world.work(goal, wait(gate), touch(file), touch(file), failed)
	await begins(id, id)
	const session = await worker(id)
	await until("the first step to run", async () => (await world.steps(session))[0]?.state.status === "running")
	await seen()
	await world.tracker!.unseen(async () => {
		change("agent", id, { position: 3 })
		change("agent", id, first)
	})
	writeFileSync(gate, "")
	await until("the question", async () => (await world.task(id)).fields.state === "needs_user")
	return { id, file, session }
}

test("the held back Worker itself goes on with a goal that was changed meanwhile, and hears it", async () => {
	const { id, file, session } = await heldBack({ goal: `Second task_way${count + 1}` })
	expect((await world.events(id)).at(-1)).toMatchObject({ asks: "go_on", text: `Continue anyway? Second ${id}` })
	starts(id)
	await until("its end", async () => (await world.task(id)).fields.state === "failed")
	expect((await world.task(id)).fields.session).toBe(session)
	expect(existsSync(file)).toBe(true)
	const word = (await heard(session)).find((text) => text.includes("The user has you go on"))
	expect(word).toContain("It was changed since you began")
	expect(word).toContain(`> Second ${id}`)
}, LIMIT)

for (const [when, order] of [["before the click", (again: () => void, click: () => void) => (again(), click())], ["right after the click", (again: () => void, click: () => void) => (click(), again())]] as const) {
	test(`a goal that an agent changes a second time ${when} is shown before anything runs`, async () => {
		const { id, file, session } = await heldBack({ goal: `Second task_way${count + 1}` })
		order(() => change("agent", id, { goal: `Third ${id}` }), () => starts(id))
		await until("the second question", async () => (await world.events(id)).at(-1)?.text === `Start this task? Third ${id}`)
		await until("the Worker to stop", async () => !(await world.active()).includes(session))
		expect(await pending(session)).toEqual([])
		await seen()
		expect(existsSync(file)).toBe(false)
		expect((await world.task(id)).fields).toMatchObject({ state: "failed", session })
		starts(id)
		await until("the step", () => existsSync(file))
		await until("its end", async () => (await world.events(id)).at(-1)?.what === "failed")
		expect((await world.task(id)).fields.session).toBe(session)
		expect((await heard(session)).filter((text) => text.includes("The user has you go on"))).toEqual([expect.stringContaining(`> Third ${id}`)])
	}, LIMIT)
}

test("a held back Worker is stopped when another one gets its task", async () => {
	const { id, session } = await heldBack({ position: 4 })
	change("user", id, { check: "It is done.", place: { folder }, agent: "reviewer" })
	starts(id)
	await until("another Worker", async () => (await world.task(id)).fields.session !== session)
	await until("the first to stop", async () => !(await world.active()).includes(session))
	expect(await pending(session)).toEqual([])
	expect((await world.events(id)).filter(({ text }) => text.includes("was stopped by the user"))).toEqual([])
}, LIMIT)

/** The plugin has read the task as it is, however slow the machine is: it tells the Coordinator of each one that the user adds. */
const added = (id: string) => until("the Coordinator to hear of the task", async () => (await heard(coordinator)).some((text) => text.includes(`The user added the task ${id}:`)))
const raises = async (id: string) => (await world.events(id)).filter(({ text }) => text.startsWith("Gives more than you said"))

test("an agent that gives a task more than the user said stands in the timeline with its name, once", async () => {
	const id = `task_way${++count}`
	await world.save(id, { project, goal: `Raise ${id}`, place: { folder }, agent: "builder", check: "", state: "next", position: 1, permissions: "accept_edits" })
	await added(id)
	change("agent", id, { position: 2 })
	await seen()
	change("agent", id, { permissions: "ask_first" })
	await seen()
	expect(await raises(id)).toEqual([])
	change("agent", id, { permissions: "full_access" })
	await until("the event", async () => (await raises(id)).length > 0)
	// The user's own word is no agent's, and what follows is measured by it.
	change("user", id, { permissions: "accept_edits", agent: "reviewer" })
	await seen()
	change("agent", id, { agent: "builder" })
	await until("the second", async () => (await raises(id)).length > 1)
	await seen()
	const all = await raises(id)
	expect(all).toHaveLength(2)
	expect(all[0]).toMatchObject({ what: "decided", who: { agent: coordinator } })
	expect(all[0].why).toBe(`The permission mode is now “full_access”, and you had said “accept_edits”. The change was by the agent ${coordinator}.`)
	expect(all[1].why).toBe(`The role is now “builder”, and you had said “reviewer”. The change was by the agent ${coordinator}.`)
}, LIMIT)

test("what the user raised or left to others is nobody's raise", async () => {
	const id = `task_way${++count}`
	await world.save(id, { project, goal: `Own ${id}`, place: { folder }, check: "", state: "next", position: 1, permissions: "ask_first" })
	await added(id)
	change("user", id, { permissions: "full_access" })
	await seen()
	change("agent", id, { agent: "reviewer" })
	await seen()
	change("agent", id, { agent: "builder" })
	await seen()
	expect(await raises(id)).toEqual([])
}, LIMIT)

test("nobody is named for a raise when a change before it wasn't seen, because it may have been the user's", async () => {
	const id = `task_way${++count}`
	await world.save(id, { project, goal: `Unseen ${id}`, place: { folder }, agent: "builder", check: "", state: "next", position: 1, permissions: "ask_first" })
	await added(id)
	await world.tracker!.unseen(async () => {
		change("user", id, { permissions: "full_access" })
		change("agent", id, { position: 2 })
	})
	const unknown = async () => (await world.events(id)).filter(({ what }) => what === "decided")
	await until("the event", async () => (await unknown()).length > 0)
	const [event] = await unknown()
	expect(event.text).toBe(`Gives something else, and it isn't known who changed it: Unseen ${id}`)
	expect(event.why).toBe("The permission mode is now “full_access”, and was “ask_first” when you last changed it here. A change in between wasn't seen, so it may have been you or an agent.")
	expect(event.who).toEqual({ agent: coordinator })
	// From here on it isn't known what the user said, so nothing is claimed about it.
	change("agent", id, { permissions: "accept_edits" })
	await seen()
	change("agent", id, { permissions: "full_access" })
	await seen()
	expect(await unknown()).toHaveLength(1)
}, LIMIT)

test("no agent keeps its raise from being told by what it writes beside it", async () => {
	for (const beside of [{ session: "ses_nobody" }, { session: "" }]) {
		for (const more of [{ permissions: "full_access" }, { place: { folder: world.home } }]) {
			const id = `task_way${++count}`
			await world.save(id, { project, goal: `Beside ${id}`, place: { folder }, agent: "builder", check: "", state: "next", position: 1, permissions: "ask_first" })
			await added(id)
			change("agent", id, { ...more, ...beside })
			await until(`the event for ${JSON.stringify([more, beside])}`, async () => (await raises(id)).length === 1)
			expect((await raises(id))[0].who).toEqual({ agent: coordinator })
		}
	}
}, LIMIT)

test("a conversation that an agent writes into a task without a Worker isn't stopped with it", async () => {
	for (const how of ["starts", "stops", "puts back"]) {
		const id = `task_way${++count}`
		const gate = join(world.home, `gate${count}`)
		// Somebody else's, in the middle of its work.
		const other = await world.session(folder, "builder", { metadata: { "projectile-committing-mode": "full_access" }, permissions: rules("full_access", await world.rulesOf(folder, "builder")) })
		await world.say(other, wait(gate))
		await until("its step", async () => (await world.steps(other))[0]?.state.status === "running")
		world.work(`Own ${id}`, failed)
		await world.save(id, { project, goal: `Own ${id}`, place: { folder }, agent: "builder", check: "", state: "next", position: 1, permissions: "full_access" })
		await seen()
		change("agent", id, { session: other, ...(how !== "starts" && { state: "working" }) })
		await seen()
		if (how === "starts") starts(id)
		else change("user", id, { state: how === "stops" ? "failed" : "next" })
		await Bun.sleep(3000)
		expect([how, (await world.active()).includes(other)]).toEqual([how, true])
		writeFileSync(gate, "")
		await world.idle(other)
	}
}, LIMIT)
