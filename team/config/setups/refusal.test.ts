// What an agent reads when a rule refuses it, on OpenCode itself with the team's own roles, and that nothing else changed.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { MODES, rules as modeRules } from "../tasks/modes.ts"
import type { Rule } from "./denied.ts"
import { explain } from "./refusal.ts"
import { Server, until } from "./stand-ins.ts"

const LIMIT = 60_000
const { permissions } = JSON.parse(readFileSync(join(import.meta.dir, "../opencode.json"), "utf8")) as { permissions: Rule[] }
const EXAMPLE = "git fetch origin; git log origin/main -1; git grep -n x origin/main -- some/file; git show origin/main:README.md | grep -n check"

/** One is OpenCode as it comes, with the same roles. */
let plain: Server
let server: Server
beforeAll(async () => {
	const settings = { settings: { permissions }, agents: join(import.meta.dir, "../agents") }
	;[plain, server] = await Promise.all([Server.start({ ...settings, plugin: false }), Server.start(settings)])
}, 60_000)
afterAll(() => Promise.all([plain?.stop(), server?.stop()]))

const refusal = (output: string): string | undefined => {
	const { status, error } = JSON.parse(output)
	return status === "error" && error.type === "permission.rejected" ? error.message : undefined
}
const use = async (session: string, name: string, input: object) => {
	await server.say(session, { tools: [{ name, input }] })
	return refusal((await server.outcome(session)).output)
}

test("the Coordinator learns which parts aren't on its list, and what is", async () => {
	const session = await server.session(server.project("example"), [], "coordinator")
	expect(refusal((await server.shell(session, EXAMPLE)).output)).toBe(
		"Permission denied: shell. The rules for you refused this, not the user, and nothing of it ran. " +
			"Not on the list of what you may run: `git grep -n x origin/main -- some/file`, `grep -n check`. " +
			"On the list: `git status *`, `git log *`, `gh pr view *`, `gh pr list *`, `git show *`, `git fetch origin`. " +
			"Forbidden in these too: `*>*`, `*--ou*`. `*` stands for any text.",
	)
	// The agent reads the same.
	expect(server.seen()).toContain("Not on the list of what you may run: `git grep -n x origin/main -- some/file`, `grep -n check`.")
}, LIMIT)

test("a rule that forbids something is named, and is told from what only isn't on the list", async () => {
	const project = server.project("forbidden")
	const session = await server.session(project, [], "coordinator")
	const both = refusal((await server.shell(session, "git log -1 > lamps.txt; touch lamps.txt")).output)
	expect(both).toContain("The rule `*>*` forbids `git log -1 > lamps.txt`. Not on the list of what you may run: `touch lamps.txt`.")
	expect(existsSync(join(project, "lamps.txt"))).toBe(false)
	// Whoever may do all but some things has no list.
	const builder = await server.session(project, [{ action: "*", resource: "*", effect: "allow" }, ...permissions], "builder")
	expect(refusal((await server.shell(builder, "git status && git tag v1")).output)).toBe(
		"Permission denied: shell. The rules for you refused this, not the user, and nothing of it ran. The rule `git tag *` forbids `git tag v1`.",
	)
}, LIMIT)

test("a Worker learns the same in each permission mode", async () => {
	const project = server.project("modes")
	let own: Rule[] | undefined
	await until("the roles", async () => {
		const { data } = await server.call("GET", `agent?location%5Bdirectory%5D=${encodeURIComponent(project)}`)
		return (own = data?.find(({ id }: { id: string }) => id === "reviewer")?.permissions) !== undefined
	})
	const names = "`git status *`, `git log *`, `git show *`, `git diff *`, `gh pr view *`, `gh pr diff *`"
	for (const mode of MODES) {
		const session = await server.session(project, modeRules(mode, own!), "reviewer")
		const list = mode === "full_access" ? `On the list: ${names}.` : `On the list, but the user is asked: ${names}.`
		expect([mode, refusal((await server.shell(session, "git log -1 | head")).output)]).toEqual([
			mode,
			`Permission denied: shell. The rules for you refused this, not the user, and nothing of it ran. Not on the list of what you may run: \`head\`. ${list} Forbidden in these too: \`*>*\`, \`*--ou*\`. \`*\` stands for any text.`,
		])
	}
}, LIMIT)

test("other tools say it too, and a program in code mode hears it", async () => {
	const project = server.project("tools", { ".env": "LAMP=lit-4711\n" })
	const session = await server.session(project, [], "coordinator")
	const read = await use(session, "read", { path: ".env" })
	expect(read).toStartWith("Permission denied: read. The rules for you refused this, not the user. The rule `*.env*` forbids `")
	expect(read).not.toContain("lit-4711")
	expect(await use(session, "read", { path: "/etc/hostname" })).toContain("Permission denied: external_directory. The rules for you refused this, not the user. Not on the list of what you may do: `/etc/*`.")
	const free = await server.session(project, [{ action: "*", resource: "*", effect: "allow" }, ...permissions], "builder")
	await server.say(free, { tools: [{ name: "execute", input: { code: 'return await tools.shell({ command: "git tag v1" })' } }] })
	expect((await server.outcome(free)).output).toContain("The rule `git tag *` forbids `git tag v1`.")
}, LIMIT)

test("what the user declined doesn't read like a rule", async () => {
	const project = server.project("declined")
	for (const message of [undefined, "Permission denied: shell"]) {
		const session = await server.session(project, [{ action: "shell", resource: "*", effect: "ask" }], "builder")
		await server.say(session, { tools: [{ name: "shell", input: { command: "touch lamp", description: "Try it" } }] })
		let asked: { id: string } | undefined
		await until("the question", async () => (asked = (await server.call("GET", `session/${session}/permission`)).data[0]) !== undefined)
		await server.call("POST", `session/${session}/permission/${asked!.id}/reply`, { decision: "reject", ...(message && { message }) })
		let state: any
		await until("the answer", async () => {
			state = (await server.messages(session)).flatMap(({ content }) => content ?? []).findLast(({ type }) => type === "tool")?.state
			return state?.status === "error"
		})
		// To the letter what OpenCode or the user said.
		expect(state.error.message).toBe(message ?? "The user declined this tool call")
	}
	expect(existsSync(join(project, "lamp"))).toBe(false)
}, LIMIT)

const COMMANDS = {
	coordinator: { runs: ["git status --short", "git log -1", "git show HEAD:README.md", "gh pr view 7 --json title", "gh pr list", "git log -1; git status"], refused: [EXAMPLE, "git grep x", "git log -1 | head", "git log -1 > a", "git log -1 2>&1", "git show HEAD --output=a", "git fetch origin main", "gh pr merge 7", "git push", "touch a", "cd . && ls"] },
	reviewer: { runs: ["git status", "git log -1", "git diff HEAD", "gh pr diff 7", "gh pr view 7"], refused: ["git fetch origin", "gh pr list", "gh pr review 7 --approve", "git diff HEAD > a", "git diff HEAD --output a", "cat README.md", "git show HEAD | cat"] },
	builder: { runs: ["git status", "echo a > a", "git grep Lamps; echo", "cat README.md | head -1", "gh pr view 7"], refused: ["git tag v1", "git push origin main", "gh pr merge 7", "gh release create v1", "echo a; gh pr review 7 --approve"] },
}

test("no role may do more or less than OpenCode by itself lets it", async () => {
	// Side by side, because one after the other takes long.
	await Promise.all(Object.entries(COMMANDS).flatMap(([role, { runs, refused }]) => {
		// The builder's own rules leave the rest to the conversation's.
		const rules = role === "builder" ? [{ action: "*", resource: "*", effect: "allow" }, ...permissions] : []
		const projects = [plain, server].map((one) => one.project(`same-${role}`))
		return [runs, refused].map(async (commands) => {
			const isRefused = commands === refused
			const [before, now] = await Promise.all([plain.session(projects[0]!, rules, role), server.session(projects[1]!, rules, role)])
			for (const command of commands) {
				const [a, b] = await Promise.all([plain.shell(before, command), server.shell(now, command)])
				expect([role, command, a.asks, refusal(a.output)]).toEqual([role, command, undefined, isRefused ? "Permission denied: shell" : undefined])
				expect([role, command, b.asks, refusal(b.output)]).toEqual([role, command, undefined, isRefused ? expect.stringMatching(/^Permission denied: shell\. The rules for you refused this, not the user/) : undefined])
				if (!isRefused) expect([role, command, JSON.parse(b.output).status]).toEqual([role, command, "completed"])
			}
		})
	}))
}, LIMIT)

const rule = (resource: string, effect: Rule["effect"], action = "shell"): Rule => ({ action, resource, effect })
const LIST = [rule("*", "deny", "*"), rule("git log *", "allow")]
/** What is said when OpenCode refuses `resources` by `rules`. */
function said(resources: string[], rules: Rule[], more: object = {}, message = "Permission denied: shell", hide?: (text: string) => string) {
	const inner = { _tag: "Permission.BlockedError", permission: "shell", resources, rules, ...more } as { reason?: string }
	const error = { message, error: inner }
	explain(error, "shell", hide)
	// OpenCode reads the inner one.
	if (error.message !== message) expect(inner.reason).toBe(error.message)
	return error.message
}

test("where the reason isn't certain, OpenCode's words stay", () => {
	const same = "Permission denied: shell"
	expect(said(["ls"], LIST)).not.toBe(same)
	// These rules don't refuse it, so something else did.
	expect(said(["git log -1"], LIST)).toBe(same)
	expect(said([], LIST)).toBe(same)
	expect(said(["ls"], LIST, { reason: "The user's policy" }, "The user's policy")).toBe("The user's policy")
	expect(said(["ls"], LIST, { _tag: "Permission.CorrectedError" })).toBe(same)
	expect(said(["ls"], LIST, { rules: undefined })).toBe(same)
	for (const error of [undefined, null, "Permission denied: shell", new Error(same)]) {
		const outer = { message: same, error }
		explain(outer, "shell")
		expect(outer.message).toBe(same)
	}
})

test("the list is what holds in the end", () => {
	expect(said(["ls"], [rule("git show *", "allow"), ...LIST, rule("git log *", "ask"), rule("git status", "allow"), rule("git diff *", "allow"), rule("git d*", "deny")])).toEndWith(
		"`ls`. On the list: `git status`. On the list, but the user is asked: `git log *`. Forbidden in these too: `git d*`. `*` stands for any text.",
	)
	expect(said(["ls"], [rule("*", "deny")])).toEndWith("They allow no `shell` at all.")
})

test("what is long is cut, stands in one line, and shows no part of a secret", () => {
	const secret = "lamp-oil-4711"
	const long = said([`a\n${"x".repeat(192)}${secret}`, ...Array.from({ length: 9 }, (_, at) => `b${at}`)], LIST, {}, undefined, (text) => text.replaceAll(secret, "[hidden]"))
	expect(long).toContain(" and 4 more.")
	expect(long).not.toContain("\n")
	expect(long).not.toContain("lamp")
})
