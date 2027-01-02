// What becomes of the tokens when the server is slow, gone or refuses them. No program is started: `run` stands in for Proton Pass.

import { afterAll, afterEach, beforeAll, expect, test } from "bun:test"
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Line, Tokens } from "./tokens.ts"

const PLACE = "pass://Lamps/agents/token"
const { PATH } = process.env
let folder: string
beforeAll(() => {
	// It only has to be found.
	folder = mkdtempSync(join(tmpdir(), "projectile-committing-tokens-"))
	writeFileSync(join(folder, "pass-cli"), "#!/bin/sh\nexit 1\n")
	chmodSync(join(folder, "pass-cli"), 0o755)
	process.env.PATH = folder
})
afterAll(() => {
	process.env.PATH = PATH
	rmSync(folder, { recursive: true })
})

let ends = new AbortController()
afterEach(() => {
	ends.abort()
	ends = new AbortController()
})

/** A server that answers as `does` says, and Proton Pass that gives both tokens. */
function team(does: (method: string) => unknown) {
	const calls: { method: string; input: any }[] = []
	const ran: string[][] = []
	let line: Line | null | undefined
	const tokens: Tokens = new Tokens({
		call: async (method, input) => {
			calls.push({ method, input })
			return does(method) ?? { output: method === "token_place" ? { place: PLACE } : {} }
		},
		run: async (command) => {
			ran.push(command)
			return command.includes(PLACE) ? "pst_agents::KEY" : "ghp_test"
		},
		changed: () => void (line = tokens.line),
		signal: ends.signal,
	})
	const until = async (check: () => boolean) => {
		for (const end = Date.now() + 5000; !check(); await Bun.sleep(5)) if (Date.now() > end) throw new Error(`It took too long: ${JSON.stringify({ calls, line })}`)
	}
	return { tokens, calls, ran, until, line: () => line }
}

test("the agents' token is read at the place that the server names", async () => {
	const { tokens, calls, ran, until } = team(() => undefined)
	await tokens.serves(false)
	await until(() => calls.some(({ method }) => method === "take_sign_in"))
	expect(ran.filter((command) => command.includes("view")).map((command) => command.at(-1))).toEqual(["pass://Agents/command-center-github/token", PLACE])
})

test("whatever goes wrong while a token is handed over ends in words, the server hears it, and it can be tried again", async () => {
	for (const problem of [new DOMException("The operation timed out.", "TimeoutError"), new TypeError("Unable to connect.")]) {
		let works = false
		const { tokens, calls, until, line } = team((method) => {
			if (method === "take_github_token" && !works) throw problem
		})
		await tokens.serves(false)
		await until(() => line()?.says.includes(problem.message) === true)
		expect(line()).toMatchObject({ again: true, trying: false })
		// The other one is asked for all the same, and nothing wrong is said of it.
		await until(() => calls.some(({ method }) => method === "take_sign_in"))
		expect(line()?.says).not.toContain("Projects can't use secrets")
		expect(calls.filter(({ method, input }) => method === "expect_token" && input.which === "github").at(-1)?.input.stands).toBe("none")
		works = true
		await Bun.sleep(1100)
		tokens.again()
		await until(() => line() === null)
		// The next server gets it at once.
		calls.length = 0
		await tokens.serves(true)
		expect(calls.slice(0, 2).map(({ method }) => method)).toEqual(["take_github_token", "take_sign_in"])
	}
})

test("a token that the user saved after one couldn't be handed over isn't replaced by an older one", async () => {
	let [works, saved] = [true, false]
	const { tokens, calls, until, line } = team((method) => {
		if (method === "take_github_token" && !works) throw new TypeError("Unable to connect.")
		if (method === "version") return { output: { github: saved } }
	})
	await tokens.serves(false)
	await until(() => line() === null)
	works = false
	await tokens.serves(true)
	await until(() => line()?.says.includes("Unable to connect.") === true)
	;[works, saved] = [true, true]
	calls.length = 0
	await Bun.sleep(1100)
	tokens.again()
	await until(() => line() === null)
	expect(calls.filter(({ method }) => method === "take_github_token")).toEqual([])
})

test("a token whose handover worked but was answered too late is replaced by the one that Proton Pass has by now", async () => {
	let late = true
	const { tokens, calls, until, line } = team((method) => {
		if (method === "take_github_token" && late) throw new DOMException("The operation timed out.", "TimeoutError")
		if (method === "version") return { output: { github: true, team: ["github"] } }
	})
	await tokens.serves(false)
	await until(() => line()?.says.includes("timed out") === true)
	late = false
	calls.length = 0
	await Bun.sleep(1100)
	tokens.again()
	await until(() => line() === null)
	expect(calls.filter(({ method }) => method === "take_github_token").map(({ input }) => input)).toEqual([{ token: "ghp_test", team: true }])
})

test("a server that ends while it is given a token again doesn't end the team", async () => {
	let works = true
	const { tokens, until, line } = team((method) => {
		if (method.startsWith("take_") && !works) throw new TypeError("Unable to connect.")
	})
	await tokens.serves(false)
	await until(() => line() === null)
	works = false
	await tokens.serves(true)
	await until(() => line()?.says.includes("Unable to connect.") === true)
	tokens.gone()
	works = true
	await tokens.serves(true)
	await until(() => line() === null)
})
