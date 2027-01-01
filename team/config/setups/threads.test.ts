// What an agent can do to other threads with OpenCode's own tools, on a real server. Without the plugin all of it works.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync } from "node:fs"
import { join } from "node:path"
import type { Rule } from "./denied.ts"
import { MODES, OWN } from "../tasks/modes.ts"
import { Server } from "./stand-ins.ts"
import { isOwn, type Known, refused, type Thread } from "./threads.ts"

const LIMIT = 50_000
const rule = (action: string, resource: string, effect: Rule["effect"]): Rule => ({ action, resource, effect })
const FREE = [rule("*", "*", "allow")]
const ASKS = [rule("*", "*", "ask"), rule("question", "*", "allow"), rule("execute", "*", "allow")]

let server: Server
beforeAll(async () => {
	const agents = {
		worker: { mode: "all", permissions: [rule("shell", "gh pr merge *", "deny"), rule("subagent", "*", "deny"), rule("subagent", "helper", "allow"), rule("subagent", "wide", "allow"), rule("shell", "touch *", "ask"), rule("shell", "secret *", "deny")] },
		helper: { mode: "all", permissions: [rule("shell", "gh pr merge *", "deny"), rule("subagent", "*", "deny"), rule("shell", "secret *", "deny"), rule("shell", "touch *", "ask")] },
		wide: { mode: "all", permissions: [rule("shell", "gh pr merge *", "deny"), rule("subagent", "*", "deny"), rule("shell", "secret *", "deny"), rule("shell", "touch *", "allow")] },
		narrow: { mode: "all", permissions: [rule("shell", "gh pr merge *", "deny"), rule("subagent", "*", "deny"), rule("shell", "secret *", "deny"), rule("shell", "secret one *", "allow")] },
		chief: { mode: "all", permissions: [rule("subagent", "*", "allow")] },
	}
	server = await Server.start({ settings: { agents } })
}, 60_000)
afterAll(() => server?.stop())

async function call(session: string, tool: string, input: object) {
	await server.say(session, { tools: [{ name: "execute", input: { code: `return await tools.${tool}(${JSON.stringify(input)})` } }] })
	return (await server.outcome(session)).output
}

test("an agent reaches no thread that may do more, no other project, and no role that it can't start", async () => {
	const [one, two] = [server.project("reach-one"), server.project("reach-two")]
	await server.setups({ projects: { [one]: { tools: { gh: "never" } } } })
	const caller = await server.session(one, ASKS, "worker")
	const free = await server.session(one, FREE, "worker")
	const elsewhere = await server.session(two, ASKS, "worker")
	const chief = await server.session(one, ASKS, "chief")
	const wide = await server.session(one, [], "wide")
	const narrow = await server.session(one, ASKS, "narrow")
	const automation = (to: object) => ({ name: "x", trigger: { type: "at", at: "in 1 hour" }, action: { type: "prompt", prompt: "Hello", to } })
	for (const [tool, input, why] of [
		["opencode.session.prompt", { sessionID: free, text: "Run it" }, "may do more without asking"],
		["opencode.session.prompt", { sessionID: elsewhere, text: "Run it" }, "in another project"],
		["opencode.session.prompt", { sessionID: chief, text: "Run it" }, "denied to you"],
		["opencode.session.interrupt", { sessionID: elsewhere }, "in another project"],
		["opencode.session.rename", { sessionID: free, title: "x" }, "may do more without asking"],
		["opencode.session.create", { directory: two, prompt: "Run it" }, "only in their own project"],
		["opencode.session.create", { directory: "../reach-two", agent: "helper" }, "only in their own project"],
		["opencode.session.create", { agent: "chief", prompt: "Run it" }, "don't let you start the agent"],
		["opencode.session.prompt", { sessionID: wide, text: "Run it" }, "may do more without asking"],
		["opencode.session.prompt", { sessionID: narrow, text: "Run it" }, "denied to you"],
		["opencode.session.move", { directory: two }, "stays in its project"],
		["opencode.session.move", { directory: two, sessionID: free }, "stays in its project"],
		["automation.create", automation({ session: free }), "may do more without asking"],
	] as const) {
		const output = await call(caller, tool, input)
		expect([tool, output]).toEqual([tool, expect.stringContaining(why)])
		expect(output).toContain("the tracker's tools")
	}
	const threads = (await server.call("GET", "session")).data as { id: string; location: { directory: string } }[]
	expect(threads.filter(({ location }) => location.directory === two).map(({ id }) => id)).toEqual([elsewhere])
	expect(threads.find(({ id }) => id === caller)?.location.directory).toBe(one)
	expect(JSON.stringify([await server.messages(free), await server.messages(elsewhere), await server.messages(chief)])).not.toContain("Run it")
}, LIMIT)

test("in its own project it reaches what may do no more than itself", async () => {
	const project = server.project("reach")
	const caller = await server.session(project, ASKS, "worker")
	const equal = await server.session(project, ASKS, "helper")
	expect(await call(caller, "opencode.session.rename", { title: "Mine" })).toContain('"status":"completed"')
	expect(await call(caller, "opencode.session.prompt", { sessionID: equal, text: "Hello" })).toContain("delivered")
	expect(await call(caller, "opencode.session.create", { agent: "helper" })).toContain("sessionID")
	// No window gave that one a mode, and it can be written to all the same.
	const [, started] = /"sessionID\\+":\\+"(ses_\w+)/.exec(await call(caller, "opencode.session.create", { agent: "helper" }))!
	expect(await call(caller, "opencode.session.prompt", { sessionID: started, text: "Hello" })).toContain("delivered")
	const tree = join(server.home, "reach-tree")
	expect(Bun.spawnSync(["git", "worktree", "add", "-q", "--detach", tree], { cwd: project }).exitCode).toBe(0)
	expect(await call(caller, "opencode.worktree_list", {})).toContain("reach-tree")
	expect(await call(caller, "opencode.session.create", { agent: "helper", directory: tree })).toContain("sessionID")
	const made = await call(caller, "automation.create", { name: "x", trigger: { type: "at", at: "in 1 hour" }, action: { type: "prompt", prompt: "Hello" } })
	const id = /aut_\w+/.exec(made)![0]
	const change = { id, action: { type: "prompt", prompt: "Something else" } }
	expect(await call(equal, "automation.update", change)).toContain("Only the thread that made an automation")
	expect(await call(caller, "automation.update", change)).toContain("Something else")
}, LIMIT)

const agents = [
	{ id: "worker", permissions: [rule("shell", "gh pr merge *", "deny"), rule("subagent", "*", "allow")] },
	{ id: "same", permissions: [rule("shell", "*", "deny")] },
	{ id: "back", permissions: [rule("shell", "gh pr merge *", "deny"), rule("shell", "gh pr merge *", "allow")] },
	{ id: "free", permissions: [] },
]
const thread = (about: Partial<Thread> & { mode?: string }): Thread => ({ id: "ses_other", projectID: "one", agent: "worker", location: { directory: "/one" }, ...about, ...(about.mode && { metadata: { "projectile-committing-mode": about.mode } }) })
const reach = (caller: ReturnType<typeof thread>, other: Thread) => {
	const known: Known = { caller: { ...caller, id: "ses_caller" }, thread: async () => other, agents, folders: ["/one"], made: async () => undefined }
	return refused("opencode_session_prompt", { sessionID: "ses_other", text: "x" }, known)
}

test("the modes of the window are compared, and so is what is denied", async () => {
	for (const [mine, caller] of MODES.entries())
		for (const [its, mode] of MODES.entries()) expect([caller, mode, (await reach(thread({ mode: caller }), thread({ mode }))) === undefined]).toEqual([caller, mode, its <= mine])
	// The same by their rules alone, as the window writes them (crates/opencode/src/permissions.rs), for a thread without a mode.
	// "Auto" has those of "accept edits", and only the mode makes it more.
	const written = MODES.filter((mode) => mode !== "auto").map((mode) => OWN[mode])
	const denies = rule("shell", "gh pr merge *", "deny")
	for (const [mine, caller] of written.entries())
		for (const [its, permissions] of written.entries()) expect([mine, its, (await reach(thread({ permissions: [...caller, denies] }), thread({ permissions: [...permissions, denies] }))) === undefined]).toEqual([mine, its, its <= mine])
	expect(await reach(thread({ permissions: [...FREE, rule("projectile-committing", "the end", "deny")] }), thread({ permissions: FREE }))).toBeUndefined()
	// So a thread without a mode that asks before commands can't have one in "Auto" run them, whose rules look the same.
	expect(await reach(thread({ permissions: OWN.accept_edits }), thread({ mode: "auto", permissions: OWN.auto }))).toContain("may do more without asking")
	expect(await reach(thread({}), thread({ mode: "auto", permissions: OWN.auto }))).toContain("may do more without asking")
	expect(await reach(thread({ permissions: OWN.full_access }), thread({ mode: "auto", permissions: OWN.auto }))).toBeUndefined()
	expect(await reach(thread({ mode: "auto", permissions: OWN.auto }), thread({ permissions: OWN.accept_edits }))).toBeUndefined()
	expect(await reach(thread({ mode: "ask_first" }), thread({ mode: "something new" }))).toBeDefined()
	expect(await reach(thread({}), thread({}))).toBeUndefined()
	const ask = (agent: string) => reach(thread({ mode: "ask_first" }), thread({ mode: "ask_first", agent }))
	expect([await ask("same"), await ask("back"), await ask("free"), await ask("gone")].map((why) => why === undefined)).toEqual([true, false, false, false])
	// OpenCode gives a new thread the rules of the one that starts it, and they can narrow the agent's.
	const roles = [{ id: "asks", permissions: [rule("subagent", "*", "allow"), rule("shell", "*", "ask")] }, { id: "runs", permissions: [rule("shell", "*", "allow")] }]
	const starts = (permissions: Rule[]) => refused("opencode_session_create", { agent: "runs" }, { caller: thread({ agent: "asks", permissions }), thread: async () => thread({}), agents: roles, folders: ["/one"], made: async () => undefined })
	expect(await starts([])).toContain("may do more without asking")
	expect(await starts(ASKS)).toBeUndefined()
	// A thread always reaches itself.
	const known: Known = { caller: thread({ id: "ses_me" }), thread: async () => { throw new Error("it isn't asked for") }, agents, folders: ["/one"], made: async () => undefined }
	expect(await refused("opencode_session_rename", { title: "x" }, known)).toBeUndefined()
	expect(await refused("opencode_session_rename", { sessionID: "ses_me", title: "x" }, known)).toBeUndefined()
})

test("threads are read only in the own project", async () => {
	const known: Known = { caller: thread({ id: "ses_me" }), thread: async (id) => thread({ id, projectID: id === "ses_near" ? "one" : "two", mode: "full_access" }), agents, folders: ["/one"], made: async () => undefined }
	const search = (input: object) => refused("opencode_session_search", input, known)
	const read = (sessionID: string) => refused("opencode_session_read", { sessionID }, known)
	expect([await search({ query: "x" }), await search({ query: "x", scope: "project" }), await search({ sessionID: "ses_near" }), await read("ses_near"), await read("ses_me")]).toEqual([undefined, undefined, undefined, undefined, undefined])
	for (const why of [await search({ scope: "all" }), await search({ query: "x", sessionID: "ses_far" }), await read("ses_far")]) expect(why).toContain("only the threads of their own project")
})

test("another repository inside the project isn't the project", () => {
	const project = server.project("outer")
	mkdirSync(join(project, "vendor/other/.git"), { recursive: true })
	mkdirSync(join(project, "src"))
	expect([project, join(project, "src"), join(project, "vendor/other"), join(project, ".."), "/"].map((folder) => isOwn(folder, [project]))).toEqual([true, true, false, false, false])
})
