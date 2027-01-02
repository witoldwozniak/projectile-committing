// What each role may do, as OpenCode itself understands the files in this folder.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { TestServer } from "./test-server.ts"

interface Rule {
	action: string
	resource: string
	effect: "allow" | "ask" | "deny"
}

const roles = new Map<string, Rule[]>()
let server: TestServer

beforeAll(async () => {
	server = await TestServer.start()
	for (const agent of await server.list("agent")) roles.set(agent.id, agent.permissions)
}, 40_000)

afterAll(() => server?.stop())

/** The last rule that matches decides. `*` stands for anything, and a pattern that ends in " *" also matches without it. */
function may(role: string, action: string, resource: string) {
	const matches = (pattern: string, value: string) => {
		const escaped = pattern.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replaceAll("*", ".*")
		return new RegExp(`^${escaped.replace(/ \.\*$/, "( .*)?")}$`, "s").test(value)
	}
	const rules = roles.get(role)
	if (!rules) throw new Error(`No role ${role}`)
	return rules.findLast((rule) => matches(rule.action, action) && matches(rule.resource, resource))?.effect === "allow"
}

test("a test has no model that somebody else runs", async () => {
	expect((await server.list("model")).map(({ providerID, id }) => `${providerID}/${id}`)).toEqual([])
})

test("only the reviewer approves and only the coordinator merges", () => {
	const allowed = (action: string) => [...roles.keys()].filter((role) => may(role, action, "7"))
	expect(allowed("review_pull")).toEqual(["reviewer"])
	expect(allowed("merge_pull")).toEqual(["coordinator"])
	// It answers in the chats beside the Coordinator, and only the settings hold it.
	expect(roles.has("build")).toBe(true)
})

test("each role has a canvas of its own", () => {
	for (const role of ["coordinator", "builder", "reviewer"])
		for (const tool of ["canvas_show", "canvas_close", "canvas_look", "canvas_read"])
			expect([role, tool, may(role, tool, "*")]).toEqual([role, tool, true])
})

test("only the coordinator starts tasks, and only for the two roles that are ready", () => {
	const allowed = (action: string, resource: string) => [...roles.keys()].filter((role) => may(role, action, resource))
	for (const role of ["builder", "reviewer"]) expect(allowed("task_start", role)).toEqual(["coordinator"])
	for (const role of ["coordinator", "general", "build"]) expect(allowed("task_start", role)).toEqual([])
	for (const tool of ["task_go_on", "task_undo", "project_report", "usage_look"]) expect(allowed(tool, "*")).toEqual(["coordinator"])
	for (const role of ["coordinator", "builder", "reviewer"]) for (const tool of ["task_list", "message_send"]) expect([role, tool, may(role, tool, "*")]).toEqual([role, tool, true])
	for (const role of ["builder", "reviewer"]) expect([role, may(role, "task_end", "*")]).toEqual([role, true])
})

test("only the builder changes files, and it hands no work on", () => {
	expect(["coordinator", "builder", "reviewer"].map((role) => may(role, "edit", "src/main.rs"))).toEqual([false, true, false])
	expect(may("builder", "subagent", "reviewer")).toBe(false)
	// What the coordinator hands out is a task, so that the user sees it.
	expect(may("coordinator", "subagent", "builder")).toBe(false)
})

test.each(["coordinator", "reviewer"])("the shell of the %s reads and doesn't write", (role) => {
	for (const command of ["git status", "git log --oneline -5", "gh pr view 7 --json title", "git show HEAD:README.md"])
		expect([command, may(role, "shell", command)]).toEqual([command, true])
	for (const command of ["git log -1 > README.md", "git show HEAD --output=x", "git log --outp=x", "git push", "touch x"])
		expect([command, may(role, "shell", command)]).toEqual([command, false])
})

test("the builder pushes branches, not main, and doesn't merge", () => {
	for (const command of [
		"git push -u origin fix-main-menu",
		'gh pr create --title "Follow the 2.6.7 release" --body "Shortens the pr merge wait.\n\nThe pr review stays."',
		'gh pr comment 7 --body "I left it: the release build needs it."',
		"cargo test",
	])
		expect([command, may("builder", "shell", command)]).toEqual([command, true])
	for (const command of [
		"git push origin main",
		"git push origin main --force",
		"git push origin HEAD:main",
		"git push origin HEAD:refs/heads/main",
		"git push --tags",
		"gh pr merge 7 --squash",
		"gh -R own/repo pr merge 7",
		"gh pr -R own/repo merge 7",
		"gh pr review 7 --approve",
		"gh release create v1",
	])
		expect([command, may("builder", "shell", command)]).toEqual([command, false])
})
