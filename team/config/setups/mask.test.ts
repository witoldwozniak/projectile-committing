import { afterAll, expect, test } from "bun:test"
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { HIDDEN } from "./run.ts"
import { Shims } from "./shims.ts"

const shims = new Shims()
afterAll(() => shims.clear())

async function masked(command: string, secrets: Record<string, string>, hide: string[] = []) {
	const child = Bun.spawn([shims.shell("/bin/bash", { secrets, hide }), "-c", command], { env: { PATH: process.env.PATH }, stdin: "ignore", stdout: "pipe", stderr: "pipe" })
	const [out, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
	await child.exited
	return { out, errors, exit: child.exitCode, signal: child.signalCode }
}

test("a shell works once, and leaves nothing behind", async () => {
	const path = shims.shell("/bin/bash", { secrets: { S: "lamp-oil" }, hide: [] })
	expect(readFileSync(path, "utf8")).not.toContain("lamp-oil")
	const child = Bun.spawn([path, "-c", 'echo "${#S}"; env'], { stdout: "pipe" })
	const said = await new Response(child.stdout).text()
	expect(said).toStartWith("8\n")
	expect(said).not.toContain("PROJECTILE_COMMITTING")
	expect(existsSync(path)).toBe(false)
})

test("a secret is hidden wherever the output is cut, and what only looks like one stays", async () => {
	const secret = "aab-aac-aab"
	const pieces = Array.from({ length: secret.length - 1 }, (_, at) => `printf '%s' '${secret.slice(0, at + 1)}'; sleep 0.02; printf '%s\\n' '${secret.slice(at + 1)}'`)
	expect((await masked(pieces.join("\n"), { S: secret })).out).toBe(`${HIDDEN}\n`.repeat(secret.length - 1))
	expect((await masked("printf 'aab-aab-aac-aab-aa'", { S: secret })).out).toBe(`aab-${HIDDEN}-aa`)
	expect((await masked("printf 'aab-aa'", { S: secret })).out).toBe("aab-aa")
})

test("the longer of two secrets is hidden, and each line of one with several", async () => {
	const { out } = await masked('echo "$LONG"; echo "$SHORT"; echo "$KEY"; echo second-line', { SHORT: "lamp", LONG: "lamp-post", KEY: "first-line\nsecond-line\n" })
	// The line break at the end of the third is a part of it.
	expect(out).toBe(`${HIDDEN}\n`.repeat(4))
})

test("everything else is as without it", async () => {
	expect(await masked("echo out; echo err >&2; exit 7", { S: "x-x-x" })).toEqual({ out: "out\n", errors: "err\n", exit: 7, signal: null })
	expect((await masked("kill -TERM $$", { S: "x-x-x" })).signal).toBe("SIGTERM")
	expect((await masked("head -c 5000000 /dev/zero | tr '\\0' a", { S: "aaab" })).out.length).toBe(5_000_000)
	expect((await masked("env", { S: "x-x-x" })).out).not.toContain("PROJECTILE_COMMITTING")
})

test("a sign-in of the server is hidden too, and the command doesn't get it", async () => {
	expect((await masked("echo a server-password b; env", {}, ["server-password", "another-one"])).out).toMatch(/^a \[hidden\] b\n(?!.*(another-one|\[hidden\]))/s)
})

test("a secret as Base64 is hidden, wherever it stands in what was encoded", async () => {
	const secret = "lamp?oil~4711>and-more"
	const ways = ["", "a", "ab", "abc", "user:"].flatMap((before) => ["", "z", ":\\n"].flatMap((behind) => ["base64 -w0", "base64 -w0 | tr '+/' '-_'"].map((how) => ({ before, behind, how }))))
	const { out } = await masked(ways.map(({ before, behind, how }) => `printf '%s' '${before}'"$S"$'${behind}' | ${how}; echo`).join("\n"), { S: secret })
	for (const [at, line] of out.trim().split("\n").entries()) {
		expect([ways[at], line]).toEqual([ways[at], expect.stringContaining(HIDDEN)])
		// What is left at the ends is too little to tell more of it than a letter.
		expect(line.replace(HIDDEN, "").length).toBeLessThan(14)
	}
	expect(out.trim().split("\n").length).toBe(ways.length)
	// A long one is broken into lines.
	const long = Array.from({ length: 12 }, (_, at) => `piece-${at}-of-it`).join("/")
	expect((await masked('printf %s "$S" | base64', { S: long })).out).toMatch(/^(\[hidden\]\w?=*\n)+$/)
})

test("all that the shell wrote is there when it ends, also when the filter is slow", async () => {
	// Many secrets make it slow, and the shell is long gone when it is through.
	const secrets = Object.fromEntries(Array.from({ length: 60 }, (_, at) => [`S${at}`, `secret-number-${at}-of-many`]))
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-mask-"))
	try {
		// Into a file, which has what was written until now and nothing that is still on its way.
		const out = join(folder, "out")
		const child = Bun.spawn([shims.shell("/bin/bash", { secrets, hide: [] }), "-c", "yes 'secret-number-7-of-many and more words' | head -n 60000; echo the end"], { env: { PATH: process.env.PATH }, stdin: "ignore", stdout: Bun.file(out), stderr: "inherit" })
		await child.exited
		const said = readFileSync(out, "utf8")
		expect(said.slice(-20)).toEndWith("the end\n")
		expect(said.split("\n").length).toBe(60_002)
		expect(said).not.toContain("secret-number")
	} finally {
		rmSync(folder, { recursive: true, force: true })
	}
}, 60_000)
