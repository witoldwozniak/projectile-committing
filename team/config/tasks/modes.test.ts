import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { match, type Rule } from "../setups/denied.ts"
import { allows, END, granted, loosens, type Mode, MODES, modeOf, OFFERED, overlap, OWN, rules } from "./modes.ts"
import { policy } from "./policy.ts"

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

const PARTS = ["*", "?", "a", ".", "/", ".env", ".e", "env", "docs/", " "]
test("two patterns together fit exactly what each of them fits", () => {
	const next = numbers(5)
	const pick = <T>(all: readonly T[]) => all[Math.floor(next.next().value! * all.length)]!
	const some = (most: number, of = PARTS) => Array.from({ length: 1 + Math.floor(next.next().value! * most) }, () => pick(of)).join("")
	let both = 0
	for (let round = 0; round < 3000; round++) {
		const [one, other] = [some(4), some(4)]
		const together = overlap(one, other)
		if (!together) continue
		for (let look = 0; look < 30; look++) {
			// Mostly one that fits the first, or both.
			const from = look % 3 === 0 || together.length === 0 ? one : pick(together)
			const name = look % 10 === 9 ? some(6, PARTS.slice(2)) : from.replace(/[*?]/g, (sign) => (sign === "?" ? pick(["a", "."]) : next.next().value! < 0.5 ? "" : some(2, PARTS.slice(2))))
			const fits = match(name, one) && match(name, other)
			both += Number(fits)
			expect([one, other, name, together.some((pattern) => match(name, pattern))]).toEqual([one, other, name, fits])
		}
	}
	expect(both).toBeGreaterThan(1000)
	// One with very many ways to meet isn't worked out.
	expect(overlap("*a*b*c*d*e*f*", "*f*e*d*c*b*a*")).toBeUndefined()
})

test("the window writes the same rules", async () => {
	const examples = await Bun.file(new URL("../../../format/modes.json", import.meta.url)).json()
	expect(examples.length).toBeGreaterThan(5)
	for (const { mode, agent, rules: written } of examples) expect([mode, agent, rules(mode, agent)]).toEqual([mode, agent, written])
})

test("a role that may edit only some places edits there as the mode says, and nowhere else", () => {
	const agents = (...places: string[]) => [rule("edit", "*", "deny"), ...places.map((place) => rule("edit", place, "allow"))]
	const says = (mode: Mode, places: string[], file: string, action = "edit") => decide([...agents(...places).map((one) => ({ ...one, action })), ...rules(mode, agents(...places).map((one) => ({ ...one, action })))], action, file)
	for (const action of ["edit", "read"]) {
		for (const [places, free, asks] of [
			[["docs/*"], ["docs/a", "docs/deep/b", "docs/.env.example"], ["docs/.env", "docs/deep/app.env", "docs/.env.local"]],
			[["*.md"], ["a.md", "docs/b.md"], ["a.env.md"]],
			[["docs/a.txt", "conf/.env"], ["docs/a.txt"], ["conf/.env"]],
			[["*env*"], ["environment"], ["a.env", ".env.local"]],
			[["conf.e*"], ["conf.exe"], ["conf.env"]],
			[["*"], ["a"], [".env"]],
		] as const) {
			for (const file of free) expect([action, places, file, says("accept_edits", [...places], file, action)]).toEqual([action, places, file, "allow"])
			for (const file of asks) expect([action, places, file, says("accept_edits", [...places], file, action)]).toEqual([action, places, file, "ask"])
			// "Ask first" reads as "accept edits" does, and asks about every change.
			for (const file of free) expect([action, places, file, says("ask_first", [...places], file, action)]).toEqual([action, places, file, action === "read" ? "allow" : "ask"])
			for (const file of asks) expect([action, places, file, says("ask_first", [...places], file, action)]).toEqual([action, places, file, "ask"])
			for (const file of [...free, ...asks]) expect(says("full_access", [...places], file, action)).toBe("allow")
		}
		for (const mode of MODES) for (const file of ["src/a", ".env", "src/.env", ".env.example", "docs"]) expect([mode, file, says(mode, ["docs/*"], file, action)]).toEqual([mode, file, "deny"])
	}
})

test("files from which Git or OpenCode runs something ask before a change, and are free to read, but for the settings of Git", () => {
	for (const mode of ["ask_first", "accept_edits"] as const) {
		for (const file of [".git", ".git/config", ".git/hooks/pre-commit", "sub/.git", "sub/.git/config", "/elsewhere/.git/config", ".opencode/plugins/a.ts", "sub/.opencode/x", "opencode.json", "sub/opencode.jsonc", ".claude/settings.json", ".agents/skills/a/SKILL.md"]) {
			expect([mode, file, allows(mode, [], "edit", [file]), allows(mode, [], "read", [file])]).toEqual([mode, file, false, !file.endsWith("config")])
			expect([mode, file, allows(mode, [], "edit", ["src/a.ts", file])]).toEqual([mode, file, false])
		}
		for (const file of [".git/modules/sub/config", ".git/worktrees/one/config.worktree", "bare.git/config"]) expect([mode, file, allows(mode, [], "read", [file])]).toEqual([mode, file, false])
		for (const file of [".git/HEAD", ".git/logs/HEAD", "git/config", "config"]) expect([mode, file, allows(mode, [], "read", [file])]).toEqual([mode, file, true])
		for (const file of [".gitignore", ".github/a.yml", "src/a.ts"]) expect([mode, file, allows(mode, [], "edit", [file])]).toEqual([mode, file, mode === "accept_edits"])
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
			// Without a mode the settings hold, and only the first mode can keep to them.
			if (own === undefined) expect([undefined, "ask_first"]).toContain(grant.mode)
			else {
				expect(grant.mode).toBe(asked ?? own)
				for (const action of ACTIONS) expect(STRICT.indexOf(decide(OWN[grant.mode!], action, "a"))).toBeGreaterThanOrEqual(STRICT.indexOf(decide(OWN[own], action, "a")))
			}
		}
	expect("refused" in granted("full_access", undefined)).toBe(true)
	// "Auto" can't be asked for until it is complete, whoever asks. A conversation that has it hands it on.
	for (const own of all) expect([own, "refused" in granted("auto", own)]).toEqual([own, true])
	expect(granted(undefined, "auto")).toEqual({ mode: "auto" })
	expect("refused" in granted("accept_edits", "ask_first")).toBe(true)
})

test("the first mode is only milder than settings that ask about looking", () => {
	const roles = [
		[],
		[rule("*", "*", "allow"), rule("external_directory", "*", "ask"), rule("read", "*.env", "ask"), rule("read", "*.env.*", "ask"), rule("read", "*.env.example", "allow")],
	]
	const [nothing, usual] = roles as [Rule[], Rule[]]
	expect(loosens(usual)).toBe(false)
	expect(loosens([...usual, rule("shell", "gh pr merge *", "deny"), rule("task_start", "*", "deny"), rule("task_start", "builder", "allow"), rule("edit", "*", "deny")])).toBe(false)
	expect(loosens([...usual, rule("read", "*.env*", "deny"), rule("*", "secret*", "deny")])).toBe(false)
	// Nobody said anything, and OpenCode asks then.
	expect(loosens(nothing)).toBe(true)
	for (const own of [rule("read", "*", "ask"), rule("read", "diary/*", "ask"), rule("grep", "*", "ask"), rule("*", "*", "ask")]) expect([own, loosens([...usual, own])]).toEqual([own, true])
	// Whatever the rules are: when it says no, nothing is freer.
	const next = numbers(13)
	const pick = <T>(all: readonly T[]) => all[Math.floor(next.next().value! * all.length)]!
	let kept = 0
	for (let round = 0; round < 5000; round++) {
		const more = Array.from({ length: Math.floor(next.next().value! * 5) }, () => rule(pick(["read", "grep", "glob", "edit", "*"]), pick(["*", "a", "b*", "bc", "*.env"]), pick(["allow", "ask", "deny"] as const)))
		const agents = [...usual, ...more]
		if (loosens(agents)) continue
		kept++
		for (const action of ["read", "grep", "glob", "edit", "shell"])
			for (const resource of ["a", "bc", "x.env", "other"]) expect([agents, action, resource, STRICT.indexOf(decide([...agents, ...rules("ask_first", agents)], action, resource)) >= STRICT.indexOf(decide(agents, action, resource))]).toEqual([agents, action, resource, true])
	}
	expect(kept).toBeGreaterThan(1000)
	// It only computes, for some seconds, and for longer beside a build.
}, 30_000)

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
	for (const action of ["read", "glob", "grep"]) expect([action, allows("ask_first", [], action, ["src/a.ts"])]).toEqual([action, true])
	for (const action of ["edit", "shell", "webfetch", "external_directory", "something_new"]) expect([action, allows("ask_first", [], action, ["src/a.ts"])]).toEqual([action, false])
	for (const file of [".env", "app/.env", ".env.local"]) expect([file, allows("ask_first", [], "read", ["src/a.ts", file])]).toEqual([file, false])
	for (const action of ["read", "edit"]) {
		expect(allows("accept_edits", [], action, ["src/a.ts", ".env.example"])).toBe(true)
		for (const file of [".env", "app/.env", ".env.local"]) expect([action, file, allows("accept_edits", [], action, ["src/a.ts", file])]).toEqual([action, file, false])
	}
	expect(allows("accept_edits", [], "external_directory", ["/etc/*"])).toBe(false)
	expect(allows("full_access", [], "edit", [])).toBe(false)
})

test("a ready-made task can have only a permission that somebody can pick", async () => {
	const { options } = (JSON.parse(readFileSync(join(import.meta.dir, "../opencode.json"), "utf8")).plugins as { package: string; options: Record<string, any> }[]).find((plugin) => plugin.package === "./tasks")!
	const ready = (permissions: string) => ({ ...options, ready: { ...options.ready, builder: { ...options.ready.builder, permissions } } })
	for (const mode of OFFERED) expect(policy(ready(mode)).ready.builder?.permissions).toBe(mode)
	expect(OFFERED).not.toContain("auto")
	for (const mode of ["auto", "anything"]) expect(() => policy(ready(mode))).toThrow('"permissions" of "builder" is one of ask_first, accept_edits, full_access')
})
