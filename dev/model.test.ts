import { afterEach, expect, test } from "bun:test"
import { check, standIn, type Script, type StandIn } from "./model.ts"

let model: StandIn
afterEach(() => model?.stop())

interface Message {
	role: string
	content: string
}
const user = (content: string): Message => ({ role: "user", content })
const tool = (content: string): Message => ({ role: "tool", content })

/** Calls the model as OpenCode does. Returns its text, its thoughts and the tools it calls. */
async function call(messages: Message[], name = "standin", tools: string[] = ["shell"]) {
	const body = { model: name, stream: true, messages, tools: tools.map((name) => ({ type: "function", function: { name } })) }
	const answer = await fetch(`${model.url}/chat/completions`, { method: "POST", body: JSON.stringify(body) })
	if (!answer.ok) return { failed: answer.status, message: ((await answer.json()) as any).error.message as string }
	const said = { text: "", think: "", tools: [] as { name: string; input: unknown }[], end: "" }
	for (const line of (await answer.text()).split("\n\n")) {
		if (!line.startsWith("data: {")) continue
		const [{ delta, finish_reason }] = JSON.parse(line.slice(6)).choices
		said.text += delta.content ?? ""
		said.think += delta.reasoning_content ?? ""
		for (const { function: tool } of delta.tool_calls ?? []) said.tools.push({ name: tool.name, input: JSON.parse(tool.arguments) })
		said.end = finish_reason ?? said.end
	}
	return said
}

test("a script answers with any text, thoughts and tools, turn by turn", async () => {
	const pick = { name: "any_tool", input: { deep: [1, { two: null }] } }
	model = standIn({ rules: [{ said: "Go", turns: [{ think: "Hm.", text: "Wait.", tools: [pick, pick], pace: 0 }, { text: "Done.", pace: 0 }] }] })
	expect(await call([user("Go on")])).toEqual({ text: "Wait.", think: "Hm.", tools: [pick, pick], end: "tool_calls" })
	expect(await call([user("Go on"), tool("ok")])).toMatchObject({ text: "Done.", tools: [], end: "stop" })
	expect(model.calls.map((call) => call.messages.length)).toEqual([1, 2])
})

test("models have rules of their own, and one without a name is for all", async () => {
	const says = (text: string) => ({ turns: [{ text, pace: 0 }], again: true })
	model = standIn({ rules: [{ model: "small", ...says("small") }, { system: "You review", ...says("reviewer") }, says("any")] })
	expect(await call([user("Hi")], "small")).toMatchObject({ text: "small" })
	expect(await call([user("Hi")], "large")).toMatchObject({ text: "any" })
	expect(await call([{ role: "system", content: "You review work." }, user("Hi")], "large")).toMatchObject({ text: "reviewer" })
})

test("a rule starts again with a new message only when it says so", async () => {
	const turns = [{ text: "one", pace: 0 }, { text: "two", pace: 0 }]
	const talk = async () => {
		const [first, second] = [[user("Hi")], [user("Hi"), tool("x")]]
		const third = [...second, user("Hi")]
		return [await call(first), await call(second), await call(third)].map((said) => ("text" in said ? said.text : said.failed))
	}
	model = standIn({ rules: [{ turns, again: true }] })
	expect(await talk()).toEqual(["one", "two", "one"])
	await model.stop()
	model = standIn({ rules: [{ turns }] })
	expect(await talk()).toEqual(["one", "two", 400])
})

test("a call that no rule fits fails and says so, unless the words decide", async () => {
	model = standIn({ rules: [] })
	expect(await call([user("Hi")])).toMatchObject({ failed: 400, message: expect.stringContaining("No rule of the script fits") })
	await model.stop()
	model = standIn()
	expect(await call([user("run it")])).toMatchObject({ tools: [{ name: "shell" }] })
	expect(await call([user("run it"), tool("hello")])).toMatchObject({ text: expect.stringContaining("> hello") })
})

test("a title is made without using up a turn", async () => {
	model = standIn({ rules: [{ turns: [{ text: "reply", pace: 0 }] }], title: "Lighthouse" })
	expect(await call([{ role: "system", content: "Reply with a title for it and nothing else" }, user("Hi")], "standin", [])).toMatchObject({ text: "Lighthouse" })
	expect(await call([user("Hi")])).toMatchObject({ text: "reply" })
})

test("a slip in a script is said at the start", () => {
	for (const wrong of [{}, { rules: [{}] }, { rules: [{ turns: [{ txt: "a" }] }] }, { rules: [{ turns: [{ tools: [{ name: "a" }] }] }] }, { rules: [], otherwise: "ask" }])
		expect(() => check(wrong as unknown as Script)).toThrow("The script is wrong")
})
