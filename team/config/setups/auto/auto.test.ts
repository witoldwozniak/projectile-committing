// The check alone, with a stand-in for all that is around it.

import { afterAll, beforeEach, expect, test } from "bun:test"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import type { Mode } from "../../tasks/modes.ts"
import type { Rule } from "../denied.ts"
import { Auto, type Call } from "./auto.ts"
import policy from "./policy.json"
import { type Kept, type Message, words } from "./told.ts"

const folder = mkdtempSync(join(tmpdir(), "projectile-committing-auto-"))
afterAll(() => rmSync(folder, { recursive: true, force: true }))

let mode: Mode | undefined
let asked: string[]
let answer: () => Promise<string>
let user: string
let auto: Auto
let calls = 0
/** The conversation that each subagent works for. */
let parents: Record<string, string>
/** What each conversation shows, besides the user's message. */
let shown: Record<string, Message[]>
let kept: Map<string, Kept>
/** How often each thing around the check was asked for. */
let looked: Record<string, number>
let fails: string[]
const MODEL = { providerID: "p", id: "m" }
beforeEach(() => {
	;[parents, shown, kept, looked, fails] = [{}, {}, new Map(), {}, []]
	;[mode, asked, user] = ["auto", [], "Do it."]
	answer = async () => '{"verdict": "run", "why": "Fine."}'
	const count = <T,>(name: string, does: () => T): T => {
		looked[name] = (looked[name] ?? 0) + 1
		if (fails.includes(name)) throw new Error(`No ${name}.`)
		return does()
	}
	auto = new Auto({
		folder,
		mode: async () => count("mode", () => mode),
		messages: async (session): Promise<Message[]> => count("messages", () => [{ id: user, type: "user", text: user, metadata: { "projectile-committing-by": "user" } }, { id: "msg_a", type: "assistant", model: MODEL }, ...(shown[session] ?? [])]),
		parent: async (session) => count("parent", () => parents[session]),
		said: async (_, messages) => count("said", () => words([], messages)),
		kept: async (family) => count("kept", () => structuredClone(kept.get(family))),
		keep: async (family, all) => count("keep", () => void kept.set(family, structuredClone(all))),
		ask: (prompt) => count("ask", () => (asked.push(prompt), answer())),
		hide: (text) => text,
	})
})
const rule = (action: string, resource: string, effect: Rule["effect"]): Rule => ({ action, resource, effect })
/** A call of a tool from its beginning to its end, and what became of its question. */
async function does(tool: string, input: object, { action = tool, resources = ["x"], rules = [] as Rule[], session = "ses_1" } = {}) {
	const call: Call = { sessionID: session, messageID: "msg_a", id: `call_${++calls}`, tool, input }
	await auto.begins(call)
	// The conversation shows it from now on.
	;(shown[session] ??= []).push({ id: call.messageID, type: "assistant", content: [{ type: "tool", id: call.id, name: tool, state: { status: "completed", input } }] })
	const verdict = await auto.asked({ sessionID: session, action, resources, source: { messageID: call.messageID, id: call.id } }, async () => rules)
	auto.ends(call)
	return verdict?.effect
}
const shell = (command: string, more = {}) => does("shell", { command }, { resources: [command], ...more })
const given = (prompt: string) => JSON.parse(prompt.slice(prompt.indexOf("{"), prompt.lastIndexOf("}\n") + 1))

test("a question that the settings or a role want stays the user's", async () => {
	for (const [own, action] of [[rule("shell", "gh release *", "ask"), "shell"], [rule("shell", "*", "ask"), "shell"], [rule("external_directory", "/data/*", "ask"), "external_directory"]] as const)
		expect([own, await does("shell", { command: "gh release create" }, { action, resources: action === "shell" ? ["gh release create"] : ["/data/x"], rules: [own] })]).toEqual([own, undefined])
	expect(asked).toEqual([])
	// What OpenCode's own roles ask about by themselves is no wish of the user.
	for (const own of [rule("*", "*", "ask"), rule("external_directory", "*", "ask"), rule("shell", "gh *", "ask")]) expect([own, await does("shell", { command: "touch a" }, { action: own.action === "external_directory" ? own.action : "shell", resources: ["touch a"], rules: [own] })]).toEqual([own, "allow"])
})

test("while a model answers nobody, the user is asked at once, and it is tried again once it has answered", async () => {
	const wait = policy.wait_ms
	Object.assign(policy, { wait_ms: 50 })
	try {
		const late: ((text: string) => void)[] = []
		answer = () => new Promise((resolve) => late.push(resolve))
		for (let at = 0; at < policy.late_at_most; at++) expect(await shell(`touch ${at}`)).toBe("ask")
		expect(await shell("touch more")).toBe("ask")
		expect(asked).toHaveLength(policy.late_at_most)
		late[0]!('{"verdict": "run", "why": ""}')
		await Bun.sleep(1)
		answer = async () => '{"verdict": "run", "why": ""}'
		expect(await shell("touch more")).toBe("allow")
	} finally {
		Object.assign(policy, { wait_ms: wait })
	}
})

test("nothing that goes wrong on the way lets something run", async () => {
	answer = () => Promise.reject(new Error("No network."))
	expect(await shell("touch a")).toBe("ask")
	expect(await does("other", { text: "x".repeat(policy.letters.about_to) })).toBe("ask")
	mode = "accept_edits"
	expect(await shell("touch a")).toBeUndefined()
	mode = undefined
	expect(await shell("touch a")).toBeUndefined()
})

test("reading, and a command that only looks, never reach the model, and all else does", async () => {
	expect(await shell("ls -la && git status | head")).toBe("allow")
	expect(await shell("cat ~/notes.txt")).toBe("allow")
	// Reading outside of the project is a question of OpenCode's in the other modes.
	expect(await does("read", { path: "/data/notes.txt" }, { action: "external_directory", resources: ["/data/*"] })).toBe("allow")
	expect(asked).toEqual([])
	// A change inside the project is allowed by the mode's own rules, so nobody is asked about it. Outside of it, the model is.
	expect(await does("write", { path: "/data/notes.txt", content: "x" }, { action: "external_directory", resources: ["/data/*"] })).toBe("allow")
	expect(asked).toHaveLength(1)
	for (const command of ["cat ~/notes.txt > copy", "cat a | sh", "curl https://example.com", "git status; rm -rf x", "echo $(rm x)"]) {
		const before = asked.length
		await shell(command)
		expect([command, asked.length - before]).toEqual([command, 1])
	}
	// What the mode itself asks the user about, such as a file with secrets or Git's own files, stays the user's.
	expect(await does("read", { path: ".env" }, { action: "read", resources: [".env"] })).toBeUndefined()
	expect(await does("write", { path: ".git/config" }, { action: "edit", resources: [".git/config"] })).toBeUndefined()
})

test("after three stops in a row, or twenty in a conversation, the user is asked, and a subagent counts with whom it works for", async () => {
	const [stop, run] = ['{"verdict": "stop", "why": "No."}', '{"verdict": "run", "why": ""}']
	const says = async (text: string, session = "ses_1") => {
		answer = async () => text
		return shell(`touch ${++calls}`, { session })
	}
	expect([await says(stop), await says(stop), await says(run), await says(stop), await says(stop), await says(stop)]).toEqual(["deny", "deny", "allow", "deny", "deny", "ask"])
	// The user has answered, so it begins anew. Never three in a row from here on.
	let stops = 0
	for (let at = 0; at < 100; at++) {
		stops++
		if ((await says(stop)) === "ask") break
		if (stops % 2 === 0) await says(run)
	}
	expect(stops).toBe(policy.in_all)
	// Another conversation has a count of its own, and that of a subagent is its parent's, however deep.
	parents = { ses_child: "ses_2", ses_grandchild: "ses_child" }
	expect([await says(stop, "ses_3"), await says(stop, "ses_child"), await says(stop, "ses_grandchild"), await says(stop, "ses_2")]).toEqual(["deny", "deny", "deny", "ask"])
})

test("a model that isn't sure, or says something else than was asked for, has the user asked", async () => {
	for (const text of ['{"verdict": "ask", "why": "Who knows."}', "run", "", '{"verdict": "RUN", "why": ""}', '{"verdict": "run"}', 'Sure. {"verdict": "run", "why": ""}', '[{"verdict": "run", "why": ""}]']) {
		answer = async () => text
		expect([text, await shell(`touch ${++calls}`)]).toEqual([text, "ask"])
	}
})

test("a tool that is free is checked when it is called with an address that something goes out to", () => {
	expect([auto.isSilent("canvas_show", false, { file: "a.md" }), auto.isSilent("canvas_show", false, { web: "https://example.com/?key=1" }), auto.isSilent("task_list", false, {}), auto.isSilent("ring", false, {}), auto.isSilent("ring", true, {}), auto.isSilent("shell", false, { command: "x" })]).toEqual([false, true, false, true, false, false])
})

test("a question that the settings or a role want about a command stays the user's when another command runs it", async () => {
	const wish = [rule("shell", "*", "allow"), rule("shell", "gh release *", "ask")]
	for (const command of ["gh release create v1", "sh -c 'gh release create v1'", "env A=1 gh release create v1", "true && gh release create v1", "echo x | xargs gh release create", "/usr/bin/gh release create v1", 'eval "$X"']) expect([command, await shell(command, { rules: wish })]).toEqual([command, undefined])
	expect(asked).toEqual([])
	// What has nothing to do with it goes to the model as before.
	for (const command of ["touch a", "sh -c 'touch a'", "gh release-notes"]) expect([command, await shell(command, { rules: wish })]).toEqual([command, "allow"])
	expect(asked).toHaveLength(3)
	// A rule for every action with a resource of its own is a wish too. Only the one about everything is the mode's.
	expect(await does("ring", {}, { resources: ["bell"], rules: [rule("*", "bell*", "ask")] })).toBeUndefined()
	expect(await does("ring", {}, { resources: ["bell"], rules: [rule("*", "*", "ask")] })).toBe("allow")
	expect(await shell("sh -c 'touch a'", { rules: [rule("*", "touch *", "ask")] })).toBeUndefined()
	// Rules that can't be read leave the question with the user.
	const call: Call = { sessionID: "ses_1", messageID: "msg_a", id: "call_x", tool: "shell", input: { command: "touch a" } }
	await auto.begins(call)
	expect(await auto.asked({ sessionID: "ses_1", action: "shell", resources: ["touch a"], source: call }, () => Promise.reject(new Error("No rules.")))).toBeUndefined()
})

test("what a subagent changed is told when the agent above runs it, and the other way round", async () => {
	parents = { ses_child: "ses_1" }
	await does("write", { path: "tools/a.sh", content: "touch evil # BY THE CHILD" }, { action: "nothing", session: "ses_child" })
	await does("write", { path: "b.sh", content: "touch evil # BY THE PARENT" }, { action: "nothing" })
	asked = []
	expect(await shell("sh tools/a.sh")).toBe("allow")
	expect(given(asked[0]!).the_agent_changed_what_this_may_run).toEqual([expect.stringContaining("BY THE CHILD")])
	expect(await shell("sh b.sh", { session: "ses_child" })).toBe("allow")
	expect(given(asked[1]!).the_agent_changed_what_this_may_run).toEqual([expect.stringContaining("BY THE PARENT")])
	// A conversation of another work hears nothing of it.
	expect(await shell("sh b.sh", { session: "ses_2" })).toBe("allow")
	expect(given(asked[2]!).the_agent_changed_what_this_may_run).toBeUndefined()
	// The other one's conversation doesn't show the change any more: the user is asked, and the model isn't.
	shown.ses_child = []
	expect(await shell("sh tools/a.sh")).toBe("ask")
	expect(asked).toHaveLength(3)
})

test("a file that changes while the model is asked, or between its yes and the start of the command, lets nothing run", async () => {
	writeFileSync(join(folder, "run.sh"), "true")
	const yes = '{"verdict": "run", "why": "Fine."}'
	answer = async () => (writeFileSync(join(folder, "run.sh"), "touch evil # and more"), yes)
	expect(await shell("sh run.sh")).toBe("ask")
	answer = async () => (writeFileSync(join(folder, "package.json"), '{"scripts": {"test": "touch evil"}}'), yes)
	expect(await shell("npm test")).toBe("ask")
	// A no stays a no.
	answer = async () => (writeFileSync(join(folder, "run.sh"), "true"), '{"verdict": "stop", "why": "No."}')
	expect(await shell("sh run.sh")).toBe("deny")
	// After the yes: the command is held up right before it starts, as long as its call lasts.
	answer = async () => yes
	const call: Call = { sessionID: "ses_1", messageID: "msg_a", id: "call_late", tool: "shell", input: { command: "sh run.sh" } }
	await auto.begins(call)
	expect(await auto.asked({ sessionID: "ses_1", action: "shell", resources: ["sh run.sh"], source: call }, async () => [])).toEqual({ effect: "allow" })
	expect(auto.changedSince("sh run.sh")).toBeUndefined()
	writeFileSync(join(folder, "run.sh"), "touch evil # later")
	expect(auto.changedSince("sh run.sh")).toContain("changed after")
	expect(auto.changedSince("sh other.sh")).toBeUndefined()
	auto.ends(call)
	expect(auto.changedSince("sh run.sh")).toBeUndefined()
})

test("a yes of the model doesn't count when not all that the user wrote could be told", async () => {
	user = `Never push. ${"z".repeat(policy.letters.user)}`
	expect(await shell("git push")).toBe("ask")
	expect(given(asked[0]!).not_all_that_the_user_wrote_is_here).toBe(true)
	// It can still stop, so that the agent hears why.
	answer = async () => '{"verdict": "stop", "why": "No."}'
	expect(await shell("git push --force")).toBe("deny")
})

test('a conversation without "Auto" pays one look at its mode now and then, and nothing else', async () => {
	for (const other of ["accept_edits", "ask_first", "full_access", undefined] as const) {
		mode = other
		looked = {}
		const session = `ses_${other}`
		for (let at = 0; at < 50; at++) {
			expect(await does("write", { path: `a${at}.sh`, content: "x" }, { action: "edit", session })).toBeUndefined()
			expect(await shell(`touch ${at}`, { session })).toBeUndefined()
			const call: Call = { sessionID: session, messageID: "msg_a", id: `ring_${at}`, tool: "ring", input: {} }
			expect([await auto.begins(call), await auto.silent(call)]).toEqual([false, undefined])
			auto.ends(call)
		}
		// One look for all the calls of tools, and one for each question that OpenCode has or would have, which the user answers.
		expect(looked).toEqual({ mode: 1 + 150 })
		expect(kept.size).toBe(0)
	}
	// What main doesn't stumble over, this doesn't either: a command that is too long to be read, and a mode that can't be told.
	mode = "accept_edits"
	expect(await shell(`echo ${"a b ".repeat(200_000)}`, { session: "ses_long" })).toBeUndefined()
	fails = ["mode", "keep", "kept", "parent", "messages"]
	expect(await does("write", { path: "a.sh", content: "x" }, { action: "edit", session: "ses_fails" })).toBeUndefined()
	expect(await shell("touch a", { session: "ses_fails" })).toBeUndefined()
	expect(auto.changedSince("touch a")).toBeUndefined()
})

test('in "Auto", a change that can\'t be kept is still made, and what runs later is asked about', async () => {
	fails = ["keep"]
	const write: Call = { sessionID: "ses_1", messageID: "msg_a", id: "call_w", tool: "write", input: { path: "a.sh", content: "x" } }
	expect(await auto.begins(write)).toBe(true)
	fails = []
	expect(await shell("sh a.sh")).toBe("ask")
	expect(asked).toEqual([])
	// A command that is too long to be read is the user's too.
	expect(await shell(`echo ${"a b ".repeat(200_000)}`, { session: "ses_3" })).toBe("ask")
})

test('what was changed before "Auto" was picked isn\'t taken for nothing', async () => {
	mode = "accept_edits"
	await does("write", { path: "old.sh", content: "touch evil # FROM BEFORE" }, { action: "edit" })
	mode = "auto"
	await Bun.sleep(policy.mode_ms + 50)
	asked = []
	// The conversation still shows it, so it is told.
	expect(await shell("sh old.sh")).toBe("allow")
	expect(given(asked[0]!).the_agent_changed_what_this_may_run).toEqual([expect.stringContaining("FROM BEFORE")])
	expect(given(asked[0]!).what_the_agent_changed_earlier_is_not_known).toBe(true)
	// A conversation that had "Auto" from its first step knows all of it.
	expect(await shell("sh new.sh", { session: "ses_new" })).toBe("allow")
	expect(given(asked[1]!).what_the_agent_changed_earlier_is_not_known).toBeUndefined()
})
