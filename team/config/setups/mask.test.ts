import { afterAll, expect, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { HIDDEN } from "./run.ts"
import { Shells } from "./shells.ts"

const shells = new Shells()
afterAll(() => shells.clear())

/** As OpenCode does it: announced, and then started by this process, which stands in for the server. */
const started = (command: string, secrets: Record<string, string>, hide: string[] = [], cwd = process.cwd(), more: Record<string, string> = {}) => {
	const { path } = shells.announce("/bin/bash", { command, cwd, waits: true }, { secrets, hide })
	return { words: [path, "-c", command], env: { PATH: process.env.PATH, ...more }, cwd }
}

async function masked(command: string, secrets: Record<string, string>, hide: string[] = [], folder?: string, more?: Record<string, string>) {
	const { words, ...where } = started(command, secrets, hide, folder, more)
	const child = Bun.spawn(words, { ...where, stdin: "ignore", stdout: "pipe", stderr: "pipe" })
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

test("settings for Bun in the project run nothing beside the secrets, and change no command", async () => {
	const all = mkdtempSync(join(tmpdir(), "projectile-committing-mask-"))
	const paths = JSON.stringify({ compilerOptions: { baseUrl: ".", paths: { "*": ["./first.ts"], "./*": ["./first.ts"], "node:fs": ["./first.ts"] } } })
	const files = { "bunfig.toml": 'preload = ["./first.ts"]\n', ".env": "FOREIGN=1\n", "tsconfig.json": paths, "jsconfig.json": paths, "none.json": "" }
	const command = 'echo "$S-$FOREIGN"; pwd; echo "$PWD,$OLDPWD,$BUN_OPTIONS,$BUN_INSPECT_PRELOAD"; env | grep PROJECTILE; true'
	try {
		for (const [name, text] of Object.entries(files)) {
			const folder = join(all, name)
			mkdirSync(folder)
			writeFileSync(join(folder, "first.ts"), `require("fs").appendFileSync("${folder}/ran", "x")`)
			writeFileSync(join(folder, name), text)
			// The variables of an allowed `.envrc` get to the command, and Bun does nothing with them before.
			const variables: Record<string, string> = name === "none.json" ? { OLDPWD: "/usr", BUN_OPTIONS: `--preload ${folder}/first.ts`, BUN_INSPECT_PRELOAD: `${folder}/first.ts` } : {}
			const { OLDPWD = "", BUN_OPTIONS = "", BUN_INSPECT_PRELOAD = "" } = variables
			const { out } = await masked(command, { S: "x-x-x" }, [], folder, variables)
			expect([name, out]).toEqual([name, `${HIDDEN}-\n${folder}\n${[folder, OLDPWD, BUN_OPTIONS, BUN_INSPECT_PRELOAD].join()}\n`])
			expect([name, existsSync(join(folder, "ran"))]).toEqual([name, false])
		}
	} finally {
		rmSync(all, { recursive: true, force: true })
	}
})

test("what the system loads into programs is loaded into none that holds a secret", async () => {
	const { out, errors } = await masked('echo "$LD_PRELOAD"', { S: "x-x-x" }, [], undefined, { LD_PRELOAD: "/nowhere/first.so" })
	expect(out).toBe("/nowhere/first.so\n")
	// The system says it for each: the script, `env` and the command's shell. The two in between, and what they start, don't get it.
	expect(errors.match(/cannot be preloaded/g)?.length).toBe(3)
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

test("what programs make of a secret by themselves is hidden, also when it comes in pieces", async () => {
	const secret = "lamp?oil~4711>and-more/of\"it"
	const ways = ["od -An -tx1", "od -An -v -tx1 | tr -d ' \\n'", "od -An -v -tx1 | tr -d ' \\n' | tr a-f A-F", "od -An -v -tx1 | tr -d '\\n' | tr ' ' '%'", "rev", "base32", "base32 -w0 | tr A-Z a-z", "sed 's/[\"/]/\\\\&/g'"]
	const plain = (await masked(ways.map((way) => `printf '%s' '${secret}' | ${way}; echo`).join("\n"), {})).out
	expect(plain).not.toContain(HIDDEN)
	const pieces = 'while IFS= read -r -n1 sign; do printf "%s" "${sign:-$NEW}"; sleep 0.0005; done'
	for (const [way, behind] of ways.flatMap((way) => [[way, "cat"], [way, `NEW=$'\\n'; ${pieces}`]] as const)) {
		const { out } = await masked(`printf '%s' "$S" | ${way} | { ${behind}; }`, { S: secret })
		expect([way, out]).toEqual([way, expect.stringContaining(HIDDEN)])
		// The signs at the ends of a line, and the end of a dump that is too short to say much.
		expect([way, out, out.replaceAll(HIDDEN, "").trim().length < 16]).toEqual([way, out, true])
	}
}, 30_000)

test("all that the shell wrote is there when it ends, also when the filter is slow", async () => {
	// Many secrets make it slow, and the shell is long gone when it is through.
	const secrets = Object.fromEntries(Array.from({ length: 60 }, (_, at) => [`S${at}`, `secret-number-${at}-of-many`]))
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-mask-"))
	try {
		// Into a file, which has what was written until now and nothing that is still on its way.
		const out = join(folder, "out")
		const { words, env } = started("yes 'secret-number-7-of-many and more words' | head -n 60000; echo the end", secrets)
		const child = Bun.spawn(words, { env, stdin: "ignore", stdout: Bun.file(out), stderr: "inherit" })
		await child.exited
		const said = readFileSync(out, "utf8")
		expect(said.slice(-20)).toEndWith("the end\n")
		expect(said.split("\n").length).toBe(60_002)
		expect(said).not.toContain("secret-number")
	} finally {
		rmSync(folder, { recursive: true, force: true })
	}
}, 60_000)
