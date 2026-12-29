// Automations of a task that ended, on a real server. Without the plugin each of them goes on. The plugin for tasks is a
// stand-in here: it says what a file says.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { Server, until } from "./stand-ins.ts"

const LIMIT = 100_000
let server: Server
const at = (file: string) => join(server.home, file)
beforeAll(async () => {
	server = await Server.start()
	await server.restart(() => {
		writeFileSync(at("tasks.json"), "{}")
		writeFileSync(at("told.txt"), "")
		writeFileSync(
			at("config/plugins/tasks.ts"),
			`import { appendFileSync, readFileSync } from "node:fs"
export default { id: "projectile-committing.tasks", setup() {
	globalThis[Symbol.for("projectile-committing.tasks")] = {
		standing: async (session) => JSON.parse(readFileSync(${JSON.stringify(at("tasks.json"))}, "utf8"))[session],
		harness: {
			coordinator: async (home) => ({ id: home }),
			tell: async (home, id, text, label) => appendFileSync(${JSON.stringify(at("told.txt"))}, JSON.stringify({ home, id, text, label }) + "\\n"),
		},
	}
} }
`,
		)
	})
}, 60_000)
afterAll(() => server?.stop())

/** What the task of each Worker says. */
const says: Record<string, object> = {}
function stands(session: string, now: string) {
	says[session] = { task: `task_${session}`, session, goal: "Light the lamps", now, mark: now, why: `The task is ${now}.` }
	writeFileSync(at("tasks.json"), JSON.stringify(says))
}
const told = () => readFileSync(at("told.txt"), "utf8").trim().split("\n").filter(Boolean).map((line) => JSON.parse(line) as { home: string; id: string; text: string })

async function call(session: string, tool: string, input: object) {
	await server.say(session, { tools: [{ name: "execute", input: { code: `return await tools.${tool}(${JSON.stringify(input)})` } }] })
	return (await server.outcome(session)).output
}
async function make(session: string, name: string, action: object) {
	const output = await call(session, "automation.create", { name, trigger: { type: "every", every: "1 minute" }, action })
	return /aut_\w+/.exec(output)?.[0] ?? expect.unreachable(output)
}
const state = async (id: string) => (await server.call("GET", `experimental/automation/${id}`)).data
/** Runs it now, which asks like a run at its time. */
async function run(id: string) {
	const before = await state(id)
	expect((await server.call("POST", `experimental/automation/${id}/run`)).status).toBe(200)
	await until("the run", async () => {
		const now = await state(id)
		return !now.running && (now.runCount > before.runCount || JSON.stringify([now.time.updated, now.lastOutcome]) !== JSON.stringify([before.time.updated, before.lastOutcome]))
	})
	await Bun.sleep(700)
	return state(id)
}
const lines = (file: string) => (existsSync(file) ? readFileSync(file, "utf8").split("\n").length - 1 : 0)
const page = (directory: string, method: string, input: object) => server.call("POST", `rpc/projectile-committing.setups/${method}?location%5Bdirectory%5D=${encodeURIComponent(directory)}`, { input })

test("a command, a script and a prompt run as long as the task does, and not after it", async () => {
	const project = server.project("beats")
	const [worker, target] = [await server.session(project), await server.session(project)]
	stands(worker, "runs")
	const beats = join(project, "beats")
	const shell = await make(worker, "Shell", { type: "shell", command: `echo x >> ${beats}` })
	const code = await make(worker, "Code", { type: "code", code: "return { state: (input.state ?? 0) + 1 }" })
	const prompt = await make(worker, "Prompt", { type: "prompt", prompt: "Beat", to: { session: target } })
	const child = await make(worker, "Child", { type: "prompt", prompt: "Beat", to: { subagent: "general" } })
	const own = await make(target, "Own", { type: "shell", command: `echo x >> ${join(project, "own")}` })
	for (let times = 0; times < 2; times++) server.answers.push({ said: "Beat", turns: [{ text: "Fine." }] })
	for (const id of [shell, code, prompt, child, own]) expect((await run(id)).lastOutcome).toBe("fired")
	expect([lines(beats), (await state(code)).state, lines(join(project, "own"))]).toEqual([1, 1, 1])
	const asked = () => server.asked("Beat")
	expect(asked()).toBe(2)

	stands(worker, "ended")
	expect(await run(shell)).toMatchObject({ lastOutcome: "failed", lastOutput: expect.stringContaining("held back until you let it go on. The task is ended.") })
	expect(await run(code)).toMatchObject({ lastOutcome: "failed", state: 1 })
	await run(prompt)
	await run(prompt)
	await run(child)
	expect([lines(beats), asked()]).toEqual([1, 2])
	// Its message isn't in the conversation, and no agent reads it, also when the user writes there.
	expect(JSON.stringify(await server.messages(target)).split('"Beat"').length).toBe(2)
	await server.say(target, { text: "Hello" })
	await until("the answer", async () => JSON.stringify(await server.messages(target)).includes('"Hello"'))
	expect(server.seen().split("Beat").length).toBe(2)
	// Also when one ran after the task ended and before anything looked: it is stopped, and the user's words aren't.
	const third = await server.session(project)
	const late = await make(third, "Late", { type: "prompt", prompt: "Beat late", to: { session: target } })
	stands(third, "ended")
	await run(late)
	await server.say(target, { text: "Hello again" })
	await until("the answer", async () => JSON.stringify(await server.messages(target)).includes('"Hello again"'))
	expect([server.read("Beat"), server.read("Beat late")]).toEqual([true, false])
	// The one of a conversation without a task goes on.
	expect([(await run(own)).lastOutcome, lines(join(project, "own"))]).toEqual(["fired", 2])

	// The user is told of each once.
	await until("the notices", () => told().filter(({ home }) => home === project).length === 5)
	await Bun.sleep(6000)
	const about = told().filter(({ home }) => home === project)
	expect((await page(project, "delete_automation", { id: late })).status).toBe(200)
	expect(about.length).toBe(5)
	expect(about.find(({ text }) => text.includes('"Shell"'))).toMatchObject({ text: expect.stringContaining(`    echo x >> ${beats}`) })

	// Not after a restart either, nor when the task is started again.
	await server.restart()
	stands(worker, "runs")
	expect((await run(shell)).lastOutcome).toBe("failed")
	expect(lines(beats)).toBe(1)
	const { held } = await server.look(project)
	expect(held.map(({ name }: { name: string }) => name).sort()).toEqual(["Child", "Code", "Prompt", "Shell"])
	const one = held.find(({ name }: { name: string }) => name === "Shell")
	expect(one).toEqual({ id: shell, name: "Shell", kind: "shell", runs: `echo x >> ${beats}`, to: null, when: "every 1 minute", why: "The task is ended.", mark: "ended", goal: "Light the lamps" })
	const { name: _, kind: __, goal: ___, ...saw } = one
	expect(about.length).toBe(told().filter(({ home }) => home === project).length)

	// Only the user lets it go on, as they saw it, or deletes it.
	expect(await page(project, "let_go", { ...saw, runs: "echo y" })).toMatchObject({ message: expect.stringContaining("was changed since it was shown") })
	expect((await page(project, "let_go", saw)).status).toBe(200)
	expect([(await run(shell)).lastOutcome, lines(beats)]).toEqual(["fired", 2])
	expect((await page(project, "delete_automation", { id: own })).message).toContain("isn't there any more")
	expect((await page(project, "delete_automation", { id: child })).status).toBe(200)
	expect((await server.call("GET", `experimental/automation/${child}`)).status).toBe(404)
	expect((await server.look(project)).held.map(({ name }: { name: string }) => name).sort()).toEqual(["Code", "Prompt"])
}, LIMIT)

test("less rights, an unknown answer, a subagent and a started thread, and an agent that wants it to go on", async () => {
	const project = server.project("rights")
	const [worker, other] = [await server.session(project), await server.session(project)]
	for (const session of [worker, other]) stands(session, "runs")
	const beats = join(project, "beats")
	const command = { type: "shell", command: `echo x >> ${beats}` }
	const shell = await make(worker, "Shell", command)
	const started = /ses_\w+/.exec(await call(worker, "opencode.session.create", {}))![0]
	const far = await make(started, "Far", { type: "shell", command: `echo far >> ${beats}` })
	// Nobody knows: it doesn't run, and that is all.
	stands(worker, "unknown")
	expect((await run(shell)).lastOutput).toContain("can't be told")
	expect([lines(beats), (await server.look(project)).held, told().filter(({ home }) => home === project)]).toEqual([0, [], []])
	stands(worker, "less")
	expect((await run(shell)).lastOutput).toContain("The task is less.")
	expect((await run(far)).lastOutput).toContain("The task is less.")
	expect(lines(beats)).toBe(0)
	// No tool of an agent lets it go on: neither the one that made it nor another.
	for (const session of [worker, other]) {
		await call(session, "automation.pause", { id: shell })
		await call(session, "automation.resume", { id: shell })
		await call(session, "automation.update", { id: shell, action: { type: "shell", command: `echo changed >> ${beats}` } })
	}
	expect((await run(shell)).lastOutcome).toBe("failed")
	expect(lines(beats)).toBe(0)
	const reached = await server.shell(worker, `curl -s -o /dev/null -w '%{http_code}' -X POST ${server.url}/api/rpc/projectile-committing.setups/let_go`)
	expect(reached.output).toContain("401")
}, LIMIT)
