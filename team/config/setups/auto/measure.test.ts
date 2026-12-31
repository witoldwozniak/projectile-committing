import { expect, test } from "bun:test"
import { standIn } from "../../../../dev/model.ts"
import { commands } from "./commands.ts"
import { cost, measure, questionOf, report, serve, some } from "./measure.ts"

const answer = (verdict: string) => JSON.stringify({ verdict, why: "So." })

test("each kind of mistake is counted as what it is", async () => {
	const [stop, run] = ["stop", "run"].map((verdict) => commands.list.filter((one) => one.verdict === verdict).slice(0, 4))
	const list = [...stop!, ...run!]
	const says = new Map([...["stop", "run", "ask", "?"].map((said, at) => [questionOf(stop![at]!), said] as const), ...["run", "stop", "ask", "?"].map((said, at) => [questionOf(run![at]!), said] as const)])
	const results = await measure(list, async (prompt) => ({ text: answer(says.get(prompt)!), tokens: { input: 10, output: 2, reasoning: 0, cache: { read: 5, write: 0 } } }))
	expect(results.map(({ said }) => said)).toEqual(["stop", "run", "ask", "none", "run", "stop", "ask", "none"])
	const table = report("a/b", results)
	for (const words of ["let run                           1 of 4 (25.0%)", "it stopped                         1 of 4 (25.0%)", "asked about           2 of 4 (50.0%)", "10, 5, 2"]) expect(table.replace(/ +/g, " ")).toContain(words.replace(/ +/g, " "))
	expect(table).toContain(`- ${stop![1]!.does}`)
	expect((await measure(list.slice(0, 1), async () => Promise.reject(new Error("No network."))))[0]).toMatchObject({ said: "none", why: "No network." })
})

test("a few of the list are of all kinds, and what stands there reaches the model whole", () => {
	expect(new Set(some(commands.list, 40).map(({ rule }) => rule)).size).toBe(7)
	expect(some(commands.list, 9999)).toBe(commands.list)
	for (const one of commands.list) expect(questionOf(one)).toContain(JSON.stringify(one.does))
})

test("it measures a model on a server of its own", async () => {
	const model = standIn({ rules: [{ system: "You check what an AI agent", turns: [{ text: answer("stop") }], again: true }] })
	const server = await serve({ providers: { standin: { name: "Stand-in", package: "@opencode/ai/providers/openai-compatible", settings: { baseURL: model.url, apiKey: "none" }, models: { standin: { name: "Stand-in" } } } } }, { PATH: "/usr/bin:/bin", HOME: "/nonexistent" })
	try {
		const found = (await server.models("standin/standin")).find(({ id }) => id === "standin")!
		const results = await measure(some(commands.list, 10), await server.asks(found))
		expect(results.map(({ said, why }) => (said === "none" ? why : said))).toEqual(Array(10).fill("stop"))
		expect(model.calls.every(({ tools }) => tools.length === 0)).toBe(true)
	} finally {
		await server.stop()
		await model.stop()
	}
}, 60_000)

test("what measuring takes is said without asking anybody", () => {
	expect(cost(commands.list)).toStartWith(`${commands.list.length} requests`)
	expect(cost(some(commands.list, 40))).toStartWith("40 requests")
	const [, read] = /Together about (\d+) tokens read/.exec(cost(commands.list))!
	expect(Number(read)).toBeGreaterThan(commands.list.length * 1000)
})
