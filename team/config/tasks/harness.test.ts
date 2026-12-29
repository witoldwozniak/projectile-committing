// What OpenCode says while it is still loading a folder.

import { expect, test } from "bun:test"
import { Harness } from "./harness.ts"

/** An OpenCode whose folder has its models only when it was asked for them so many times. */
function loading(times: number) {
	const calls: string[] = []
	let asked = 0
	const model = { id: "heron-2", providerID: "pond", name: "Heron 2" }
	const ctx = {
		model: { list: async () => (calls.push("models"), { data: ++asked > times ? [model] : [] }) },
		session: { create: async () => void calls.push(asked > times ? "a conversation" : "a conversation without a model") },
	}
	return { harness: new Harness(() => ctx as any), calls, model }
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
