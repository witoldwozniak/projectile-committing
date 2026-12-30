// What a task gives beyond the user's word, against a simple model of who said what, in random orders.

import { expect, test } from "bun:test"
import { MODES } from "./modes.ts"
import { agreed, type Given, given } from "./raised.ts"
import type { Kept, Task } from "./tracker.ts"

const USER = "user" as const
const AGENT = { agent: "ses_1" }
const task = (revision: number, by: typeof USER | typeof AGENT, fields: object, more: object = {}): Kept<Task> =>
	({ id: "task_1", revision, changed_from: revision - 1, made: { by: USER, at: 1 }, changed: { by, at: revision }, fields: { goal: "g", place: { folder: "/a" }, ...fields }, ...more }) as unknown as Kept<Task>

test("each change of an agent beyond the user's word is found, and no other", () => {
	for (let round = 0; round < 300; round++) {
		const mode = () => MODES[Math.floor(Math.random() * MODES.length)]!
		let [word, now] = [mode(), undefined as string | undefined]
		now = word
		let known: Given | undefined = given(undefined, task(1, USER, { permissions: now }), "h")
		const expected: number[] = []
		for (let revision = 2; revision < 20; revision++) {
			const [by, next] = [Math.random() < 0.5 ? USER : AGENT, mode()]
			if (by === USER && next !== now) word = next
			if (by === AGENT && next !== now && MODES.indexOf(next) > MODES.indexOf(word)) expected.push(revision)
			now = next
			known = given(known, task(revision, by, { permissions: next }), "h")
			// The same one again says nothing new.
			expect(given(known, task(revision, by, { permissions: next }), "h")).toBe(known)
		}
		expect(known.raises.map(({ revision }) => revision)).toEqual(expected)
	}
})

test("after a change that nobody saw nothing counts as the user's, and the name is no more than a guess", () => {
	const known = given(undefined, task(1, USER, { permissions: "ask_first" }), "h")
	expect(given(known, task(3, AGENT, { permissions: "full_access" }, { changed_from: 2 }), "h").raises).toMatchObject([{ missed: true, by: AGENT }])
	const saved = given(known, task(3, USER, { permissions: "accept_edits" }, { changed_from: 2 }), "h")
	expect(saved.own.permissions).toBeUndefined()
	// Until they agree to it.
	const again = agreed(saved, task(3, USER, { permissions: "accept_edits" }))
	expect(given(again, task(4, AGENT, { permissions: "full_access" }), "h").raises).toHaveLength(1)
})

test("the numbers of another history aren't compared, and what isn't told yet stays", () => {
	const known = given(given(undefined, task(1, USER, { permissions: "ask_first" }), "h"), task(2, AGENT, { permissions: "full_access" }), "h")
	const back = given(known, task(1, USER, { permissions: "ask_first" }), "other")
	expect(back).toMatchObject({ revision: 1, history: "other", own: { permissions: "ask_first" } })
	expect(back.raises).toEqual(known.raises)
})
