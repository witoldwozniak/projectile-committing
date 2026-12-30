// Claude Code's version on the page "Set up", with a stand-in for Claude Code, and with it on a real OpenCode server. No real sign-in
// is used and nothing is downloaded.

import { afterEach, beforeEach, expect, test } from "bun:test"
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { homedir, tmpdir } from "node:os"
import { join } from "node:path"
import { onFreePort } from "../test-port.ts"
import { carryOut, look, type At } from "./rows.ts"
import { here } from "./run.ts"

let home: string
beforeEach(() => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-claude-")))
	for (const folder of ["bin", "claude", "own/claude/versions"]) mkdirSync(join(home, folder), { recursive: true })
	writeFileSync(join(home, "own/claude/versions/one"), `#!/bin/sh\nCLAUDE_STANDIN="${home}/claude" exec "${process.execPath}" "${join(import.meta.dir, "../config/claude-names/stand-in.ts")}" "$@"\n`)
	chmodSync(join(home, "own/claude/versions/one"), 0o755)
	symlinkSync(join(home, "own/claude/versions/one"), join(home, "bin/claude"))
})
afterEach(() => rmSync(home, { recursive: true, force: true }))
/** Always by its whole path: a real Claude Code on this computer is never asked, and never updated. */
const standIn = () => join(home, "bin/claude")

interface Is {
	version: string
	models?: Record<string, string>
	channel?: string
	update?: { to?: object; says: string; code?: number }
}

function world(is: Is, { latest = "2.1.310", stable = "2.1.305", settings = undefined as string | undefined } = {}) {
	writeFileSync(join(home, "claude/is.json"), JSON.stringify({ models: {}, ...is }))
	const w = { asked: 0, reaches: true, latest, stable }
	const at: At = {
		...here,
		home,
		computer: { ...here.computer, which: (program) => (program === "claude" ? standIn() : null), version: (program) => (program === "claude" ? here.computer.version(standIn()) : "") },
		run: ([program, ...args], ...more) => (program === "claude" ? here.run([standIn(), ...args], ...more) : Promise.reject(new Error(`${program} isn't for this test`))),
		server: undefined,
		read: (file) => (file === join(process.env.CLAUDE_CONFIG_DIR || join(homedir(), ".claude"), "settings.json") ? settings : here.read(file)),
		async fetch(address) {
			w.asked++
			if (!w.reaches) throw new Error("no network")
			return new Response(`${address.endsWith("/stable") ? w.stable : w.latest}\n`)
		},
	}
	const row = async () => (await look(at)).find(({ id }) => id === "claude_update")!
	const lines: string[] = []
	const click = async () => carryOut(at, { id: "claude_update", given: {}, shown: (await row()).shows }, (line) => void lines.push(line))
	const ran = () => (existsSync(join(home, "claude/ran")) ? readFileSync(join(home, "claude/ran"), "utf8").trim().split("\n") : [])
	const changes = () => ran().filter((line) => /^(update|install)/.test(line))
	return { w, at, row, click, lines, changes }
}
const STABLE = '{"autoUpdatesChannel": "stable"}'

test("the newest one is told apart from an older one, and only a click updates", async () => {
	expect(await world({ version: "2.1.310" }).row()).toMatchObject({ state: "there", says: "Claude Code 2.1.310 is the newest." })
	const { row, click, changes, lines, w } = world({ version: "2.1.299", channel: "latest", update: { to: { version: "2.1.310" }, says: "Successfully updated" } })
	expect(await row()).toMatchObject({ state: "there", says: "Claude Code 2.1.299 is there, and 2.1.310 is out.", button: "Update to 2.1.310" })
	await row()
	// Two channels, once.
	expect([changes(), w.asked]).toEqual([[], 2])
	expect(await click()).toBeUndefined()
	expect(changes()).toEqual(["update"])
	expect(lines).toContain("Claude Code is 2.1.310 now.")
	expect(await row()).toMatchObject({ says: "Claude Code 2.1.310 is the newest." })
})

test("on the stable channel it is said that new models come later, and nothing older is installed", async () => {
	const behind = world({ version: "2.1.300", channel: "stable", update: { to: { version: "2.1.305" }, says: "Successfully updated" } }, { settings: STABLE })
	expect((await behind.row()).says).toContain("where new versions, and with them new models, come some days later. It is at 2.1.305, and 2.1.310 is out.")
	expect(await behind.row()).toMatchObject({ button: "Update to 2.1.305" })
	expect(await behind.click()).toBeUndefined()
	expect(behind.changes()).toEqual(["update"])
	// Now it is at that version, and an update would do nothing, or go back.
	const once = world({ version: "2.1.305", channel: "stable", update: { to: { version: "2.1.310" }, says: "Successfully installed" } }, { settings: STABLE })
	const offer = await once.row()
	expect(offer).toMatchObject({ button: "Update to 2.1.310" })
	expect(offer.shows).toContain("Runs claude install 2.1.310, once. Your setting for the stable channel stays")
	expect(await once.click()).toBeUndefined()
	expect(once.changes()).toEqual(["update", "install 2.1.310"])
	expect(await once.row()).toMatchObject({ says: "Claude Code 2.1.310 is the newest." })
})

test("one that another installer brought gets no second one beside it", async () => {
	rmSync(join(home, "bin/claude"))
	mkdirSync(join(home, "npm"))
	writeFileSync(join(home, "npm/claude"), readFileSync(join(home, "own/claude/versions/one")))
	chmodSync(join(home, "npm/claude"), 0o755)
	symlinkSync(join(home, "npm/claude"), join(home, "bin/claude"))
	const { row } = world({ version: "2.1.305" }, { settings: STABLE })
	const only = await row()
	expect([only.state, only.button, only.says?.includes("2.1.310 is out")]).toEqual(["there", undefined, true])
})

test("a channel that the settings don't show installs nothing older", async () => {
	for (const channel of ["stable", undefined]) {
		const { click, changes } = world({ version: "2.1.307", channel, update: { to: { version: "2.1.305" }, says: "Successfully updated" } })
		expect(await click()).toContain("an update could install an older version than 2.1.307")
		expect(changes()).toEqual([])
	}
	// An older one is an update on each channel.
	const { click } = world({ version: "2.1.300", channel: "stable", update: { to: { version: "2.1.305" }, says: "Successfully updated" } })
	expect(await click()).toBeUndefined()
})

test("an update that doesn't work is said in Claude Code's words", async () => {
	const tries = async (says: string, code: number, to?: object) => world({ version: "2.1.299", channel: "latest", update: { says, code, to } }).click()
	expect(await tries("Claude is managed by a package manager.\nTo update, run: dnf upgrade claude-code", 0)).toContain("Claude Code is still 2.1.299. It says: Current version: 2.1.299\nClaude is managed by a package manager.\nTo update, run: dnf upgrade claude-code")
	expect(await tries("Updates are disabled by your administrator.", 0)).toContain("disabled by your administrator")
	expect(await tries("Error: Insufficient permissions", 1)).toContain("Insufficient permissions")
	expect(await tries("Error: Failed to fetch from https://example.org/a?token=lampoil", 1)).not.toContain("lampoil")
	expect(await tries("Successfully updated", 0, { version: "2.1.200" })).toContain("went back from 2.1.299 to 2.1.200")
	expect(await tries("Successfully updated", 0, { version: "none" })).toContain("doesn't say its version any more")
})

test("without a network or an answer that is a version, nothing is offered", async () => {
	const { row, w } = world({ version: "2.1.299" })
	w.reaches = false
	expect(await row()).toMatchObject({ state: "unknown", says: "Claude Code 2.1.299 is there. Whether there is a newer one can't be asked now." })
	w.reaches = true
	w.latest = "<html>2.1.310</html>"
	expect((await row()).state).toBe("unknown")
	w.latest = "2.1.310"
	expect((await row()).state).toBe("there")
})

test("after an update the running server has the new models with their versions, and one account as before", async () => {
	const { at, click } = world({ version: "2.1.299", channel: "latest", models: { lamp: "claude-lamp-5-1", horn: "claude-horn-4" }, update: { to: { version: "2.1.310", models: { lamp: "claude-lamp-5-2", horn: "claude-horn-4", buoy: "claude-buoy-1" } }, says: "Successfully updated" } })
	mkdirSync(join(home, "config/plugins"), { recursive: true })
	mkdirSync(join(home, "project"))
	writeFileSync(join(home, "config/opencode.json"), '{"update": "disable", "share": "disabled"}')
	writeFileSync(join(home, "config/plugins/names.ts"), `export { default } from ${JSON.stringify(join(import.meta.dir, "../config/claude-names/index.ts"))}\n`)
	const { child, url } = await onFreePort(async (port) => ({
		url: `http://127.0.0.1:${port}`,
		child: Bun.spawn([join(import.meta.dir, "../node_modules/@opencode/cli-linux-x64/bin/opencode"), "serve", "--port", String(port)], {
			cwd: join(home, "project"),
			env: { PATH: `${join(home, "bin")}:${process.env.PATH}`, HOME: home, OPENCODE_CONFIG_DIR: join(home, "config"), OPENCODE_CONFIG_PROJECT_DISABLE: "1", OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_DISABLE_FREE_MODELS: "1", OPENCODE_SERVER_PASSWORD: "test" },
			stdout: "ignore",
			stderr: Bun.file(join(home, "log")),
		}),
	}))
	try {
		const place = `location[directory]=${encodeURIComponent(join(home, "project"))}`
		const call = async (method: string, path: string, body?: object) => {
			const response = await fetch(`${url}/api/${path}?${place}`, { method, headers: { authorization: `Basic ${btoa("opencode:test")}`, "content-type": "application/json" }, body: body && JSON.stringify(body) })
			if (!response.ok) throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`)
			return response.status === 204 ? undefined : ((await response.json()) as { data: any }).data
		}
		const until = async <T>(what: string, look: () => Promise<T | false>) => {
			let last: unknown
			for (const end = Date.now() + 30_000; Date.now() < end; await Bun.sleep(100)) {
				const found = await look().catch((problem) => ((last = problem), false as const))
				if (found) return found
			}
			throw new Error(`never: ${what}. ${last} ${readFileSync(join(home, "claude/ran"), "utf8").slice(-500)}\n${readFileSync(join(home, "log"), "utf8").slice(-2000)}`)
		}
		await until("the connection", async () => (await call("POST", "integration/claude-agent/connect/external", { methodID: "claude-login" }), true))
		const [account] = (await call("GET", "integration/claude-agent")).connections
		await call("PATCH", `credential/${account.id}`, { label: "Mine" })
		const names = async () => ((await call("GET", "model")) as { providerID: string; name: string }[]).filter(({ providerID }) => providerID === "claude-agent").map(({ name }) => name).sort()
		const has = (...wanted: string[]) => until(wanted.join(), async () => JSON.stringify(await names()) === JSON.stringify(wanted.sort()))
		await has("Lamp 5.1", "Horn 4")
		// None that somebody else runs.
		expect(new Set((await call("GET", "model")).map(({ providerID }: { providerID: string }) => providerID))).toEqual(new Set(["claude-agent"]))
		at.server = { url, password: "test" }
		const downloads = at.fetch
		at.fetch = (address, init) => (address.startsWith(url) ? fetch(address, init) : downloads(address, init))
		// A chat is in the middle of its answer meanwhile.
		const chat = (await call("POST", "session", { model: { providerID: "claude-agent", id: "lamp" }, permissions: [{ action: "*", resource: "*", effect: "allow" }] })).id
		await call("POST", `session/${chat}/prompt`, { text: "Is the lamp lit?" })
		await until("the chat to ask Claude Code", async () => readFileSync(join(home, "claude/ran"), "utf8").includes("answers"))
		expect(JSON.stringify(await call("GET", `session/${chat}/context`))).not.toContain('"idle"')
		expect(await click()).toBeUndefined()
		await has("Lamp 5.2", "Horn 4", "Buoy 1")
		writeFileSync(join(home, "claude/go"), "")
		await until("the answer of the chat", async () => JSON.stringify(await call("GET", `session/${chat}/context`)).includes("The lamp is lit."))
		const said = ((await call("GET", `session/${chat}/context`)) as { type: string; error?: object }[]).filter(({ type }) => type === "assistant")
		expect(said.map(({ error }) => error)).toEqual([undefined])
		expect((await call("GET", "integration/claude-agent")).connections).toMatchObject([{ label: "Mine", method: "external" }])
		expect((await call("GET", "integration/claude-agent")).connections[0].id).not.toBe(account.id)
	} finally {
		child.kill()
		await child.exited
	}
}, 90_000)
