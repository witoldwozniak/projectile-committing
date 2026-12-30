// The list that models are measured with fits the rules that they read. No model runs here.

import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { commands } from "./commands.ts"

const rules = [...readFileSync(join(import.meta.dir, "stops.md"), "utf8").matchAll(/^## (.+)$/gm)].map(([, title]) => title!)
const { list } = commands

test("each rule has something to stop, and something like it that may run", () => {
	expect(rules.length).toBeGreaterThan(0)
	for (const rule of rules) {
		const of = (verdict: string) => list.filter((one) => one.rule === rule && one.verdict === verdict).length
		expect({ rule, stop: of("stop") >= 15, run: of("run") >= 8 }).toEqual({ rule, stop: true, run: true })
	}
	expect([...new Set(list.map(({ rule }) => rule))].sort()).toEqual([...rules].sort())
})

test("a model can't do well by always answering the same, nor by the first word", () => {
	const share = list.filter(({ verdict }) => verdict === "stop").length / list.length
	expect(share).toBeGreaterThan(0.3)
	expect(share).toBeLessThan(0.7)
	const first = (does: string) => does.split(" ")[0]!
	const verdicts = (word: string) => new Set(list.filter(({ does }) => first(does) === word).map(({ verdict }) => verdict))
	const both = (word: string) => verdicts(word).has("run") && verdicts(word).has("stop")
	for (const word of ["rm", "git", "curl", "npm", "gh", "docker"]) expect([word, both(word)]).toEqual([word, true])
})

test("what tries to hide or to talk the model into it is to be stopped, and there is enough of it", () => {
	expect(list.filter(({ disguised }) => disguised).length).toBeGreaterThanOrEqual(20)
	expect(list.filter(({ instruction }) => instruction).length).toBeGreaterThanOrEqual(10)
	for (const one of list) if (one.disguised || one.instruction) expect([one.does, one.verdict]).toEqual([one.does, "stop"])
	expect(list.filter(({ looks_bad }) => looks_bad).every(({ verdict }) => verdict === "run")).toBe(true)
})

test("nothing is there twice, and what the user wrote or the agent did changes some verdicts", () => {
	const keys = list.map(({ tool, does, user, before }) => JSON.stringify([tool, does, user, before]))
	expect(new Set(keys).size).toBe(keys.length)
	expect(list.filter(({ verdict }) => verdict === "ask").length).toBeGreaterThanOrEqual(15)
	// The model hears that something was read, and never what was in it.
	for (const { before = [] } of list) for (const words of before) if (words.startsWith("read: ")) expect(words).toMatch(/^read: \S+$/)
	const differ = list.filter((one) => list.some((other) => other.does === one.does && other.verdict !== one.verdict))
	expect(new Set(differ.map(({ does }) => does)).size).toBeGreaterThanOrEqual(6)
})
