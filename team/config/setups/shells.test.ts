// Who gets the secrets of a command, and who doesn't. This process stands in for the server.

import { afterAll, beforeEach, expect, test } from "bun:test"
import { mkdtempSync, readFileSync, realpathSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Announced, Shells } from "./shells.ts"

const said: string[] = []
const shells = new Shells((what) => said.push(what))
const folder = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-cwd-")))
afterAll(() => {
	shells.clear()
	rmSync(folder, { recursive: true, force: true })
})
beforeEach(() => void said.splice(0))

const SECRET = "lamp-oil-4711"
const command = 'echo "${#LAMP}"'
const announce = (about: Partial<Announced> = {}) => shells.announce("/bin/bash", { command, cwd: folder, session: "ses_one", ...about }, { secrets: { LAMP: SECRET }, hide: [] })

async function run(words: string[], { session = "ses_one" as string | null, cwd = folder } = {}) {
	const child = Bun.spawn(words, { cwd, env: { PATH: process.env.PATH, ...(session && { OPENCODE_SESSION_ID: session }) }, stdout: "pipe", stderr: "pipe" })
	const [out, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
	return { out: out.trim(), errors, exit: await child.exited }
}
const refused = { out: "", exit: 1, errors: expect.stringContaining("only OpenCode can start this shell") }

test("the command that was announced gets them, once", async () => {
	const { path } = announce()
	expect(readFileSync(path, "utf8")).not.toContain(SECRET)
	expect(await run([path, "-c", command])).toMatchObject({ out: String(SECRET.length), exit: 0 })
	expect(await run([path, "-c", command])).toEqual(refused)
	expect(said).toEqual([expect.stringContaining("or it ran already")])
	// Nothing about the secret is said.
	expect(said.join("")).not.toContain(SECRET)
})

test("another command, session or folder gets nothing, and the right one still does", async () => {
	const { path } = announce()
	expect(await run([path, "-c", "env"])).toEqual(refused)
	expect(await run([path, "-c", command], { session: "ses_two" })).toEqual(refused)
	expect(await run([path, "-c", command], { session: null })).toEqual(refused)
	expect(await run([path, "-c", command], { cwd: tmpdir() })).toEqual(refused)
	expect(said.length).toBe(4)
	expect((await run([path, "-c", command])).out).toBe(String(SECRET.length))
})

test("nobody gets them who wasn't started by the server, such as another agent before the user's yes", async () => {
	const { path } = announce()
	// The same command, session and folder, but from a shell of an agent.
	const inside = await run(["/bin/sh", "-c", `'${path}' -c '${command}'; true`])
	expect(inside.out).toBe("")
	expect(said).toEqual([expect.stringContaining("OpenCode didn't start it")])
	expect((await run([path, "-c", command])).out).toBe(String(SECRET.length))
})

test("who claims to be the right process gets nothing: they go to that process", async () => {
	const long = 'sleep 1; echo "${#LAMP}"'
	const { path } = announce({ command: long })
	const right = Bun.spawn([path, "-c", long], { cwd: folder, env: { PATH: process.env.PATH, OPENCODE_SESSION_ID: "ses_one" }, stdout: "pipe" })
	const claim = (pipe: number) => fetch(`http://localhost/?pid=${right.pid}&pipe=${pipe}`, { unix: join(shells.folder, "socket") })
	// Also not into its output, before it asked itself.
	expect((await claim(1)).status).toBe(403)
	await Bun.sleep(400)
	for (const pipe of [0, 1, 2, 3, 4, 5]) expect([(await claim(pipe)).status, pipe]).toEqual([403, pipe])
	expect((await new Response(right.stdout).text()).trim()).toBe(String(SECRET.length))
	for (const pid of ["", "1", "x", "999999999"]) expect((await fetch(`http://localhost/?pid=${pid}&pipe=1`, { unix: join(shells.folder, "socket") })).status).toBe(403)
})

test("a command waits as long as the user does, and not after its call ended", async () => {
	const day = 24 * 60 * 60 * 1000
	const timers: { run: () => void; ms: number }[] = []
	const { setTimeout: real } = globalThis
	globalThis.setTimeout = ((run: () => void, ms: number) => (timers.push({ run, ms }), { unref() {} })) as unknown as typeof setTimeout
	try {
		const waiting = announce()
		// Nothing is going to end it by itself, in a day or ever.
		expect(timers.filter(({ ms }) => ms <= 365 * day)).toEqual([])
		waiting.ended(false)
		const well = announce({ command: "echo background" })
		well.ended(true)
		expect(timers.map(({ ms }) => ms)).toEqual([30_000])
	} finally {
		globalThis.setTimeout = real
	}
	expect(await run([announce({ command: "x" }).path, "-c", command])).toEqual(refused)
	expect((await run([announce({ command: "x" }).path, "-c", "echo background"])).out).toBe("background")
})

test("secrets of any size get through", async () => {
	const big = "x".repeat(100_000)
	const { path } = shells.announce("/bin/bash", { command, cwd: folder, session: "ses_one" }, { secrets: { LAMP: big }, hide: [big, "y".repeat(200_000)] })
	expect((await run([path, "-c", command])).out).toBe(String(big.length))
})
