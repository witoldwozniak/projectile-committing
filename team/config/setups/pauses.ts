// What didn't work is tried again after a pause that grows, so that it neither fills the log nor is given up.

const MINUTE = 60_000
const LONGEST = 60 * MINUTE

export class Pauses {
	readonly #of = new Map<string, { times: number; until: number }>()

	constructor(readonly clock = Date.now) {}

	/** Whether it is too early to try `which` again. */
	waits(which: string) {
		return (this.#of.get(which)?.until ?? 0) > this.clock()
	}

	/** It is tried, or didn't work: the next time is after a pause. */
	tries(which: string) {
		const times = (this.#of.get(which)?.times ?? 0) + 1
		this.#of.set(which, { times, until: this.clock() + Math.min(LONGEST, MINUTE * 2 ** (times - 1)) })
	}

	done(which: string) {
		this.#of.delete(which)
	}
}
