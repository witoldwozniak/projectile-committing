import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { match, type Rule } from "../setups/denied.ts"
import { allows, END, granted, type Mode, MODES, modeOf, OWN, rules } from "./modes.ts"

const rule = (action: string, resource: string, effect: Rule["effect"]): Rule => ({ action, resource, effect })
const decide = (all: readonly Rule[], action: string, resource: string) => all.findLast((one) => match(action, one.action) && match(resource, one.resource))?.effect ?? "ask"
const STRICT = ["allow", "ask", "deny"]

test("the modes are those of the window", () => {
	const source = readFileSync(join(import.meta.dir, "../../../crates/opencode/src/permissions.rs"), "utf8")
	for (const mode of MODES) {
		const [, body] = new RegExp(`const ${mode.toUpperCase()}: Rules =\\s*&\\[([\\s\\S]*?)\\];`).exec(source)!
		const theirs = [...body!.matchAll(/\((\w+|"[^"]*"), (\w+|"[^"]*"), "(\w+)"\)/g)].map(([, action, resource, effect]) => rule(plain(action!), plain(resource!), effect as Rule["effect"]))
		expect([mode, theirs]).toEqual([mode, OWN[mode]])
	}
	expect(source).toContain('const MODE: &str = "projectile-committing-mode"')
	// Without the end of our rules, the window would deny again what a role denies before it allows some of it.
	expect(source).toContain(`const WHOSE: &str = "${END.action}"`)
	expect(source).toContain(`const END: &str = "${END.resource}"`)
	expect(source).toContain('own(mode).into_iter().chain(denied(mode, agents)).chain([rule(WHOSE, END, "deny")])')
	expect(rules("ask_first", []).at(-1)).toEqual(END)
})
const plain = (word: string) => (word === "ALL" ? "*" : word.replaceAll('"', ""))

const ACTIONS = ["edit", "read", "shell", "task_start", "external_directory"]
const RESOURCES = ["*", "a", "b*", "bc", "git push *"]

/** The same numbers with every run, so that a failure can be looked at. */
function* numbers(seed: number) {
	for (;;) yield (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648
}

test("whatever an agent may not do stays denied in every mode", () => {
	const next = numbers(7)
	const pick = <T>(all: readonly T[]) => all[Math.floor(next.next().value! * all.length)]!
	for (let round = 0; round < 3000; round++) {
		const agents = Array.from({ length: 1 + Math.floor(next.next().value! * 6) }, () => rule(pick([...ACTIONS, "*"]), pick(RESOURCES), pick(["allow", "ask", "deny"] as const)))
		for (const mode of MODES)
			for (const action of ACTIONS)
				for (const resource of ["a", "bc", "git push x"])
					if (decide(agents, action, resource) === "deny") expect([mode, action, resource, agents, decide([...agents, ...rules(mode, agents)], action, resource)]).toEqual([mode, action, resource, agents, "deny"])
	}
})

test("no agent can give more than its own session has", () => {
	const all: (Mode | undefined)[] = [undefined, ...MODES]
	for (const own of all)
		for (const asked of all) {
			const grant = granted(asked, own)
			if ("refused" in grant) {
				expect(grant.refused).not.toBe("")
				continue
			}
			// Without a mode the settings hold, and only the first mode is never milder than they are.
			if (own === undefined) expect([undefined, "ask_first"]).toContain(grant.mode)
			else {
				expect(grant.mode).toBe(asked ?? own)
				for (const action of ACTIONS) expect(STRICT.indexOf(decide(OWN[grant.mode!], action, "a"))).toBeGreaterThanOrEqual(STRICT.indexOf(decide(OWN[own], action, "a")))
			}
		}
	expect("refused" in granted("full_access", undefined)).toBe(true)
	expect("refused" in granted("accept_edits", "ask_first")).toBe(true)
})

test("a mode that can't be read is the strictest one", () => {
	expect([modeOf(undefined), modeOf({}), modeOf({ "projectile-committing-mode": "full_access" }), modeOf({ "projectile-committing-mode": "all of it" }), modeOf({ "projectile-committing-mode": 7 })]).toEqual([undefined, undefined, "full_access", "ask_first", "ask_first"])
})

test("a lower mode allows by itself what a session of that mode may do, and nothing that the agent may not", () => {
	const next = numbers(11)
	const pick = <T>(all: readonly T[]) => all[Math.floor(next.next().value! * all.length)]!
	for (let round = 0; round < 2000; round++) {
		const agents = Array.from({ length: Math.floor(next.next().value! * 5) }, () => rule(pick([...ACTIONS, "*"]), pick(RESOURCES), pick(["allow", "ask", "deny"] as const)))
		const [mode, action, resource] = [pick(MODES), pick(ACTIONS), pick(["a", "bc", "git push x"])]
		expect(allows(mode, agents, action, [resource])).toBe(decide([...agents, ...rules(mode, agents)], action, resource) === "allow")
		if (decide(agents, action, resource) === "deny") expect(allows(mode, agents, action, ["a", resource])).toBe(false)
	}
	expect(allows("accept_edits", [], "read", ["src/a.ts"])).toBe(true)
	for (const action of ["read", "edit"]) {
		expect(allows("accept_edits", [], action, ["src/a.ts", ".env.example"])).toBe(true)
		for (const file of [".env", "app/.env", ".env.local"]) expect([action, file, allows("accept_edits", [], action, ["src/a.ts", file])]).toEqual([action, file, false])
	}
	expect(allows("accept_edits", [], "external_directory", ["/etc/*"])).toBe(false)
	expect(allows("full_access", [], "edit", [])).toBe(false)
})
