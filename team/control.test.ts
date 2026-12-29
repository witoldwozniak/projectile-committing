import { afterEach, beforeEach, expect, test } from "bun:test"
import { mkdtempSync, rmSync, statSync } from "node:fs"
import { connect } from "node:net"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { claim, send, type Request } from "./control.ts"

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
