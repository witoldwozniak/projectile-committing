// The time-out of requests for permission, with a clock that the test moves. With a real server it is in late.test.ts.

import { afterAll, beforeEach, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { homedir, tmpdir } from "node:os"
import { join, relative } from "node:path"
import { type Asked, type Lapsed, Lapses, Refusal, TICK_MS } from "./lapses.ts"

const LIMIT = 60_000
const folder = mkdtempSync(join(tmpdir(), "projectile-committing-lapses-"))
afterAll(() => rmSync(folder, { recursive: true, force: true }))

let clock: { running: number; day: number }
let stored: Map<string, Lapsed>
let denied: { session: string; request: string; words: string }[]
let heard: { root: string; about: string; allowed: boolean; same: boolean }[]
/** Requests that the user answered before the program could. */
let faster: Set<string>
let alone: Set<string>
let trouble: unknown[]
let meanwhile: (() => Promise<void>) | undefined
let refuses: string | undefined
/** Where conversations work that aren't in `folder`. */
let places: Map<string, string>
const placeOf = (session: string) => places.get(session) ?? folder

const make = () =>
	new Lapses({
		limit: () => LIMIT,
		running: () => clock.running,
		now: () => clock.day,
		root: async (session) => session.split("/")[0]!,
		folder: async (session) => placeOf(session),
		deny: async (session, request, words) => {
			await meanwhile?.()
			if (faster.has(request)) return false
			denied.push({ session, request, words })
			return true
		},
		decided: async (root, one, allowed, same) => {
			if (refuses) throw new Error(refuses)
			heard.push({ root, about: one.about, allowed, same })
		},
		isThere: async (root) => !alone.has(root),
		keep: async (id, one) => void (one ? stored.set(id, one) : stored.delete(id)),
		kept: async () => [...stored.values()],
		changed: () => {},
		words: (all) => `nobody answered ${all.length}`,
		problem: (problem) => trouble.push(problem),
	})
let lapses: Lapses

beforeEach(async () => {
	clock = { running: 0, day: 1_800_000_000_000 }
	;[stored, denied, heard, faster, alone, trouble, meanwhile, refuses] = [new Map(), [], [], new Set(), new Set(), [], undefined, undefined]
	places = new Map()
	lapses = make()
	await lapses.tick()
})

/** Time passes. No window asks for anything meanwhile. */
async function pass(ms: number) {
	for (let left = ms; left > 0; left -= TICK_MS) {
		clock.running += TICK_MS
		clock.day += TICK_MS
		await lapses.tick()
	}
}

let calls = 0
/** An agent wants to run a command: the call begins, and it is asked about. */
function step(command: string, more: { session?: string; message?: string; tool?: string; input?: object; action?: string; resources?: string[]; codemode?: boolean } = {}): Asked {
	const { session = "one", message = `msg_${++calls}`, tool = "shell", input = { command }, resources = [command], codemode = false } = more
	const action = more.action ?? tool
	const call = { sessionID: session, messageID: message, id: `call_${++calls}` }
	lapses.begins(call, tool, input, placeOf(session), codemode)
	return { id: `per_${calls}`, sessionID: session, action, resources, source: { messageID: message, id: call.id } }
}
const asks = async (...all: Parameters<typeof step>) => {
	const asked = step(...all)
	await lapses.asked(asked)
	return asked
}
const open = () => lapses.told().denied.map(({ id }) => id)
const callOf = ({ sessionID, source }: Asked) => ({ sessionID, messageID: source!.messageID, id: source!.id })

test("a request that nobody answers is denied after the time, and stands there", async () => {
	const { id } = await asks("git push", { session: "one/helper" })
	expect(lapses.told().waits).toEqual([{ id, until: clock.day + LIMIT }])
	await pass(LIMIT - TICK_MS)
	expect(denied).toEqual([])
	await pass(TICK_MS)
	expect(denied).toEqual([{ session: "one/helper", request: id, words: "nobody answered 1" }])
	expect(lapses.told()).toEqual({ waits: [], denied: [{ id, session: "one/helper", root: "one", action: "shell", folder, about: "git push", why: "", at: clock.day, same: true }] })
	expect(trouble).toEqual([])
})

test("the window is told what the example says", async () => {
	const { told } = await Bun.file(join(import.meta.dir, "../../../format/tasks/requests.json")).json()
	const { session, root, about, at, until } = { ...told.denied[0], ...told.waits[0] }
	const before = lapses.around
	lapses = new Lapses({ ...before, root: async (id) => (id === session ? root : id) })
	await lapses.tick()
	for (const id of [session, root]) places.set(id, told.denied[0].folder)
	await lapses.asked({ ...step(about, { session }), id: told.denied[0].id })
	await pass(LIMIT)
	await lapses.asked({ ...step("bun publish", { session: "other" }), id: told.waits[0].id })
	const is = lapses.told()
	expect({ waits: is.waits.map((one) => ({ ...one, until })), denied: is.denied.map((one) => ({ ...one, at })) }).toEqual(told)
})

test("the time counts the same whether or not a window is open", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT / 2)
	// One opens, and closes again.
	expect((await lapses.all()).waits).toEqual([{ id, until: clock.day + LIMIT / 2 }])
	await pass(LIMIT / 2 - TICK_MS)
	expect(denied).toEqual([])
	await pass(TICK_MS)
	expect(denied).toHaveLength(1)
	// The next one that opens shows it.
	expect((await lapses.all()).denied.map((one) => one.id)).toEqual([id])
})

test("a clock that jumps and a computer that slept deny nothing early", async () => {
	await asks("git push")
	clock.day += 24 * 3_600_000
	await pass(TICK_MS)
	expect(denied).toEqual([])
	clock.running += 24 * 3_600_000
	await lapses.tick()
	expect(denied).toEqual([])
	clock.day -= 48 * 3_600_000
	await pass(LIMIT - 10 * TICK_MS)
	expect(denied).toEqual([])
	await pass(10 * TICK_MS)
	expect(denied).toHaveLength(1)
})

test("an answer just before counts, and leaves nothing behind", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT - TICK_MS)
	await lapses.answered(id, true)
	await pass(LIMIT)
	expect([denied, open()]).toEqual([[], []])
})

test("an answer in the same moment counts once, and the user's wins", async () => {
	const { id } = await asks("git push")
	faster.add(id)
	// The event of their answer comes while it is being denied, or after it.
	meanwhile = () => lapses.answered(id, true)
	await pass(LIMIT)
	expect([denied, open(), stored.size]).toEqual([[], [], 0])
	meanwhile = undefined
	const late = await asks("git pull")
	faster.add(late.id)
	await pass(LIMIT)
	await lapses.answered(late.id, true)
	expect([denied, open(), stored.size]).toEqual([[], [], 0])
})

test("requests of one message are denied together, when the youngest waited long enough", async () => {
	const first = await asks("git push", { message: "msg_same" })
	await pass(LIMIT / 2)
	const second = await asks("git fetch", { message: "msg_same" })
	const other = await asks("ls", { session: "two" })
	await pass(LIMIT / 2)
	expect(denied).toEqual([])
	expect(new Set(lapses.told().waits.map(({ until }) => until)).size).toBe(1)
	await pass(LIMIT / 2)
	expect(denied.map(({ request }) => request).sort()).toEqual([first.id, other.id].sort())
	expect(open().sort()).toEqual([first.id, second.id, other.id].sort())
})

test("one of them that the user allowed isn't said to be denied", async () => {
	const first = await asks("git push", { message: "msg_same" })
	const second = await asks("git fetch", { message: "msg_same" })
	await pass(LIMIT - TICK_MS)
	await lapses.answered(first.id, true)
	await pass(TICK_MS)
	expect(denied.map(({ request }) => request)).toEqual([second.id])
	expect(open()).toEqual([second.id])
})

test("a yes afterwards counts once, in that conversation and for that step", async () => {
	const { id } = await asks("git push", { session: "one/helper" })
	await pass(LIMIT)
	await lapses.answer(id, true)
	expect(heard).toEqual([{ root: "one", about: "git push", allowed: true, same: true }])
	expect(open()).toEqual([])
	for (const other of [step("git push --force"), step("git push", { session: "two" }), step("git push", { input: { command: "git push", background: true } }), step("git push", { action: "external_directory", resources: ["/"] })]) expect(await lapses.judge(other)).toBeUndefined()
	const again = step("git push", { input: { command: "git push", description: "In other words" } })
	expect(await lapses.judge(again)).toBe("allow")
	// It is asked about in parts, and another call doesn't get it too.
	expect(await lapses.judge(again)).toBe("allow")
	expect(await lapses.judge(step("git push"))).toBeUndefined()
	lapses.ends(callOf(again))
	expect(await lapses.judge(step("git push"))).toBeUndefined()
	expect(lapses.answer(id, true)).rejects.toThrow(Refusal)
})

test("a yes that nobody used in time is over", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	await lapses.answer(id, true)
	await pass(LIMIT + TICK_MS)
	expect(await lapses.judge(step("git push"))).toBeUndefined()
})

test("a file that the command names and that changed since is asked about anew", async () => {
	mkdirSync(join(folder, "tools"), { recursive: true })
	for (const [script, command] of [["run.sh", "bash run.sh"], ["tools/go.sh", "cd tools && ./go.sh"]] as const) {
		const write = (text: string) => writeFileSync(join(folder, script), text)
		const late = async () => {
			write("echo one")
			const { id } = await asks(command)
			await pass(LIMIT)
			return id
		}
		// Before the yes,
		let id = await late()
		write("rm -r .")
		await lapses.answer(id, true)
		expect(heard.at(-1)).toMatchObject({ allowed: true, same: false })
		expect(await lapses.judge(step(command))).toBeUndefined()
		// and after it.
		id = await late()
		await lapses.answer(id, true)
		expect(heard.at(-1)).toMatchObject({ allowed: true, same: true })
		write("rm -r .")
		expect(await lapses.judge(step(command))).toBeUndefined()
		write("echo one")
		expect(await lapses.judge(step(command))).toBeUndefined()
	}
})

test("what isn't shown as a whole is asked about once more", async () => {
	const edit = { tool: "edit", resources: ["a.md"], input: { path: "a.md", oldString: "a", newString: "b" } }
	const all = [
		await asks("", edit),
		await asks(`echo ${"x".repeat(5000)}`),
		await asks("", { tool: "execute", action: "shell", resources: ["ls"], input: { code: "whatever()" } }),
		await asks("", { tool: "automation_create", action: "shell", resources: ["ls"], input: { name: "Each hour" } }),
	]
	await pass(LIMIT)
	for (const { id } of all) expect(lapses.told().denied.find((one) => one.id === id)?.same).toBe(false)
	await lapses.answer(all[0]!.id, true)
	expect(heard).toEqual([{ root: "one", about: expect.stringContaining("a.md"), allowed: true, same: false }])
	expect(await lapses.judge(step("", edit))).toBeUndefined()
})

test("everything about a step is shown, also what stands beside the command", async () => {
	await asks("npm publish", { input: { command: "npm publish", workdir: "/elsewhere", background: true, timeout: 5 } })
	await pass(LIMIT)
	expect(lapses.told().denied[0]!).toMatchObject({ about: 'npm publish\n{"workdir":"/elsewhere","background":true}', folder: "/elsewhere" })
	// For another tool than the shell the same names can be what it is about.
	for (const [input, resources] of [[{ title: "Lamp", description: "It is out", timeout: 5 }, ["*"]], [{ from: "a", to: "b" }, ["a", "b"]], [{ what: "*" }, ["*"]]] as const) {
		const { id } = await asks("", { tool: "lamp_report", input, resources: [...resources] })
		await pass(LIMIT)
		const { about } = lapses.told().denied.find((one) => one.id === id)!
		expect(about).toContain(JSON.stringify(input))
	}
})

test("a late yes counts for exactly what the user saw", async () => {
	const elsewhere = mkdtempSync(join(tmpdir(), "projectile-committing-lapses-"))
	try {
		const late = async (...all: Parameters<typeof step>) => {
			const { id } = await asks(...all)
			await pass(LIMIT)
			return id
		}
		// The agent is somewhere else before the yes, and after it.
		let id = await late("git push")
		places.set("one", elsewhere)
		await lapses.answer(id, true)
		expect(heard.at(-1)).toMatchObject({ allowed: true, same: false })
		expect(await lapses.judge(step("git push"))).toBeUndefined()
		places.delete("one")
		id = await late("git push")
		await lapses.answer(id, true)
		expect(heard.at(-1)).toMatchObject({ allowed: true, same: true })
		places.set("one", elsewhere)
		expect(await lapses.judge(step("git push"))).toBeUndefined()
		places.delete("one")
		// It began here, and the conversation moved before it was asked about.
		const began = step("git push")
		places.set("one", elsewhere)
		expect(await lapses.judge(began)).toBe("allow")
		places.delete("one")
		// A helper in another folder than the one that started it.
		places.set("one/helper", elsewhere)
		id = await late("git fetch", { session: "one/helper" })
		// The line says so before the yes.
		expect(lapses.told().denied.at(-1)).toMatchObject({ id, folder: elsewhere, root: "one", same: false })
		await lapses.answer(id, true)
		expect(heard.at(-1)).toMatchObject({ same: false })
		for (const session of ["one", "one/helper"]) expect(await lapses.judge(step("git fetch", { session }))).toBeUndefined()
		// One in the same folder.
		id = await late("git fetch", { session: "one/other" })
		expect(lapses.told().denied.at(-1)).toMatchObject({ id, folder, same: true })
		await lapses.answer(id, true)
		expect(await lapses.judge(step("git fetch"))).toBe("allow")
		// Each word of a tool counts, whatever its name is.
		const report = (description: string): Parameters<typeof step> => ["", { tool: "lamp_report", resources: ["*"], input: { description } }]
		id = await late(...report("It is out"))
		await lapses.answer(id, true)
		expect(heard.at(-1)).toMatchObject({ same: true })
		expect(await lapses.judge(step(...report("It is on")))).toBeUndefined()
		expect(await lapses.judge(step(...report("It is out")))).toBe("allow")
	} finally {
		rmSync(elsewhere, { recursive: true, force: true })
	}
})

test("in doubt the agent asks once more, and the line says so", async () => {
	const many = Array.from({ length: 401 }, (_, at) => `w${at}`).join(" ")
	for (let at = 0; at < 6; at++) mkdirSync(join(folder, `f${at}`), { recursive: true })
	writeFileSync(join(folder, "large"), Buffer.alloc(4 * 1024 * 1024 + 1))
	const unsure = ["sh *.sh", "sh go.s?", "sh $SCRIPT", "sh $(cat which)", "sh `cat which`", "sh go{1,2}.sh", "sh ~other/go.sh", "sh my\\ go.sh", 'sh g"o.sh"', "sh 'go.sh", "cd && sh go.sh", "cd - && sh go.sh", "HOME=/x sh ~/go.sh", `sh go.sh ${many}`, "ls f0 f1 f2 f3 f4 f5 && sh go.sh", "sh large"]
	const sure = ["git push origin HEAD~1", "git commit -m 'It is done'", "cd f0 && sh go.sh", "VAR=1 sh --file=go.sh"]
	for (const command of [...unsure, ...sure]) {
		const { id } = await asks(command)
		await pass(LIMIT)
		expect([command, lapses.told().denied.find((one) => one.id === id)?.same]).toEqual([command, sure.includes(command)])
		await lapses.answer(id, true)
		expect([command, await lapses.judge(step(command))]).toEqual([command, sure.includes(command) ? "allow" : undefined])
	}
})

test("a file that is named in another way is noticed too", async () => {
	mkdirSync(join(folder, "a/b"), { recursive: true })
	const home = relative(homedir(), folder)
	for (const [file, command] of [["go.sh", `sh ~/${home}/go.sh`], ["go.sh", `sh $HOME/${home}/go.sh`], ["go.sh", `sh "${"$"}{HOME}/${home}/go.sh"`], ["my go.sh", 'sh "my go.sh"'], ["build:all.sh", "sh build:all.sh"], ["a,b.sh", "sh a,b.sh"], ["a=b.sh", "sh ./a=b.sh"], ["{a}.sh", "sh {a}.sh;ls"], ["a/b/go.sh", "cd a && cd b && sh go.sh"]] as const) {
		writeFileSync(join(folder, file), "echo one")
		const { id } = await asks(command)
		await pass(LIMIT)
		await lapses.answer(id, true)
		expect([command, heard.at(-1)?.same]).toEqual([command, true])
		writeFileSync(join(folder, file), "echo two")
		expect([command, await lapses.judge(step(command))]).toEqual([command, undefined])
	}
})

test("no yes counts inside a script, where OpenCode names each step by the script", async () => {
	const inside = () => {
		const outer = step("", { tool: "execute", action: "shell", resources: ["git push"], input: { code: "both()" } })
		return [outer, { ...outer, id: `${outer.id}_second` }] as const
	}
	const [first, second] = inside()
	await lapses.asked(first)
	await lapses.asked(second)
	await pass(LIMIT)
	for (const id of open()) await lapses.answer(id, true)
	expect(heard.map(({ same }) => same)).toEqual([false, false])
	for (const one of inside()) expect(await lapses.judge(one)).toBeUndefined()
	// Each step of a script begins with an id of its own, which a request could name.
	const own = () => step("git push", { codemode: true })
	const asked = [own(), own()]
	for (const one of asked) await lapses.asked(one)
	await pass(LIMIT)
	expect(lapses.told().denied.map(({ same }) => same)).toEqual([false, false])
	for (const { id } of asked) await lapses.answer(id, true)
	expect(heard.slice(2).map(({ same }) => same)).toEqual([false, false])
	for (const one of [own(), own()]) expect(await lapses.judge(one)).toBeUndefined()
	// And a yes for the same step without a script counts for that one only.
	const { id } = await asks("git push")
	await pass(LIMIT)
	await lapses.answer(id, true)
	expect(heard.at(-1)).toMatchObject({ same: true })
	expect(await lapses.judge(own())).toBeUndefined()
	expect(await lapses.judge(step("git push"))).toBe("allow")
})

test("one that comes to a message that is just being denied waits its time, or stands there as denied too", async () => {
	const first = await asks("git push", { message: "msg_same" })
	// While the lines are written down.
	const { around } = lapses
	const keep = around.keep
	let second: Asked | undefined
	around.keep = async (...all) => {
		await keep(...all)
		second ??= await asks("git fetch", { message: "msg_same" })
	}
	await pass(LIMIT)
	expect([denied, open(), stored.size]).toEqual([[], [], 0])
	await pass(LIMIT)
	expect(open().sort()).toEqual([first.id, second!.id].sort())
	// While OpenCode denies the others. It says of each that it was denied.
	for (const isLate of [false, true]) {
		const session = `other ${isLate}`
		const other = await asks("git push", { session, message: "msg_other" })
		let along: Asked | undefined
		const says = async () => {
			for (const { id } of [other, along!]) await lapses.answered(id, false)
		}
		meanwhile = async () => {
			along = await asks("git fetch", { session, message: "msg_other" })
			if (!isLate) await says()
		}
		await pass(LIMIT)
		meanwhile = undefined
		if (isLate) await says()
		expect((await lapses.open(session)).map(({ id }) => id).sort()).toEqual([other.id, along!.id].sort())
		expect(lapses.told().waits).toEqual([])
		// Nobody was there, so the same again is still denied at once.
		expect(await lapses.judge(step("git fetch", { session }))).toEqual({ deny: "nobody answered 1" })
	}
})

test("a long request that only begins like another leaves that one's line", async () => {
	const long = (end: string) => `echo ${"x".repeat(5000)}${end}`
	const { id } = await asks(long("a"))
	await pass(LIMIT)
	await asks(long("b"))
	expect(open()).toEqual([id])
	lapses.back()
	await asks(long("a"))
	expect(open()).toEqual([])
})

test("the same again is refused at once while the user is away, and asked about when they are back", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	expect(await lapses.judge(step("git push"))).toEqual({ deny: "nobody answered 1" })
	expect(await lapses.judge(step("git fetch"))).toBeUndefined()
	await pass(TICK_MS)
	lapses.back()
	expect(await lapses.judge(step("git push"))).toBeUndefined()
	// Then it stands there as a request, and not twice.
	await asks("git push")
	expect(open()).toEqual([])
	expect(stored.has(id)).toBe(false)
})

test("no puts it away, and nothing is allowed", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	await lapses.answer(id, false)
	expect(heard).toEqual([{ root: "one", about: "git push", allowed: false, same: false }])
	expect([open(), stored.size]).toEqual([[], 0])
	expect(await lapses.judge(step("git push"))).toBeUndefined()
})

test("an agent that can't go on leaves the line where it was, and has no yes", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	refuses = "Its task was ended."
	expect(lapses.answer(id, true)).rejects.toThrow("Its task was ended.")
	await Bun.sleep(20)
	expect([open(), stored.size]).toEqual([[id], 1])
	expect(await lapses.judge(step("git push"))).toBeUndefined()
})

test("after a restart the line is there, and a yes has the agent ask once more", async () => {
	const { id } = await asks("git push")
	await pass(LIMIT)
	lapses = make()
	expect((await lapses.all()).denied).toMatchObject([{ id, about: "git push", same: false }])
	await lapses.answer(id, true)
	expect(heard).toMatchObject([{ allowed: true, same: false }])
	expect(await lapses.judge(step("git push"))).toBeUndefined()
})

test("what nobody can answer any more goes", async () => {
	const waits = await asks("git push")
	lapses.ended("one")
	expect(lapses.told().waits).toEqual([])
	await pass(LIMIT)
	expect([denied, open()]).toEqual([[], []])
	void waits
	const { id } = await asks("git push", { session: "two" })
	await pass(LIMIT)
	expect(open()).toEqual([id])
	alone.add("two")
	await lapses.look()
	expect([open(), stored.size]).toEqual([[], 0])
})
