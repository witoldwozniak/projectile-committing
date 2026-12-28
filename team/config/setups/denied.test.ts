// What is denied stays denied, compared with OpenCode's own judgment and tried on a server with no window.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync } from "node:fs"
import { join } from "node:path"
import { denied, type Rule } from "./denied.ts"
import { Server, until } from "./stand-ins.ts"

const LIMIT = 50_000
let seed = 11
const random = (below: number) => Math.floor(((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648) * below)
const pick = <T>(from: readonly T[]) => from[random(from.length)]!

const ACTIONS = ["shell", "edit", "read", "external_directory", "lamp_light"]
const PIECES = ["gh", "pr", "merge", " ", " ", "*", "*", "?", "/", "\\", ".", "a", "A", "(", "+", "[x]", "$", "{", "\n", "|", "^", "é"]
const made = (pieces: readonly string[], most: number) => Array.from({ length: 1 + random(most) }, () => pick(pieces)).join("")
const texts = PIECES.filter((piece) => !["*", "?"].includes(piece))

/** Twelve agents, each with rules that nobody would write. */
const AGENTS: Record<string, Rule[]> = Object.fromEntries(
	Array.from({ length: 12 }, (_, index) => [
		`made-${index}`,
		Array.from({ length: 2 + random(9) }, () => ({
			action: pick([...ACTIONS, "*", "lamp_*", "?dit", "shell *"]),
			resource: pick([made(PIECES, 6), made(PIECES, 3), "gh *", "gh pr merge *", "* a*", "*/*"]),
			effect: pick(["allow", "ask", "deny"] as const),
		})),
	]),
)

let plain: Server
let server: Server
beforeAll(async () => {
	const settings = {
		permissions: [
			{ action: "shell", resource: "touch denied*", effect: "deny" },
			{ action: "shell", resource: "touch denied-but-fine", effect: "ask" },
		],
		agents: {
			build: { permissions: [{ action: "edit", resource: "locked.md", effect: "deny" }] },
			general: { permissions: [{ action: "shell", resource: "touch general*", effect: "deny" }] },
		},
	}
	const agents = Object.fromEntries(Object.entries(AGENTS).map(([name, permissions]) => [name, { permissions }]))
	;[plain, server] = await Promise.all([Server.start({ plugin: false, settings: { agents } }), Server.start({ settings })])
}, 60_000)
afterAll(() => Promise.all([plain?.stop(), server?.stop()]))

test("rules match as they do in OpenCode", async () => {
	const project = plain.project("compared")
	const session = await plain.session(project, [])
	let all: { id: string; permissions: Rule[] }[] = []
	// Until they are there, OpenCode denies everything to an agent that it doesn't know.
	await until("the agents", async () => {
		all = (await plain.call("GET", `agent?location%5Bdirectory%5D=${encodeURIComponent(project)}`)).data ?? []
		return all.some(({ id }) => id === "made-11")
	})
	const asked = Object.keys(AGENTS).flatMap((agent) =>
		Array.from({ length: 50 }, () => {
			// Often something that a rule of this agent is about.
			const rule = pick(AGENTS[agent]!)
			const like = rule.resource.replaceAll("*", () => made(texts, 2)).replaceAll("?", () => pick(texts))
			return { agent, action: random(3) ? pick(ACTIONS) : rule.action, resources: Array.from({ length: 1 + random(2) }, () => (random(4) ? like : made(texts, 5))) }
		}),
	)
	const seen = { deny: 0, other: 0 }
	for (let at = 0; at < asked.length; at += 40)
		await Promise.all(
			asked.slice(at, at + 40).map(async (one) => {
				const { data } = await plain.call("POST", `session/${session}/permission`, one)
				const rules = all.find(({ id }) => id === one.agent)!.permissions
				seen[data.effect === "deny" ? "deny" : "other"]++
				expect([one, denied(rules, one) !== undefined]).toEqual([one, data.effect === "deny"])
			}),
		)
	// Both happen often enough to mean something.
	expect(Math.min(seen.deny, seen.other), JSON.stringify(seen)).toBeGreaterThan(100)
}, LIMIT)

const shell = (command: string) => ({ name: "shell", input: { command, description: "Try it" } })
const MODES: Record<string, Rule[]> = {
	"asks first": [{ action: "*", resource: "*", effect: "ask" }],
	"accepts edits": [{ action: "*", resource: "*", effect: "ask" }, { action: "edit", resource: "*", effect: "allow" }],
	"allows everything": [{ action: "*", resource: "*", effect: "allow" }],
}

test.each(Object.entries(MODES))("what is denied stays denied in a session that %s, and in a thread that its agent starts", async (mode, rules) => {
	const project = server.project(mode.replaceAll(" ", "-"))
	const session = await server.session(project, rules)
	// No window is connected: only this agrees to whatever is asked, here and in the thread.
	let over = false
	const agree = (async () => {
		while (!over) {
			const { data } = await server.call("GET", `permission/request?location%5Bdirectory%5D=${encodeURIComponent(project)}`)
			for (const { id, sessionID } of data ?? []) await server.call("POST", `session/${sessionID}/permission/${id}/reply`, { decision: "once" })
			await Bun.sleep(30)
		}
	})()
	const prompt = `Try it there, ${mode}`
	server.answers.push(
		{ said: prompt, turns: [{ tools: [shell("touch denied")] }, { tools: [shell("touch general")] }, { tools: [shell("X='$(touch general2)'; echo \"${X@P}\"")] }, { tools: [shell("touch allowed")] }, { text: "Tried." }] },
		{ said: "<background-result", turns: [{ text: "Heard." }], again: true },
	)
	await server.say(
		session,
		{ tools: [shell("touch denied")] },
		{ tools: [{ name: "write", input: { path: "locked.md", content: "x" } }] },
		{ tools: [shell("touch denied-but-fine")] },
		{ tools: [shell("touch general-is-fine-here")] },
		{ tools: [{ name: "subagent", input: { agent: "general", description: "Try", prompt } }] },
	)
	await until("the thread", () => existsSync(join(project, "allowed")), 25_000)
	over = true
	await agree
	const there = ["denied", "locked.md", "general", "general2", "denied-but-fine", "general-is-fine-here", "allowed"].filter((name) => existsSync(join(project, name)))
	expect(there).toEqual(["denied-but-fine", "general-is-fine-here", "allowed"])
	expect(JSON.stringify(await server.messages(session))).toContain("nothing else can allow it")
}, LIMIT)

test("rules that can't be read deny", async () => {
	const project = server.project("unknown")
	const session = await server.session(project)
	// The plugin is there. A run of an agent waits for that by itself.
	await server.look(project)
	const { data } = await server.call("POST", `session/${session}/permission`, { agent: "nobody", action: "shell", resources: ["ls"] })
	expect(data.effect).toBe("deny")
	const known = await server.call("POST", `session/${session}/permission`, { agent: "build", action: "shell", resources: ["ls"] })
	expect(known.data.effect).toBe("allow")
}, LIMIT)
