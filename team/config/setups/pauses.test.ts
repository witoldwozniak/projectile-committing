import { expect, test } from "bun:test"
import { Pauses } from "./pauses.ts"

test("what doesn't work is tried after longer and longer pauses, up to an hour", () => {
	let now = 0
	const pauses = new Pauses(() => now)
	const tried: number[] = []
	for (; now < 5 * 3_600_000; now += 5000) {
		if (pauses.waits("one")) continue
		pauses.tries("one")
		tried.push(now / 60_000)
	}
	expect(tried).toEqual([0, 1, 3, 7, 15, 31, 63, 123, 183, 243])
	expect(pauses.waits("another")).toBe(false)
	pauses.done("one")
	expect(pauses.waits("one")).toBe(false)
})
