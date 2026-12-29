// Programs that leave another one behind, which goes on writing where they wrote.

import { afterAll, expect, test } from "bun:test"
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { PLENTY, run } from "./run.ts"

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
	const [ran, ms] = await took(bash("sleep 20 & sleep 20; touch never", { limit: 300 }))
	expect(ran).toMatchObject({ late: true })
	expect(ran.exit).toBeUndefined()
	const stop = new AbortController()
	setTimeout(() => stop.abort(), 300)
	const [stopped] = await took(bash("sleep 20 & sleep 20; touch never", { signal: stop.signal }))
	expect(stopped.exit).toBeUndefined()
	expect(ms).toBeLessThan(5000)
	expect(existsSync(join(cwd, "never"))).toBe(false)
})
