// Patterns and lists of rules, compared with what `match` and `last` say about every short text.

import { expect, test } from "bun:test"
import { allowsMore, contains, overlap } from "./compare.ts"
import { last, match, type Rule } from "./denied.ts"

const SIGNS = ["a", "b", " "]
const texts = ["", ...[1, 2, 3, 4].reduce<string[][]>((all) => [...all, (all.at(-1) ?? [""]).flatMap((text) => SIGNS.map((sign) => text + sign))], []).flat()]
/** The same numbers in each run. */
let seed = 7
const random = (below: number) => (seed = (seed * 48271) % 2147483647) % below
const pattern = () => Array.from({ length: random(5) }, () => ["a", "b", " ", "*", "*", "?"][random(6)]).join("") + (random(4) === 0 ? " *" : "")

test("what fits one pattern and another", () => {
	let [held, met] = [0, 0]
	for (let run = 0; run < 3000; run++) {
		const [one, other] = [pattern(), pattern()]
		const [ones, others] = [one, other].map((each) => texts.map((text) => match(text, each)))
		if (contains(one, other)) {
			held++
			expect([one, other, others!.some((fits, at) => fits && !ones![at])]).toEqual([one, other, false])
		}
		if (overlap(one, other)) met++
		else expect([one, other, others!.some((fits, at) => fits && ones![at])]).toEqual([one, other, false])
	}
	expect(held).toBeGreaterThan(200)
	expect(met).toBeLessThan(2900)
})

const EFFECTS = ["deny", "ask", "allow"] as const
const list = () => Array.from({ length: random(4) }, (): Rule => ({ action: random(3) ? "shell" : "*", resource: pattern(), effect: EFFECTS[random(3)]! }))
const rank = (rules: Rule[], text: string, action: string) => EFFECTS.indexOf(last(rules, action, text)?.effect ?? "ask")

test("no list is ever taken for a stricter one that lets something through", () => {
	let stricter = 0
	for (let run = 0; run < 4000; run++) {
		const [ours, theirs] = [list(), list()]
		if (allowsMore(ours, theirs, "ask")) continue
		stricter++
		const more = texts.find((text) => ["shell", "edit"].some((action) => rank(ours, text, action) > rank(theirs, text, action)))
		expect([ours, theirs, more]).toEqual([ours, theirs, undefined])
	}
	expect(stricter).toBeGreaterThan(300)
})

test("every list is as strict as itself, and with more denied it stays so", () => {
	for (let run = 0; run < 1000; run++) {
		const rules = list()
		expect([rules, allowsMore(rules, rules, "ask")]).toEqual([rules, false])
		const denied = [...rules, { action: "shell", resource: pattern(), effect: "deny" as const }]
		expect([denied, allowsMore(denied, rules, "ask")]).toEqual([denied, false])
	}
})
