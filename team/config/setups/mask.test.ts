import { expect, test } from "bun:test"
import { join } from "node:path"
import { HIDDEN } from "./run.ts"

async function masked(command: string, secrets: Record<string, string>) {
	const env = { PATH: process.env.PATH, ...secrets, PROJECTILE_COMMITTING_SHELL: "/bin/bash", PROJECTILE_COMMITTING_HIDDEN: Object.keys(secrets).join(",") }
	const child = Bun.spawn([process.execPath, join(import.meta.dir, "mask.ts"), "-c", command], { env, stdin: "ignore", stdout: "pipe", stderr: "pipe" })
	const [out, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
	await child.exited
	return { out, errors, exit: child.exitCode, signal: child.signalCode }
}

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
