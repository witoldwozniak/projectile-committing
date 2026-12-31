// The check alone, with a stand-in for all that is around it.

import { afterAll, beforeEach, expect, test } from "bun:test"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import type { Mode } from "../../tasks/modes.ts"
import type { Rule } from "../denied.ts"
import { Auto, type Call } from "./auto.ts"
import policy from "./policy.json"
import type { Message } from "./told.ts"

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
beforeEach(() => {
	parents = {}
	;[mode, asked, user] = ["auto", [], "Do it."]
	answer = async () => '{"verdict": "run", "why": "Fine."}'
	auto = new Auto({
		folder,
		mode: async () => mode,
		messages: async (): Promise<Message[]> => [{ id: user, type: "user", text: user, metadata: { "projectile-committing-by": "user" } }, { id: "msg_a", type: "assistant", model: { providerID: "p", id: "m" } }],
		parent: async (session) => parents[session],
		said: async (_, now) => now,
		changed: async (_, files) => files,
		ask: (prompt) => (asked.push(prompt), answer()),
		hide: (text) => text,
	})
})
const rule = (action: string, resource: string, effect: Rule["effect"]): Rule => ({ action, resource, effect })
/** A call of a tool from its beginning to its end, and what became of its question. */
async function does(tool: string, input: object, { action = tool, resources = ["x"], rules = [] as Rule[], session = "ses_1" } = {}) {
	const call: Call = { sessionID: session, messageID: "msg_a", id: `call_${++calls}`, tool, input }
	await auto.begins(call)
	const verdict = await auto.asked({ sessionID: session, action, resources, source: { messageID: call.messageID, id: call.id } }, rules)
	auto.ends(call)
	return verdict?.effect
}
const shell = (command: string, more = {}) => does("shell", { command }, { resources: [command], ...more })

test("a question that the settings or a role want stays the user's", async () => {
	for (const [own, action] of [[rule("shell", "gh release *", "ask"), "shell"], [rule("shell", "*", "ask"), "shell"], [rule("external_directory", "/data/*", "ask"), "external_directory"]] as const)
		expect([own, await does("shell", { command: "gh release create" }, { action, resources: action === "shell" ? ["gh release create"] : ["/data/x"], rules: [own] })]).toEqual([own, undefined])
	expect(asked).toEqual([])
	// What OpenCode's own roles ask about by themselves is no wish of the user.
	for (const own of [rule("*", "*", "ask"), rule("external_directory", "*", "ask"), rule("shell", "gh *", "ask")]) expect([own, await does("shell", { command: "touch a" }, { action: own.action === "external_directory" ? own.action : "shell", resources: ["touch a"], rules: [own] })]).toEqual([own, "allow"])
})

test("a yes is forgotten when a file that the command names changed by itself, or any file was changed with a tool", async () => {
	writeFileSync(join(folder, "run.sh"), "true")
	writeFileSync(join(folder, "package.json"), "{}")
	const again = async (command: string) => {
		const before = asked.length
		expect(await shell(command)).toBe("allow")
		return asked.length - before
	}
	expect([await again("sh run.sh"), await again("sh run.sh")]).toEqual([1, 0])
	writeFileSync(join(folder, "run.sh"), "false # and more")
	expect([await again("sh run.sh"), await again("sh run.sh")]).toEqual([1, 0])
	expect([await again("npm test"), await again("npm test")]).toEqual([1, 0])
	writeFileSync(join(folder, "package.json"), '{"scripts": {}}')
	expect([await again("npm test"), await again("npm test")]).toEqual([1, 0])
	// It runs what stands in files that it doesn't name.
	await does("edit", { path: "src/a.ts" }, { action: "nothing" })
	expect([await again("npm test"), await again("npm test")]).toEqual([1, 0])
	expect(await again("ls")).toBe(0)
	expect(await again("npm test")).toBe(0)
	user = "And now?"
	expect(await again("npm test")).toBe(1)
	const before = asked.length
	await shell("npm test", { session: "ses_2" })
	expect(asked.length).toBe(before + 1)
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
