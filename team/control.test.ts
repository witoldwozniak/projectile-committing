import { afterEach, beforeEach, expect, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, rmSync, statSync } from "node:fs"
import { connect, createServer, type Socket } from "node:net"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { asksFor, claim, ended, hold, send, teamName, works, type Request, type Work } from "./control.ts"

let folder: string
let path: string

beforeEach(() => {
	folder = mkdtempSync(join(tmpdir(), "projectile-committing-control-"))
	path = join(folder, "control.sock")
})

afterEach(() => rmSync(folder, { recursive: true, force: true }))

const open: Request = { kind: "open", fresh: false }

/** A start in a process of its own. It says `runs` or `handed over`, and ends when it's told to stop. */
function start() {
	const script = `import { claim } from ${JSON.stringify(join(import.meta.dir, "control.ts"))}
		const claimed = await claim(${JSON.stringify(path)}, ${JSON.stringify(open)}, async (request) => {
			if (request.kind !== "stop") return
			claimed.close()
			await Bun.sleep(300)
			console.log("ended")
			process.exit()
		})
		console.log(claimed ? "runs" : "handed over")`
	const child = Bun.spawn([process.execPath, "-e", script], { stdout: "pipe" })
	const lines = child.stdout.pipeThrough(new TextDecoderStream()).getReader()
	return { child, says: async () => (await lines.read()).value?.trim() }
}

test("a later start hands its request to the running team", async () => {
	const taken: Request[] = []
	const running = await claim(path, open, (request) => taken.push(request))
	expect(running).toBeDefined()
	expect(await claim(path, { kind: "open", fresh: true, token: "front" }, () => {})).toBeUndefined()
	expect(await send(path, { kind: "stop" })).toBe(true)
	expect(taken).toEqual([{ kind: "open", fresh: true, token: "front" }, { kind: "stop" }])
	expect(statSync(path).mode & 0o777).toBe(0o600)
	running?.close()
	running?.release()
	const next = await claim(path, open, () => {})
	expect(next).toBeDefined()
	next?.close()
	next?.release()
})

test("whoever couldn't become the running team can try again", async () => {
	// In the way of the socket.
	mkdirSync(path)
	await expect(claim(path, open, () => {})).rejects.toThrow()
	rmSync(path, { recursive: true })
	const began = Date.now()
	const running = await claim(path, open, () => {})
	expect(running).toBeDefined()
	expect(Date.now() - began).toBeLessThan(1000)
	running?.close()
	running?.release()
})

test("a home folder with a long path has a team too", async () => {
	const long = join(folder, "long".repeat(20), "er".repeat(80), "control.sock")
	mkdirSync(dirname(long), { recursive: true })
	const taken: Request[] = []
	expect(await send(long, open)).toBe(false)
	const running = await claim(long, open, (request) => taken.push(request))
	expect(await claim(long, open, () => {})).toBeUndefined()
	expect([taken, statSync(long).mode & 0o777]).toEqual([[open], 0o600])
	running?.close()
	running?.release()
	await Bun.sleep(50)
	expect([existsSync(long), await send(long, open)]).toEqual([false, false])
})

test("a request that can't be read isn't taken, and the next one is", async () => {
	const taken: Request[] = []
	const running = await claim(path, open, (request) => taken.push(request))
	const answer = (request: string) =>
		new Promise<string>((resolve) => {
			let said = ""
			const socket = connect(path, () => socket.write(`${request}\n`))
			socket.on("data", (data) => (said += data))
			socket.on("close", () => resolve(said))
		})
	for (const wrong of ["{", "null", "5", '"x"', "[]", "{}", '{"kind":"open"}', '{"kind":"open","fresh":1}', '{"kind":"open","fresh":true,"token":5}', '{"kind":"close"}'])
		expect([wrong, await answer(wrong)]).toEqual([wrong, ""])
	expect(await send(path, open)).toBe(true)
	expect(taken).toEqual([open])
	running?.close()
	running?.release()
})

test("a team says whether it works, and whatever isn't clear is unknown", async () => {
	expect(await works(path)).toBeUndefined()
	let says: () => Promise<Work> = async () => "rests"
	const running = await claim(path, open, () => {}, () => says())
	expect(await works(path)).toBe("rests")
	says = async () => "works"
	expect(await works(path)).toBe("works")
	says = async () => "unknown"
	expect(await works(path)).toBe("unknown")
	says = () => Promise.reject(new Error("no answer"))
	expect(await works(path)).toBe("unknown")
	running?.close()
	running?.release()
})

test.each([
	["refuses a question that it doesn't know", ""],
	["takes it for a click on the icon", "ok\n"],
])("an older team that %s may be at work", async (_, answer) => {
	const older = createServer((socket) => socket.on("data", () => socket.end(answer)))
	await new Promise<void>((resolve) => older.listen(path, resolve))
	expect(await works(path)).toBe("unknown")
	older.close()
})

test("nothing is running before the first start", async () => {
	expect(await send(path, { kind: "stop" })).toBe(false)
})

test("after a crash, only one of the starts at the same moment runs", async () => {
	const crashed = start()
	expect(await crashed.says()).toBe("runs")
	crashed.child.kill("SIGKILL")
	await crashed.child.exited
	expect(statSync(path).isSocket()).toBe(true)

	const starts = Array.from({ length: 6 }, start)
	const said = await Promise.all(starts.map((each) => each.says()))
	expect(said.toSorted()).toEqual([...Array(5).fill("handed over"), "runs"])
	expect(await send(path, { kind: "stop" })).toBe(true)
})

test("a start while the team stops waits for its end and then runs", async () => {
	const first = start()
	expect(await first.says()).toBe("runs")
	await send(path, { kind: "stop" })
	const second = start()
	expect(await second.says()).toBe("runs")
	expect(first.child.exitCode).toBe(0)
	await send(path, { kind: "stop" })
})

test("a team that took the stop and says nothing more just ends, however it falls silent", async () => {
	// It is reached until it has ended, but nobody listens there any more.
	const silent: Socket[] = []
	const falls = { quiet: (socket: Socket) => void silent.push(socket), away: (socket: Socket) => void socket.resetAndDestroy() }
	for (const [name, does] of Object.entries(falls)) {
		const place = `${path}-${name}`
		const team = createServer(does)
		await new Promise<void>((ready) => team.listen(place, ready))
		const held = await hold(teamName(place))
		const asked = Date.now()
		expect([name, await asksFor(place, 1500)]).toEqual([name, false])
		expect(Date.now() - asked).toBeLessThan(3000)
		const ends = ended(place)
		await Bun.sleep(1500)
		held!.close()
		await ends
		for (const socket of silent.splice(0)) socket.destroy()
		team.close()
	}
}, 20_000)
