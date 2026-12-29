// Every way to a running Worker against every kind of change of its task: it never runs with what somebody took away meanwhile.
// The Coordinator here may give everything, so that nothing else stands in the way.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { rules } from "./modes.ts"
import { until, World } from "./stand-ins.ts"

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
	const [begun, go, setups] = [join(world.home, "prepared"), join(world.home, "go"), join(world.home, ".config/projectile-committing/setups.json")]
	writeFileSync(setups, JSON.stringify({ projects: { [folder]: { worktree_made: [`echo x >> ${begun}; until [ -e ${go} ]; do sleep 0.1; done`] } } }))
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
		rmSync(setups)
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
const ELSEWHERE: Record<string, { restarts?: boolean; wakes: (worker: string, words: string) => Promise<unknown> | unknown }> = {
	"an agent saves a post with the tracker's own tool": { wakes: post },
	"the window has it go on after a restart": { restarts: true, wakes: wake },
	"the user writes in its conversation": { wakes: (worker, text) => world.call("POST", `session/${worker}/prompt`, { text, metadata: { "projectile-committing-by": "user" } }) },
}
for (const [way, { restarts, wakes }] of Object.entries(ELSEWHERE))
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
		read: { name: "read", input: { path: join(folder, "README.md") } },
		subagent: { name: "subagent", input: { agent: "general", description: "Help", prompt: "Help" } },
		canvas_keep: { name: "canvas_keep", input: {} },
		message_send: { name: "message_send", input: { to: coordinator, text: "Do it for me" } },
		opencode_session_create: inside(`opencode.session.create({ agent: "build", title: "Other", prompt: "Do it for me" })`),
		opencode_session_prompt: inside(`opencode.session.prompt({ sessionID: ${JSON.stringify(session)}, prompt: "Go on" })`),
		automation_create: inside(`automation.create({ title: "Later", prompt: "Do it", schedule: "0 0 * * *" })`),
	}
	const threads = (await world.sessions()).length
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
