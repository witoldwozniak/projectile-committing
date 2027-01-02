import { afterEach, beforeEach, expect, test } from "bun:test"
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Reach, reaches } from "./judge.ts"
import { Kept, markOf, stricter } from "./kept.ts"
import { AGENTS_TOKEN, holds, type Setups, understood } from "./setup.ts"

let folder: string
beforeEach(() => void (folder = mkdtempSync(join(tmpdir(), "projectile-committing-kept-"))))
afterEach(() => rmSync(folder, { recursive: true, force: true }))

const at = (name: string) => join(folder, name)
const put = (setups: unknown, name = "setups.json") => writeFileSync(at(name), typeof setups === "string" ? setups : JSON.stringify(setups))
const there = (name = "setups.json") => JSON.parse(readFileSync(at(name), "utf8"))
const gh = (reach: string) => ({ general: { tools: { gh: reach } } })

/** What OpenCode keeps for the plugin. It outlives the server. */
const storage = () => {
	const all = new Map<string, unknown>()
	return { get: async (key: string) => all.get(key), set: async (key: string, value: unknown) => void all.set(key, structuredClone(value)) }
}
/** The plugin in a new server. */
async function server(keeps = storage()) {
	const kept = new Kept(at("setups.json"))
	await kept.begin(keeps)
	const far = () => kept.setups().general.tools.gh
	return { kept, keeps, far, set: (setups: unknown) => kept.take(keeps, there(), setups) }
}

test("before it was read, nothing counts", () => {
	expect(() => new Kept(at("setups.json")).setups()).toThrow("wasn't read yet")
})

test("a file from before is taken over at the first start, and there needn't be one", async () => {
	expect((await server()).far()).toBeUndefined()
	expect(statSync(at("setups.json")).mode & 0o777).toBe(0o600)
	put(gh("never"))
	put(gh("never"), "setups.last.json")
	expect((await server()).far()).toBe("never")
	expect(readdirSync(folder).sort()).toEqual(["setups.json", "setups.last.json"])
})

/** `format/setups.json` is, to the letter, what the window wrote before the plugin did. */
test("the setup that the user has already counts whole at the first start, and nothing is asked", async () => {
	const before = readFileSync(join(import.meta.dir, "../../../format/setups.json"), "utf8")
	for (const copy of [true, false]) {
		put(before)
		if (copy) put(before, "setups.last.json")
		const { kept } = await server()
		for (const home of ["/work/lighthouse", "/elsewhere"]) expect(kept.of(home)).toEqual(holds(understood(JSON.parse(before), ""), home))
		expect(readdirSync(folder).sort()).toEqual(["setups.json", "setups.last.json"])
		// And in the start after that.
		for (const name of readdirSync(folder)) rmSync(at(name))
	}
})

test("a program that writes the file and the storage while the server runs changes neither for the next start", async () => {
	const { kept, keeps, set } = await server()
	await set(gh("never"))
	put(gh("freely"))
	await keeps.set("setup", { mine: understood(gh("freely"), ""), envrcs: { "/a/.envrc": markOf("x") } })
	await Bun.sleep(1000)
	await kept.look(keeps)
	const next = await server(keeps)
	expect([next.far(), next.kept.allows("/a/.envrc", Buffer.from("x")), there().general.tools.gh]).toEqual(["never", false, "never"])
	put({ ...gh("never"), agents_token: "pass://Other/agents/token" })
	expect([next.kept.setups().agents_token, (await server(keeps)).kept.setups().agents_token]).toEqual([AGENTS_TOKEN, AGENTS_TOKEN])
})

test("while the server runs, only the window changes what counts", async () => {
	const { kept, keeps, far, set } = await server()
	await set(gh("never"))
	const { version } = kept
	put(gh("freely"))
	put(gh("freely"), "setups.last.json")
	expect(far()).toBe("never")
	await kept.look(keeps)
	expect([far(), there().general.tools.gh, there("setups.last.json").general.tools.gh, there("setups.outside.json")]).toEqual(["never", "never", "never", gh("freely")])
	expect(kept.version).toBeGreaterThan(version)
	// One that is gone is written again, and so is what waits for an answer.
	for (const name of ["setups.json", "setups.last.json", "setups.outside.json"]) rmSync(at(name))
	await kept.look(keeps)
	expect(readdirSync(folder).sort()).toEqual(["setups.json", "setups.last.json", "setups.outside.json"])
	// A mistake is no reason to stop.
	put("{ hunter2")
	await kept.look(keeps)
	expect([far(), readFileSync(at("setups.outside.json"), "utf8")]).toEqual(["never", "{ hunter2"])
	await kept.leave(keeps)
	expect([far(), existsSync(at("setups.outside.json"))]).toEqual(["never", false])
	// The same in other words is no change.
	put(JSON.stringify({ ...gh("never"), projects: { "/a": {} } }, null, 4))
	await kept.look(keeps)
	expect(existsSync(at("setups.outside.json"))).toBe(false)
})

test("what something else wrote counts once the user takes it over", async () => {
	const { kept, keeps, far, set } = await server()
	await set(gh("never"))
	put(gh("freely"))
	await kept.look(keeps)
	await set(there("setups.outside.json"))
	expect([far(), existsSync(at("setups.outside.json")), (await server(keeps)).far()]).toEqual(["freely", false, "freely"])
})

test("when the file was changed while no server ran, the stricter of both counts until the user answers", async () => {
	const first = await server()
	await first.set({ general: { tools: { gh: "never", cf: "freely" }, secrets: { A: "pass://a/b/c", B: "pass://a/b/d" } } })
	// Both files, as a script would.
	for (const name of ["setups.json", "setups.last.json"]) put({ general: { tools: { gh: "freely", cf: "always_ask" }, secrets: { A: "pass://x/y/z", B: "pass://a/b/d", C: "pass://a/b/e" } } }, name)
	const second = await server(first.keeps)
	const { tools, secrets } = second.kept.setups().general
	expect([tools, secrets]).toEqual([{ gh: "never", cf: "always_ask" }, { B: "pass://a/b/d" }])
	expect([there().general.tools, there("setups.last.json").general.tools, there("setups.outside.json").general.tools]).toEqual([tools, { gh: "never", cf: "freely" }, { gh: "freely", cf: "always_ask" }])
	// It waits for the answer over another start.
	const third = await server(first.keeps)
	expect(third.kept.setups().general.tools).toEqual(tools)
	expect(existsSync(at("setups.outside.json"))).toBe(true)
	await third.kept.leave(first.keeps)
	expect(third.kept.setups().general).toMatchObject({ tools: { gh: "never", cf: "freely" }, secrets: { A: "pass://a/b/c", B: "pass://a/b/d" } })
	expect(there("setups.last.json")).toEqual(there())
})

test("a file that can't be read at the start changes nothing, and without anything from before it stops agents", async () => {
	const { keeps, set } = await server()
	await set(gh("never"))
	put('{"general": {"secrets": {"A": "hunter2"}}}')
	expect((await server(keeps)).far()).toBe("never")
	expect(readFileSync(at("setups.outside.json"), "utf8")).toContain("hunter2")
	rmSync(folder, { recursive: true })
	folder = mkdtempSync(join(tmpdir(), "projectile-committing-kept-"))
	put("{ hunter2")
	const { kept, keeps: others, far } = await server()
	expect(() => kept.setups()).toThrow("has a mistake in it")
	await kept.look(others)
	expect(() => kept.setups()).toThrow("has a mistake in it")
	expect(readFileSync(at("setups.json"), "utf8")).toBe("{ hunter2")
	put(gh("look_only"))
	await kept.look(others)
	expect(far()).toBe("look_only")
})

test("a change of the window that began from something else isn't taken, and neither is one with a mistake", async () => {
	const { kept, keeps, far, set } = await server()
	const before = there()
	await set(gh("never"))
	await expect(kept.take(keeps, before, gh("freely"))).rejects.toThrow("your last change wasn't made")
	await expect(kept.take(keeps, there(), { general: { secrets: { A: "hunter2" } } })).rejects.toThrow("pass://vault/item/field")
	await expect(kept.take(keeps, there(), { general: { secrets: { A: "hunter2" } } })).rejects.not.toThrow("hunter2")
	// Two at the same moment: the second one didn't see the first.
	const [one, two] = await Promise.allSettled([kept.take(keeps, there(), gh("always_ask")), kept.take(keeps, there(), gh("freely"))])
	expect([one.status, two.status, far()]).toEqual(["fulfilled", "rejected", "always_ask"])
})

test("nothing counts that couldn't be stored", async () => {
	const { kept, keeps, far, set } = await server()
	await set(gh("never"))
	const broken = { ...keeps, set: async () => Promise.reject(new Error("the disk is full")) }
	await expect(kept.take(broken, there(), gh("freely"))).rejects.toThrow("the disk is full")
	expect([far(), there().general.tools.gh]).toEqual(["never", "never"])
})

test("two that write the file in turn don't do so for ever", async () => {
	const { kept, keeps, set, far } = await server()
	await set(gh("never"))
	for (let time = 0; time < 20; time++) {
		put(gh("freely"))
		await kept.look(keeps)
	}
	expect([far(), there().general.tools.gh]).toEqual(["never", "freely"])
})

test("an .envrc is allowed with one content, and stays so over a start and a change of the setup", async () => {
	const { kept, keeps, set } = await server()
	const [content, other] = [Buffer.from("export A=1\n"), Buffer.from("export A=2\n")]
	expect(kept.allows("/a/.envrc", content)).toBe(false)
	await kept.allow(keeps, "/a/.envrc", markOf(content))
	await set(gh("never"))
	put(gh("freely"))
	const next = (await server(keeps)).kept
	await next.leave(keeps)
	expect([next.allows("/a/.envrc", content), next.allows("/a/.envrc", other), next.allows("/b/.envrc", content), next.allows("toString", content)]).toEqual([true, false, false, false])
})

test("of any two setups the stricter one gives nobody more than each", () => {
	let seed = 7
	const next = (below: number) => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0), Math.floor((seed / 2 ** 32) * below))
	const REACHES: Reach[] = ["never", "always_ask", "look_only", "freely"]
	const some = <T>(names: string[], line: () => T) => Object.fromEntries(names.filter(() => next(2)).map((name) => [name, line()]))
	const NAMES = ["A", "B", "C"]
	const setup = () => {
		const secrets = some(NAMES, () => `pass://a/b/${next(2)}`)
		return {
			tools: some(["gh", "cf", "just", "own-tool"], () => REACHES[next(4)]),
			secrets,
			variables: Object.fromEntries(Object.entries(some(NAMES, () => "v")).filter(([name]) => !(name in secrets))),
			servers: some(["s"], () => next(2) === 1),
			skills: some(["k"], () => next(2) === 1),
			without_variables: NAMES.filter(() => next(4) === 0),
		}
	}
	const all = (): Setups => understood({ general: { ...setup(), without_variables: undefined }, projects: some(["/p", "/q"], setup) }, "")
	for (let round = 0; round < 5000; round++) {
		const [mine, now] = [all(), all()]
		const both = stricter(mine, now)
		for (const home of ["/p", "/q", "/elsewhere"]) {
			const [result, one, other] = [both, mine, now].map((setups) => holds(setups, home).all) as [Setups["general"], Setups["general"], Setups["general"]]
			const far = (setup: Setups["general"], name: string) => REACHES.indexOf(reaches(setup.tools).get(name) ?? "freely")
			for (const name of ["gh", "cf", "just", "own-tool"]) expect([round, home, name, far(result, name)]).toEqual([round, home, name, Math.min(far(one, name), far(other, name))])
			for (const [name, place] of Object.entries(result.secrets)) expect([round, home, name, one.secrets[name], other.secrets[name]]).toEqual([round, home, name, place, place])
			for (const kind of ["servers", "skills"] as const) for (const [name, on] of Object.entries(result[kind])) if (on) expect([round, home, name, one[kind][name], other[kind][name]]).toEqual([round, home, name, true, true])
			for (const kind of ["servers", "skills"] as const) for (const name of ["s", "k"]) if (one[kind][name] === false || other[kind][name] === false) expect([round, home, name, result[kind][name]]).toEqual([round, home, name, false])
		}
		expect(stricter(mine, mine).general.tools).toEqual(mine.general.tools)
	}
})
