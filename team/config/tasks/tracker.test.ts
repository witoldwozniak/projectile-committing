import { expect, test } from "bun:test"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { Tracker as StandIn } from "./stand-ins.ts"
import { Tracker } from "./tracker.ts"

const MINUTE = 60_000

/** A tracker with a project, and the plugin's side of it. */
function pair() {
	const theirs = new StandIn()
	theirs.save("user", "project_a", 0, { name: "A", directory: "/a", state: "active" })
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-tracker-"))
	const path = join(folder, "tracker.json")
	writeFileSync(path, JSON.stringify(theirs.access))
	const stop = async () => {
		await theirs.stop()
		rmSync(folder, { recursive: true, force: true })
	}
	const write = (by: "user" | { agent: string }, id: string, at: number) => theirs.save(by, id, 0, { project: "project_a", who: by, what: "failed", text: "x", at })
	return { theirs, ours: new Tracker(path), stop, write }
}
const agent = { agent: "ses_a" }

test("an event that comes right before those of the future is read, though an older one goes", async () => {
	const { theirs, ours, stop, write } = pair()
	write(agent, "event_oldest", 1)
	// Nothing happened within the last minute.
	for (let at = 0; at < 30; at++) write(agent, `event_old${at}`, Date.now() - 10 * MINUTE + at)
	for (let at = 0; at < 25; at++) write(agent, `event_later${at}`, Date.now() + 1000 * MINUTE + at)
	await ours.all("event")
	write("user", "event_stop", Date.now())
	theirs.records.delete("event_oldest")
	expect((await ours.all("event")).map(({ id }) => id)).toContain("event_stop")
	await stop()
})

test("no event of the user goes missing, whatever agents write and remove", async () => {
	// The same numbers with every run, so that a failure can be looked at.
	let seed = 11
	const below = (most: number) => Math.floor(((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648) * most)
	for (let round = 0; round < 150; round++) {
		const { theirs, ours, stop, write } = pair()
		const users: string[] = []
		let count = 0
		const times = () => [1, Date.now() - 1000 * MINUTE, Date.now() - 2 * MINUTE + below(MINUTE), Date.now() - below(MINUTE), Date.now(), Date.now() + below(MINUTE), Date.now() + 1000 * MINUTE]
		// Only some kinds of times in each round, so that there are also rounds without anything recent.
		const kinds = [0, 1, 6, below(7), below(7)].slice(below(4))
		const some = () => write(agent, `event_${count++}`, times()[kinds[below(kinds.length)]!]!)
		for (let more = below(60); more > 0; more--) some()
		for (let look = 0; look < 12; look++) {
			await ours.all("event")
			const removed = below(3)
			for (let more = below(3); more > 0; more--) some()
			if (below(2)) {
				users.push(`event_user${count++}`)
				// A window may take a moment to save it.
				write("user", users.at(-1)!, Date.now() - below(30_000))
			}
			const others = [...theirs.records.values()].filter(({ kind, made }) => kind === "event" && made.by !== "user")
			for (let gone = 0; gone < removed && others.length > 0; gone++) theirs.records.delete(others.splice(below(others.length), 1)[0]!.id)
			theirs.revision++
			const read = (await ours.all("event")).map(({ id }) => id)
			expect([round, look, users.filter((id) => !read.includes(id))]).toEqual([round, look, []])
		}
		await stop()
	}
}, 60_000)
