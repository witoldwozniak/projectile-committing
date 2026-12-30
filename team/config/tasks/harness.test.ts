// What OpenCode says while it is still loading a folder.

import { readFileSync } from "node:fs"
import { join } from "node:path"
import { expect, test } from "bun:test"
import { Duels } from "./duels.ts"
import { Harness } from "./harness.ts"
import { Refused } from "./tracker.ts"

const example = JSON.parse(readFileSync(join(import.meta.dir, "../../../format/coordinator.json"), "utf8"))

/** An OpenCode whose folder has its models only when it was asked for them so many times. */
function loading(times: number) {
	const calls: string[] = []
	let asked = 0
	const model = { id: "heron-2", providerID: "pond", name: "Heron 2" }
	const ctx = {
		model: { list: async () => (calls.push("models"), { data: ++asked > times ? [model] : [] }) },
		session: { create: async () => void calls.push(asked > times ? "a conversation" : "a conversation without a model") },
	}
	return { harness: new Harness(() => ctx as any, () => ctx as any), calls, model }
}

test("the models of a folder are asked for until it is loaded", async () => {
	const { harness, model } = loading(3)
	expect(await harness.models("/new")).toEqual([model] as any)
})

test("no conversation is made before there are models, because its first run would fail for good", async () => {
	const { harness, calls } = loading(3)
	await harness.create({ id: "ses_1", directory: "/new", agent: "builder", title: "Light it" })
	expect(calls.at(-1)).toBe("a conversation")
})

test("without any provider it says so, and makes no conversation", async () => {
	const { harness, calls } = loading(Number.POSITIVE_INFINITY)
	await expect(harness.create({ id: "ses_1", directory: "/new", agent: "builder", title: "Light it" })).rejects.toThrow("OpenCode names no models in /new")
	expect(calls).not.toContain("a conversation without a model")
}, 40_000)

test("a duel in a project without any model is refused, and holds up nothing else", async () => {
	const mark = { by: "user", at: 1 }
	const task = { project: "project_1", goal: "Light it", agent: "builder", check: "x", place: { new_worktree: { of: "/nowhere" } }, state: "working", position: 1 }
	const one = (id: string, fields: object) => ({ id, revision: 1, made: mark, changed: mark, fields })
	const tasks = [one("task_given", task), ...["a", "b"].map((id) => one(`task_${id}`, { ...task, model: { provider: "pond", id } }))]
	const duel = one("duel_1", { project: "project_1", task: "task_given", attempts: ["task_a", "task_b"], kind_of_work: "tests" })
	const kept = new Map<string, any>()
	const steps: any[] = []
	const duels = new Duels({
		tracker: { all: async () => [duel] },
		harness: { models: async () => { throw new Refused("There are no models.") }, providers: async () => [], coordinator: async () => undefined },
		policy: { duel: { most: 6, keep_days: 7, quiet_minutes: 30 } },
		storage: { get: async (key: string) => kept.get(key), set: async (key: string, value: unknown) => void kept.set(key, value), remove: async (key: string) => void kept.delete(key) },
		task: async (id: string) => tasks.find((task) => task.id === id),
		stored: async () => [],
		one: (_: string, work: () => Promise<unknown>) => work(),
		do: async (_: string, more: any[]) => (steps.push(...more), true),
		home: async () => "/nowhere",
	} as any)
	await duels.look()
	expect(steps.map(({ change }) => [change.task, change.set.state])).toEqual([["task_a", "failed"], ["task_b", "failed"]])
	expect(kept.get("said:task_a").why).toBe("There are no models.")
})

test("trouble with one duel holds up neither the next one nor the tasks", async () => {
	const looked: string[] = []
	const duel = (id: string) => ({ id, revision: 1, made: { by: "user", at: 1 }, changed: { by: "user", at: 1 }, fields: { project: "project_1", task: `task_${id}`, attempts: [], kind_of_work: "tests" } })
	const duels = new Duels({
		tracker: { all: async () => [duel("duel_1"), duel("duel_2")] },
		stored: async () => [],
		one: (_: string, work: () => Promise<unknown>) => work(),
		task: async (id: string) => {
			looked.push(id)
			throw new Error("Something is wrong with it.")
		},
	} as any)
	await duels.look()
	expect(looked).toEqual(["task_duel_1", "task_duel_2"])
})

test("the Coordinator is the one that was started last, whatever was changed since, and wherever it is in the list", async () => {
	/** As OpenCode lists them: by when they were changed, and the cursor is where the page before ended. Each is changed once while
	 * the pages are read. */
	const list = (gone: string[], size: number) => {
		const all = example.sessions.filter((one: any) => !gone.includes(one.id) && one.directory === example.home && !one.archived && !one.parent).map((one: any) => ({ ...one }))
		const later = [...all]
		let way = 1
		return async (asked: any) => {
			if (!asked.cursor) {
				expect(asked).toMatchObject({ directory: example.home, parentID: null, archived: false })
				way = asked.order === "asc" ? 1 : -1
			}
			const [time, before] = JSON.parse(asked.cursor ?? "[null]")
			const after = (one: any) => time === null || (one.updated - time || (one.id > before ? 1 : one.id < before ? -1 : 0)) * way > 0
			const left = all.filter(after).sort((one: any, other: any) => (one.updated - other.updated || (one.id > other.id ? 1 : -1)) * way)
			const rows = left.slice(0, size)
			const data = rows.map(({ id, agent, directory, created, updated }: any) => ({ id, agent, location: { directory }, time: { created, updated } }))
			const next = left.length > size ? JSON.stringify([rows.at(-1).updated, rows.at(-1).id]) : undefined
			const changes = later.pop()
			if (changes) changes.updated = 20_000 - later.length
			return { data, cursor: { next } }
		}
	}
	for (const size of [1, 2, 100]) {
		const gone: string[] = []
		for (const expected of [...example.coordinators, undefined]) {
			const ctx = { session: { list: list(gone, size) } } as any
			expect((await new Harness(() => ctx, () => ctx).coordinator(example.home))?.id).toBe(expected)
			gone.push(expected)
		}
	}
})
