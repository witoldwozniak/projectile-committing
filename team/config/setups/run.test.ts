// Programs that leave another one behind, which goes on writing where they wrote.

import { afterAll, expect, test } from "bun:test"
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { Forms } from "./forms.ts"
import { hiddenIn, PLENTY, run } from "./run.ts"

const cwd = mkdtempSync(join(tmpdir(), "projectile-committing-run-"))
afterAll(() => rmSync(cwd, { recursive: true, force: true }))
const bash = (command: string, options: Partial<Parameters<typeof run>[1]> = {}) => run(["bash", "-c", command], { cwd, env: process.env, ...options })
async function took<T>(does: Promise<T>): Promise<[T, number]> {
	const start = performance.now()
	return [await does, performance.now() - start]
}

test("a program that leaves a silent one behind is through when it ends itself", async () => {
	const [ran, ms] = await took(bash("sleep 20 & echo $! > silent; echo out; echo wrong >&2; exit 3"))
	process.kill(Number(readFileSync(join(cwd, "silent"), "utf8")))
	expect(ran).toEqual({ exit: 3, out: "out\n", errors: "wrong\n", late: false, cut: false })
	expect(ms).toBeLessThan(5000)
})

test("one that leaves a talkative one behind is through too, and that one goes on", async () => {
	const beats = join(cwd, "beats")
	const [ran, ms] = await took(bash(`(for i in $(seq 100); do echo beat; echo x >> ${beats}; sleep 0.05; done) & echo out`, { limit: 4000 }))
	expect([ran.exit, ran.late, ran.out.includes("out\n")]).toEqual([0, false, true])
	expect(ms).toBeLessThan(4000)
	// Writing where nobody reads any more would end it.
	await Bun.sleep(5500)
	expect(readFileSync(beats, "utf8").split("\n").length - 1).toBe(100)
}, 20_000)

test("nothing that the program itself wrote is missing, also when the server hardly gets to read", async () => {
	// Each turn of the server takes longer than all that is waited for otherwise.
	for (const ms of [1, 40, 1100]) {
		const busy = setInterval(() => Bun.sleepSync(ms), 1)
		try {
			const all = await Promise.all(Array.from({ length: 6 }, () => bash("sleep 60 >&2 & echo $! >> many; seq 60000", { most: PLENTY })))
			for (const { out } of all) expect([ms, out.trim().split("\n").length]).toEqual([ms, 60_000])
		} finally {
			clearInterval(busy)
		}
	}
	for (const pid of readFileSync(join(cwd, "many"), "utf8").trim().split("\n")) process.kill(Number(pid))
}, 60_000)

test("a limit and a stop end the whole group, as long as the program runs itself", async () => {
	const [ran, ms] = await took(bash("sleep 20 & echo $! > child; sleep 20; touch never", { limit: 300 }))
	expect(ran).toMatchObject({ late: true })
	expect(ran.exit).toBeUndefined()
	const lives = () => existsSync(`/proc/${readFileSync(join(cwd, "child"), "utf8").trim()}/cmdline`) && readFileSync(`/proc/${readFileSync(join(cwd, "child"), "utf8").trim()}/cmdline`, "utf8") !== ""
	for (let wait = 0; wait < 40 && lives(); wait++) await Bun.sleep(25)
	expect(lives()).toBe(false)
	const stop = new AbortController()
	setTimeout(() => stop.abort(), 300)
	const [stopped] = await took(bash("sleep 20 & sleep 20; touch never", { signal: stop.signal }))
	expect(stopped.exit).toBeUndefined()
	expect(ms).toBeLessThan(5000)
	expect(existsSync(join(cwd, "never"))).toBe(false)
})

test("a secret of which only a part is read doesn't show in part", async () => {
	const secret = "correct-horse-battery-staple"
	const hide = [secret]
	// The one that was left behind writes the rest after nobody listens any more.
	const open = await bash(`(printf 'key: ${secret.slice(0, 20)}'; sleep 1; printf '${secret.slice(20)}') & sleep 0.1`, { hide })
	expect(open.out).toBe("key: [hidden]")
	// Only the end is kept, and that begins in the middle of it.
	const cut = await bash(`printf '${secret} is the key'`, { hide, most: 20 })
	expect([cut.out, cut.cut]).toEqual(["[hidden] is the key", true])
	// A limit or a stop comes in the middle of it.
	const half = `printf 'key: ${secret.slice(0, 20)}'; sleep 20`
	expect(await bash(half, { hide, limit: 300 })).toMatchObject({ out: "key: [hidden]", late: true })
	const stop = new AbortController()
	setTimeout(() => stop.abort(), 300)
	expect((await bash(`exec >&2; ${half}`, { hide, signal: stop.signal })).errors).toBe("key: [hidden]")
	// What only looks a little like it stays, and so does all of an output that is whole.
	expect((await bash("sleep 1 & printf 'a decor'", { hide })).out).toBe("a decor")
	expect((await bash("printf 'it is correct'", { hide })).out).toBe("it is correct")
})

test("a secret is hidden wherever an error holds it, and the error stays what it is", () => {
	class Refused extends Error {
		constructor(message: string, readonly reason: { _tag: string; body: string }) {
			super(message)
		}
	}
	const inner = Object.assign(Object.create({ kind: "inner" }), { _tag: "Reason", body: "it said lamp-oil-4711", at: new Date(0) })
	const error = new Refused("lamp-oil-4711 is wrong", inner)
	error.cause = { again: error, all: ["6c616d702d6f696c2d34373131", 7, null] }
	const forms = new Forms(["lamp-oil-4711"])
	const clean = hiddenIn({ error, name: "x" }, forms).error
	expect(clean).toBeInstanceOf(Refused)
	expect([clean.message, clean.reason.body, (clean.reason as any).kind, (clean.reason as any).at]).toEqual(["[hidden] is wrong", "it said [hidden]", "inner", new Date(0)])
	expect((clean.cause as any).again).toBe(clean)
	expect((clean.cause as any).all).toEqual(["[hidden]", 7, null])
	expect(clean.stack).not.toContain("lamp-oil")
	// What it was made of isn't changed, and without a secret it is the same one.
	expect(error.message).toBe("lamp-oil-4711 is wrong")
	const other = new Refused("another", { _tag: "Reason", body: "" })
	expect(hiddenIn(other, forms)).toBe(other)
})
