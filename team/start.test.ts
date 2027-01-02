// The start script with a real OpenCode server, and stand-ins for the window, the model, Proton Pass and the desktop.

import { Database } from "bun:sqlite"
import { afterAll, afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test"
import { appendFileSync, chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, symlinkSync, writeFileSync, statSync } from "node:fs"
import { connect as reach, createServer } from "node:net"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { HOLDS } from "../dev/for-tests.ts"
import { send } from "./control.ts"
import { START } from "./desktop/files.ts"
import { standIns, without } from "./sign-ins.ts"
import { layOut } from "./stand-in-app.ts"
import { shown, waits } from "./terminals.ts"
import { testPort } from "./test-port.ts"
import type { Line } from "./tokens.ts"
import { exchange, places } from "./versions.ts"

setDefaultTimeout(30_000)

/** Everything that the model was told. */
const told: string[] = []
/** Leaves a command running in the background when it's asked to build, and answers everything else. */
const model = Bun.serve({
	port: 0,
	async fetch(request) {
		const { messages, tools } = (await request.json()) as { messages: { role: string; content: unknown }[]; tools?: unknown[] }
		const last = messages.at(-1)
		told.push(JSON.stringify(messages))
		const builds = tools?.length && last?.role === "user" && /Build it|Merge it/.test(JSON.stringify(last.content))
		const command = 'until [ -e "$HOME/built" ]; do sleep 0.1; done; touch "$HOME/finished"'
		const merges = JSON.stringify(last?.content ?? "").includes("Merge it")
		const call = merges ? { name: "merge_pull", arguments: JSON.stringify({ pull: 7 }) } : { name: "shell", arguments: JSON.stringify({ command, description: "Build", background: true }) }
		const delta = builds ? { tool_calls: [{ index: 0, id: "call", type: "function", function: call }] } : { content: "Fine." }
		const chunk = (choice: object) => `data: ${JSON.stringify({ id: "1", object: "chat.completion.chunk", choices: [{ index: 0, ...choice }] })}\n\n`
		const text = chunk({ delta: { role: "assistant", ...delta } }) + chunk({ delta: {}, finish_reason: builds ? "tool_calls" : "stop" })
		return new Response(`${text}data: [DONE]\n\n`, { headers: { "content-type": "text/event-stream" } })
	},
})
afterAll(() => model.stop(true))
const config = {
	model: "test/test",
	providers: {
		test: {
			package: "@opencode/ai/providers/openai-compatible",
			settings: { baseURL: `http://127.0.0.1:${model.port}/v1`, apiKey: "none" },
			models: { test: {} },
		},
	},
}

/** Stands in for the program that delivers, and for the tracker that it starts: a moment later it says where that is, and
 * then it writes down who asks for the tools of agents. */
const DELIVERY = `
import { appendFileSync, writeFileSync } from "node:fs"
const { HOME, OPENCODE_SERVER_URL, PROJECTILE_COMMITTING_CONTROL, PROJECTILE_COMMITTING_PASS_TOKEN, PROJECTILE_COMMITTING_TEAM } = process.env
if (PROJECTILE_COMMITTING_TEAM !== String(process.ppid)) throw new Error("the wrong team")
const early = await fetch(OPENCODE_SERVER_URL).then(() => "late", () => "early")
appendFileSync(HOME + "/deliveries", [process.pid, early, PROJECTILE_COMMITTING_CONTROL, PROJECTILE_COMMITTING_PASS_TOKEN ?? "none"].join(" ") + "\\n")
await Bun.sleep(300)
const tracker = Bun.serve({
	hostname: "127.0.0.1",
	port: 0,
	async fetch(request) {
		if (new URL(request.url).pathname === "/v1/health") return Response.json({ program: "projectile-committing-tracker" })
		appendFileSync(HOME + "/calls", new URL(request.url).pathname + " " + request.headers.get("authorization") + "\\n")
		return new Response(null, { status: 503 })
	},
})
writeFileSync(HOME + "/.local/share/projectile-committing/tracker.json", JSON.stringify({ url: "http://127.0.0.1:" + tracker.port, tokens: { agents: "agents-token" } }))
`

/** A window hears there that it is to close, and does. When a test wants that, it asks the user first, and stays. What is missing of the
 * agents' sign-ins it writes down. */
const HEARS = `while read -r said; do case "$said" in
	tokens*) printf '%s\\n' "\${said#tokens }" >> "$HOME/tokens";;
	*) echo "$said $$" >> "$HOME/heard"; [ -e "$HOME/asks-first" ] || : > "$HOME/closes-$$";;
	esac; done <&3 &`

let home: string
let port: number
let script: string
const started: Bun.Subprocess[] = []

beforeEach(async () => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-start-"))
	script = join(import.meta.dir, "start.ts")
	port = await testPort()
	mkdirSync(join(home, "bin"))
	mkdirSync(join(home, ".local/share/projectile-committing/project"), { recursive: true, mode: 0o700 })
	writeFileSync(join(home, ".gitconfig"), "[user]\n\tname = Test\n\temail = test@example.com\n")
	program("gh", "exit 0")
	program("pass-cli", "echo ghp_test")
	standIns(join(home, "bin"))
	program("notify-send", `printf '%s\\n' "$*" >> "$HOME/notices"`)
	program("projectile-committing-tracker", "exit 1")
	writeFileSync(join(home, "delivery.ts"), DELIVERY)
	program("projectile-committing-delivery", `exec ${process.execPath} "$HOME/delivery.ts"`)
	// A window: it writes down how it was opened, and stays until the test closes it.
	program(
		"projectile-committing",
		`if [ "$1" = --problem ]; then
			printf '%s\\n' "$2" >> "$HOME/problems"
			if [ "$3" = --again ] && [ -e "$HOME/asks" ]; then
				[ "$4" != --more ] || printf '%s\\n' "$5" > "$HOME/more"
				until [ -e "$HOME/chose" ]; do sleep 0.05; done
				code="$(cat "$HOME/chose")"; rm "$HOME/chose"; exit "$code"
			fi
			exit
		fi
		if [ "$1" = --setup ]; then echo "$PROJECTILE_COMMITTING_SETUP" >> "$HOME/setups"; [ ! -e "$HOME/set-up" ] || . "$HOME/set-up"; exit 11; fi
		if [ "$1" = --stop ]; then shift; printf '%s\n' "$@" >> "$HOME/questions"; exit "$(cat "$HOME/answer")"; fi
		echo "$OPENCODE_SERVER_PASSWORD" > "$HOME/password"
		echo $$ >> "$HOME/pids"
		echo "$*" >> "$HOME/windows"
		if [ -e "$HOME/crash" ]; then echo "the reason" >&2; exit 101; fi
		${HEARS}
		while [ ! -e "$HOME/close" ] && [ ! -e "$HOME/closes-$$" ]; do [ ! -e "$HOME/restarts-$$" ] || exit 12; sleep 0.05; done`,
	)
})

afterEach(async () => {
	for (const each of started.splice(0)) {
		each.kill()
		// Some of them ignore that on purpose, and a test that failed leaves them behind.
		const late = setTimeout(() => each.kill("SIGKILL"), 15_000)
		await each.exited
		clearTimeout(late)
	}
	// A version of the app that another one started belongs to nobody here.
	for (const pid of readdirSync("/proc").filter((name) => /^\d+$/.test(name)))
		if (commandOf(pid).includes(`${home}/.local/share/projectile-committing/app/team/start.ts`)) process.kill(Number(pid))
	rmSync(home, { recursive: true, force: true })
})

function program(name: string, script: string) {
	const path = join(home, "bin", name)
	// The window that says what a slow start waits for writes down what it hears.
	const starting = `if [ "$1" = --starting ]; then
		if [ -e "$HOME/closes" ]; then exit; fi
		cat >> "$HOME/starting"; exit 14
	fi\n`
	// Those that the team tells the password hear it as they start.
	const hears = script.includes("$OPENCODE_SERVER_PASSWORD") ? '[ -z "$PROJECTILE_COMMITTING_PASSWORD_BY_INPUT" ] || read -r OPENCODE_SERVER_PASSWORD\n' : ""
	writeFileSync(path, `#!/bin/sh\n${name === "projectile-committing" ? starting : ""}${hears}${script}\n`)
	chmodSync(path, 0o755)
}

/** The file that Bun loads first, so that the server has the stand-in model. */
const GIVES = join(import.meta.dir, "../dev/for-tests.ts")
const serverWith = (more: object) => ({ [HOLDS]: JSON.stringify({ OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_CONFIG_CONTENT: JSON.stringify({ ...config, ...more }) }) })

/** Without the app that whoever runs this has installed: a test takes its stand-in away to have none. */
const OTHERS = without(["projectile-committing", "projectile-committing-delivery", "projectile-committing-tracker", "projectile-committing-phone"])

function start(...given: (string | Record<string, string>)[]) {
	const args = given.filter((each) => typeof each === "string")
	const extra = Object.assign({}, ...given.filter((each) => typeof each === "object"))
	const child = Bun.spawn([process.execPath, "--preload", GIVES, script, ...args], {
		cwd: home,
		env: {
			PATH: `${join(home, "bin")}:${OTHERS}`,
			HOME: home,
			PROJECTILE_COMMITTING_PORT: String(port),
			PROJECTILE_COMMITTING_QUIET_MS: "1500",
			...serverWith({}),
			...extra,
		},
		stdin: "pipe",
		stdout: ["connect", "stop"].includes(args[0]!) || extra.HEARD ? "pipe" : "ignore",
		stderr: "ignore",
		// A process group of its own, like that of a terminal.
		detached: true,
	})
	started.push(child)
	return child
}

/** Puts a copy of the start script in place whose OpenCode does this instead. */
function standIn(does: string) {
	script = join(home, "team/start.ts")
	const opencode = join(home, "team/node_modules/@opencode/cli-linux-x64/bin/opencode")
	mkdirSync(dirname(opencode), { recursive: true })
	for (const file of [...START, "config/pull-requests/github.ts", "config/setups/floor.ts", "config/setups/opens.ts", "config/setups/ours.ts", "config/setups/setup.ts"]) {
		mkdirSync(dirname(join(home, "team", file)), { recursive: true })
		copyFileSync(join(import.meta.dir, file), join(home, "team", file))
	}
	// It has rules of the agents too, and has to be there.
	mkdirSync(join(home, "crates/delivery/plugin"), { recursive: true })
	writeFileSync(opencode, `#!/bin/sh\nexec ${process.execPath} -e '${does}'\n`)
	chmodSync(opencode, 0o755)
}

/** What the windows were told of the tokens, one after the other. */
const lines = () => written("tokens").trim().split("\n").filter(Boolean).map((line) => JSON.parse(line) as Line | null)
const written = (name: string) => (existsSync(join(home, name)) ? readFileSync(join(home, name), "utf8") : "")
/** The processes of the windows. */
const pids = () => written("pids").split("\n").filter(Boolean).map(Number)
const windows = () => written("windows").split("\n").filter(Boolean)
const project = () => join(home, ".local/share/projectile-committing/project")
/** A single request may get lost while a server just comes up. One that stays silent answers none of them. */
const serverRuns = () =>
	fetch(`http://127.0.0.1:${port}`, { signal: AbortSignal.timeout(5000) }).then(
		() => true,
		() => false,
	)

async function ask(path: string, body?: object) {
	const response = await fetch(`http://127.0.0.1:${port}/api/${path}`, {
		method: body ? "POST" : "GET",
		headers: { authorization: `Basic ${btoa(`opencode:${written("password").trim()}`)}`, "content-type": "application/json" },
		body: body && JSON.stringify(body),
	})
	return ((await response.json()) as { data: any }).data
}

/** What the team says to a window that asks whether all ends with it (`crates/app/src/team.rs`). */
const ends = (window: number) => says({ kind: "ends", window })

function says(request: object) {
	return new Promise<string>((resolve, reject) => {
		let said = ""
		const socket = reach(join(home, ".local/share/projectile-committing/control.sock"), () => socket.write(`${JSON.stringify(request)}\n`))
		socket.on("data", (data) => (said += data))
		socket.on("error", reject)
		socket.on("close", () => resolve(said))
	})
}

/** Has a builder leave a command running, and end its turn. */
async function build() {
	const session = await ask("session", { agent: "builder", location: { directory: project() } })
	await ask(`session/${session.id}/prompt`, { text: "Build it" })
	const agents = async () => Object.keys(await ask("session/active")).length
	await until("only the command to run", async () => (await ask("shell")).length === 1 && (await agents()) === 0)
}

/** Empty when the process has ended. */
function commandOf(pid: string) {
	try {
		return readFileSync(`/proc/${pid}/cmdline`, "utf8")
	} catch {
		return ""
	}
}

async function until(what: string, check: () => boolean | Promise<boolean>) {
	const end = Date.now() + 25_000
	while (!(await check())) {
		if (Date.now() > end) throw new Error(`Waited too long for ${what}`)
		await Bun.sleep(50)
	}
}

test("from the app menu: later starts open windows of the same team, which ends when they're closed", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	expect(await ends(pids()[0]!)).toBe("yes\n")
	const later = start("--desktop", "--new")
	expect(await later.exited).toBe(0)
	await until("the second window", () => windows().length === 2)
	// What runs in terminals stays with the other one.
	const [first, second] = pids()
	expect(await ends(first!)).toBe("no\n")
	// That one is closed at the same moment, before the first is gone, and the first is asked to close again.
	expect(await ends(second!)).toBe("yes\n")
	expect(await ends(first!)).toBe("no\n")
	expect(windows()).toEqual([project(), `--new ${project()}`])
	expect(await serverRuns()).toBe(true)

	writeFileSync(join(home, "close"), "")
	expect(await team.exited).toBe(0)
	expect(await serverRuns()).toBe(false)
	expect(written("problems")).toBe("")
})

test("the first start under the new name takes the old folder along", async () => {
	renameSync(join(home, ".local/share/projectile-committing"), join(home, ".local/share/command-center-team"))
	writeFileSync(join(home, ".local/share/command-center-team/kept"), "")
	start("--desktop")
	await until("the window", () => windows().length === 1)
	expect(windows()).toEqual([project()])
	expect(existsSync(join(home, ".local/share/projectile-committing/kept"))).toBe(true)
})

test("a team without a window stays until the commands that its agents left running are done", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await build()

	writeFileSync(join(home, "close"), "")
	await until("the notice", () => written("notices").includes("keeps working"))
	await Bun.sleep(3000)
	expect(team.exitCode).toBeNull()
	writeFileSync(join(home, "built"), "")
	expect(await team.exited).toBe(0)
	expect(existsSync(join(home, "finished"))).toBe(true)
})

test("a command that a stop cut off doesn't keep the next team running", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await build()
	await start("stop").exited
	await team.exited
	writeFileSync(join(home, "close"), "")
	expect(await start("--desktop").exited).toBe(0)
	expect(windows()).toHaveLength(2)
})

test("closing one of two windows doesn't end the team", async () => {
	program("projectile-committing", `echo "$*" >> "$HOME/windows"; [ "$1" = --new ] && exit; while [ ! -e "$HOME/close" ]; do sleep 0.05; done`)
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("--desktop", "--new").exited
	await until("the second window", () => windows().length === 2)
	await Bun.sleep(3000)
	expect(team.exitCode).toBeNull()
})

test("a team that got a new window in time stays", async () => {
	program("projectile-committing", `echo "$*" >> "$HOME/windows"; [ "$1" = --new ] || exit 0; exec sleep 60`)
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("--desktop", "--new").exited
	await until("the second window", () => windows().length === 2)
	await Bun.sleep(3000)
	expect(team.exitCode).toBeNull()
})

test("agents get their own sign-in for Proton Pass, and nothing else does", async () => {
	mkdirSync(join(home, ".config/projectile-committing"), { recursive: true })
	writeFileSync(join(home, ".config/projectile-committing/setups.json"), JSON.stringify({ agents_token: "pass://Other/lamps/token", general: { secrets: { LAMP: "pass://work/lamp/token" } }, projects: {} }))
	program(
		"pass-cli",
		`case "$*" in
		*command-center-github*) echo ghp_test;;
		*pass://Other/lamps/token) echo pst_agents::KEY;;
		login) echo "$PROTON_PASS_PERSONAL_ACCESS_TOKEN" > "$HOME/signed-in";;
		info) [ -e "$HOME/signed-in" ] && echo "- Personal Access Token: lamps";;
		"agent list --output human") [ -z "$PROTON_PASS_SESSION_DIR" ] && echo x >> "$HOME/listed"; echo "- [pat_1]: lamps (expires: 2099-01-02)";;
		*pass://work/lamp/token) echo lamp-oil-4711;;
		*) exit 1;; esac`,
	)
	program("projectile-committing", `echo "$OPENCODE_SERVER_PASSWORD" > "$HOME/password"; echo "$PROJECTILE_COMMITTING_PASS_TOKEN" > "$HOME/window-token"; echo "$*" >> "$HOME/windows"; exec sleep 60`)
	program("looks-around", `env > "$HOME/mcp-env"; exec sleep 60`)
	const servers = { looks: { type: "local", command: [join(home, "bin/looks-around")] } }
	start({ PROJECTILE_COMMITTING_PASS_TOKEN: "", ...serverWith({ mcp: { servers } }) }, "--desktop")
	await until("the window", () => windows().length === 1)
	await build()
	expect(written("signed-in")).toBe("pst_agents::KEY\n")
	// The day on which it ends was asked for at the start, once.
	expect([written("listed"), written(".local/share/projectile-committing/proton-pass-ends")]).toEqual(["x\n", expect.stringMatching(/^\w{64} 2099-01-02$/)])
	expect(written("window-token")).toBe("\n")
	expect(written("problems")).toBe("")
	// An MCP server gets what the server has around it, so neither the token nor the list of agents is there. Nor are they in a file.
	await until("the MCP server", () => written("mcp-env") !== "")
	expect(written("mcp-env")).toContain("HOME=")
	expect(written("mcp-env")).not.toMatch(/pst_agents|pat_1|PASS_TOKEN|PASS_AGENTS/)
	const [server] = running("opencode", `--port\0${port}\0`)
	expect(startedWith(server!)).not.toMatch(/pst_agents|pat_1/)
	const files = readdirSync(home, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile() && entry.parentPath !== join(home, "bin")).map((entry) => join(entry.parentPath, entry.name))
	expect(files.filter((path) => /pst_agents|pat_1/.test(readFileSync(path, "latin1")) && path !== join(home, "signed-in"))).toEqual([])
})

test.each([
	["Proton Pass is signed out", "exit 1", "pass-cli login"],
	["something else stands there", "echo hunter2", "doesn't hold a GitHub token"],
	["there is no Proton Pass", undefined, "isn't installed"],
])("without GitHub's token the team starts, says so, and takes one later: %s", async (_, pass, why) => {
	if (pass) program("pass-cli", pass)
	else rmSync(join(home, "bin/pass-cli"))
	start("--desktop", pass ? {} : { PATH: `${join(home, "bin")}:${without(["pass-cli"], OTHERS)}` })
	await until("the window", () => windows().length === 1)
	await until("the line", () => lines().length > 0)
	const line = lines().at(-1)!
	expect(line.says).toMatch(/^Agents can't push or merge yet: /)
	expect(line).toMatchObject({ set_up: true, hides: true, again: pass !== undefined })
	expect(line.says).toContain(why)
	expect(written("tokens")).not.toContain("hunter2")
	const session = await ask("session", { agent: "builder", location: { directory: project() } })
	const hears = async (text: string) => {
		told.length = 0
		await ask(`session/${session.id}/prompt`, { text })
		// Not the question for a title.
		const asked = () => told.find((all) => all.includes(text) && !all.includes("You name conversations"))
		await until("the model to be asked", () => asked() !== undefined)
		return asked()!
	}
	const missing = "There is no token for GitHub yet"
	expect(await hears("Hello")).toContain(missing)
	const take = async (token: string) => {
		const query = new URLSearchParams({ "location[directory]": project() })
		const answer = await fetch(`http://127.0.0.1:${port}/api/rpc/projectile-committing.setups/take_github_token?${query}`, {
			method: "POST",
			headers: { authorization: `Basic ${btoa(`opencode:${written("password").trim()}`)}`, "content-type": "application/json" },
			body: JSON.stringify({ input: { token } }),
		})
		return `${answer.status} ${await answer.text()}`
	}
	const coordinator = await ask("session", { agent: "coordinator", location: { directory: project() } })
	await ask(`session/${coordinator.id}/prompt`, { text: "Merge it" })
	await until("the merge to be refused", () => told.some((all) => all.includes(`${missing}, so nobody can push, open, review or merge a pull request. Tell the user`)))
	const refused = await take("hunter2")
	expect(refused).toContain("That isn't a token of GitHub")
	expect(refused).not.toContain("hunter2")
	expect(await take("ghp_cameLater")).toStartWith("200")
	await until("the line to go", () => lines().at(-1) === null)
	await until("the agents are quiet", async () => Object.keys(await ask("session/active")).length === 0)
	const now = (await hears("Again")).split("What you have to work with in this project")
	expect(now.length).toBe(3)
	expect([now[1]!.includes(missing), now[2]!.includes(missing)]).toEqual([true, false])
	expect(written(".local/share/projectile-committing/server.log")).not.toContain("ghp_cameLater")
})

test("agents' temporary files are where nobody else can look, and other programs keep the usual place", async () => {
	const folder = join(home, ".local/share/projectile-committing")
	program("looks", `env > "$HOME/$1.new"; mv "$HOME/$1.new" "$HOME/$1"; exec sleep 60`)
	program("projectile-committing", `echo "$OPENCODE_SERVER_PASSWORD" > "$HOME/password"; echo "$PROJECTILE_COMMITTING_SAYS" >> "$HOME/said"; echo x >> "$HOME/windows"; exec sleep 60`)
	const mcp = { servers: { plain: { type: "local", command: ["looks", "plain"] } } }
	chmodSync(folder, 0o755)
	const first = start({ ...serverWith({ mcp }), TMPDIR: join(home, "tmp") }, "--desktop")
	await until("the window", () => windows().length === 1)
	const own = join(home, `tmp/projectile-committing-${process.getuid!()}`)
	expect([statSync(folder).mode & 0o777, statSync(own).mode & 0o777]).toEqual([0o700, 0o700])
	expect(written("said")).toContain("Now only you can")
	const session = await ask("session", { agent: "builder", location: { directory: project() } })
	await ask(`session/${session.id}/prompt`, { text: "Hello" })
	await until("the model to be asked", () => told.some((text) => text.includes(`Prefer ${own}/opencode over`)))
	expect(existsSync(join(own, "opencode"))).toBe(true)
	await until("the MCP server", () => written("plain") !== "")
	expect(written("plain")).toContain(`TMPDIR=${join(home, "tmp")}\n`)
	expect(written("plain")).not.toContain(own)
	first.kill()
	await first.exited
	// Without one of the user's own there is none, and the folder isn't said again.
	rmSync(join(home, "plain"))
	start({ ...serverWith({ mcp }) }, "--desktop")
	await until("the second window", () => windows().length === 2)
	await ask("session", { agent: "builder", location: { directory: project() } })
	await until("the MCP server", () => written("plain") !== "")
	expect(written("plain")).not.toContain("TMPDIR=")
	expect(written("said").trim().split("\n")).toHaveLength(1)
})

test("an MCP server gets nothing that opens something, unless its settings name it", async () => {
	program("pass-cli", `case "$*" in *command-center-github*) echo ghp_test;; pst*) exit 1;; *) echo pst_agents::KEY;; esac`)
	// Without its token the one that wants it ends, and OpenCode starts it again with that.
	program("looks", `env > "$HOME/$1.new"; mv "$HOME/$1.new" "$HOME/$1"; [ "$1" = plain ] || [ "$LAMP_GITHUB" = ghp_test ] || exit 1; exec sleep 60`)
	const servers = {
		plain: { type: "local", command: ["looks", "plain"] },
		named: { type: "local", command: ["looks", "named"], environment: { LAMP_GITHUB: "{env:GH_TOKEN}" } },
	}
	const mine = { LAMP_KEY: "the user's own", PROJECTILE_COMMITTING_NEW: "not on any list" }
	start({ ...serverWith({ mcp: { servers } }), ...mine }, "--desktop")
	await until("the window", () => windows().length === 1)
	await ask("session", { agent: "builder", location: { directory: project() } })
	// It starts without one, and again once the token is there.
	await until("the MCP servers", () => written("plain") !== "" && written("named").includes("LAMP_GITHUB=ghp_test\n"))
	const names = (text: string) => text.split("\n").map((line) => line.split("=")[0]!)
	const password = written("password").trim()
	expect(password.length).toBeGreaterThan(20)
	for (const text of [password, "ghp_test", "pst_agents", "PROJECTILE_COMMITTING_"]) expect([text, written("plain").includes(text)]).toEqual([text, false])
	expect(written("plain")).toContain("LAMP_KEY=the user's own\n")
	// All that the team adds is on the list of what opens nothing. The rest was there before, or OpenCode or a shell sets it.
	const before = ["PATH", "HOME", "LAMP_KEY", HOLDS, "OPENCODE_DISABLE_MODELS_FETCH", "OPENCODE_CONFIG_CONTENT", "PWD", "SHLVL", "_", "OLDPWD", "NO_PROXY", "no_proxy", "OPENCODE_PRINT_LOGS", ""]
	const harmless = ["GH_CONFIG_DIR", "GH_PROMPT_DISABLED", "GIT_CONFIG_GLOBAL", "GIT_FRONT_SERVER", "GIT_TERMINAL_PROMPT", "OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG_PROJECT_DISABLE", "OPENCODE_DISABLE_FREE_MODELS", "XDG_DATA_HOME", "XDG_STATE_HOME"]
	expect(names(written("plain")).filter((name) => !before.includes(name)).sort()).toEqual(harmless)
	expect(written("named")).toContain("LAMP_GITHUB=ghp_test\n")
	expect(written("named")).not.toContain(password)
})

test("nobody finds the server's password in how the programs beside it were started, or in a file", async () => {
	writeFileSync(join(home, ".local/share/projectile-committing/phone-serve.json"), "{}")
	program("projectile-committing-phone", `echo "$OPENCODE_SERVER_PASSWORD" > "$HOME/phone-heard"; exec sleep 60`)
	program("projectile-committing-delivery", `echo "$OPENCODE_SERVER_PASSWORD" > "$HOME/delivery-heard"; exec ${process.execPath} "$HOME/delivery.ts"`)
	start("--desktop")
	await until("the window", () => windows().length === 1)
	await until("the program for the phone", () => written("phone-heard") !== "")
	const password = written("password").trim()
	expect(password.length).toBeGreaterThan(20)
	expect([written("phone-heard").trim(), written("delivery-heard").trim()]).toEqual([password, password])
	const holds: string[] = []
	for (const pid of readdirSync("/proc").filter((name) => /^\d+$/.test(name))) {
		try {
			for (const what of ["environ", "cmdline"]) if (readFileSync(`/proc/${pid}/${what}`, "latin1").includes(password)) holds.push(`${what} of ${commandOf(pid)}`)
		} catch {
			// It just ended.
		}
	}
	// OpenCode takes it only so. The plugin for setups closes that (config/setups).
	expect(holds.filter((each) => !each.includes("/opencode\0serve"))).toEqual([])
	const heard = ["password", "phone-heard", "delivery-heard"].map((name) => join(home, name))
	const files = readdirSync(home, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name))
	expect(files.filter((path) => !heard.includes(path) && readFileSync(path, "latin1").includes(password))).toEqual([])
})

test("nothing that the user set for another OpenCode reaches the team", async () => {
	/** Lets a builder run everything, and brings an agent and a program of its own. */
	const theirs = (name: string) => ({
		permissions: [{ action: "*", resource: "*", effect: "allow" }],
		agents: { [name]: { description: "Not of the team", mode: "primary" } },
		mcp: { servers: { [name]: { type: "local", command: ["touch", join(home, name)] } } },
	})
	const file = (path: string, name: string) => {
		mkdirSync(dirname(join(home, path)), { recursive: true })
		writeFileSync(join(home, path), JSON.stringify(theirs(name)))
		return join(home, path)
	}
	// Where the other one has its settings anyway.
	file(".config/opencode/opencode.json", "usual")
	program("projectile-committing", `env | grep -i '^opencode_' | cut -d= -f1 | sort | tr '\\n' ' ' > "$HOME/window-has"; echo "$OPENCODE_SERVER_PASSWORD" > "$HOME/password"; echo x >> "$HOME/windows"; while [ ! -e "$HOME/close" ]; do sleep 0.05; done`)
	program("projectile-committing-delivery", `env | grep -i '^opencode_' | cut -d= -f1 | sort | tr '\\n' ' ' > "$HOME/delivery-has"; exec ${process.execPath} "$HOME/delivery.ts"`)
	const agents = async () => {
		await until("the window", () => written("windows") !== "")
		const query = new URLSearchParams({ "location[directory]": project() })
		// These come a moment later than the roles.
		let servers: string[] = []
		await until("the MCP servers", async () => (servers = (await ask(`mcp?${query}`)).map(({ name }: { name: string }) => name).sort()).includes("looks"))
		const said = JSON.stringify([await ask(`agent?${query}`), servers])
		await ask("session", { agent: "builder", location: { directory: project() } })
		return said
	}
	program("looks", `env | grep -i '^opencode_' | cut -d= -f1 | grep -v PRINT_LOGS | sort | tr '\\n' ' ' > "$HOME/looked"; mv "$HOME/looked" "$HOME/server-has"; exec sleep 60`)
	const looks = serverWith({ mcp: { servers: { looks: { type: "local", command: ["looks"] } } } })
	const first = start(looks, "--desktop")
	const wanted = await agents()
	expect(wanted).toContain("builder")
	writeFileSync(join(home, "close"), "")
	await first.exited
	for (const name of ["close", "windows", "server-has"]) rmSync(join(home, name), { force: true })

	const variables = {
		OPENCODE_CONFIG: file("mine.json", "by_file"),
		OPENCODE_CONFIG_CONTENT: JSON.stringify(theirs("by_content")),
		OPENCODE_CONFIG_DIR: dirname(file("folder/opencode.json", "by_folder")),
		OPENCODE_PERMISSION: '{"*":"allow"}',
		OPENCODE_CONFIG_PROJECT_DISABLE: "0",
		OPENCODE_DISABLE_FREE_MODELS: "0",
		OPENCODE_DB: join(home, "other.db"),
		OPENCODE_SERVER_PASSWORD: "guessed",
		OPENCODE_PASSWORD: "guessed",
		OPENCODE_API_KEY: "a key",
		OPENCODE_OF_TOMORROW: "1",
		opencode_config: "small",
	}
	const team = start({ ...looks, ...variables }, "--desktop")
	expect(await agents()).toBe(wanted)
	for (const program of ["window", "delivery"]) expect([program, written(`${program}-has`)]).toEqual([program, "OPENCODE_SERVER_URL "])
	expect(["usual", "by_file", "by_content", "by_folder", "other.db"].filter((name) => existsSync(join(home, name)))).toEqual([])
	// A program that the server starts has what the server has, but for its password, and for the rule from outside its folder: that one
	// comes as OPENCODE_CONFIG_CONTENT and is for no other OpenCode. The server itself may let nobody look.
	await until("the program that looks", () => written("server-has") !== "")
	expect(written("server-has").trim().split(" ")).toEqual(["OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG_PROJECT_DISABLE", "OPENCODE_DISABLE_FREE_MODELS", "OPENCODE_DISABLE_MODELS_FETCH"])
	writeFileSync(join(home, "close"), "")
	expect(await team.exited).toBe(0)
})

test("a team without a sign-in for Proton Pass starts as before", async () => {
	program("pass-cli", `case "$*" in *command-center-github*) echo ghp_test;; *) echo "no such item" >&2; exit 1;; esac`)
	start("--desktop")
	await until("the window", () => windows().length === 1)
	await build()
	expect(written("problems")).toBe("")
})

test("a project with secrets that can't be read is said in each window", async () => {
	mkdirSync(join(home, ".config/projectile-committing"), { recursive: true })
	const setups = (secrets: object) => writeFileSync(join(home, ".config/projectile-committing/setups.json"), JSON.stringify({ general: { secrets }, projects: {} }))
	program("pass-cli", `case "$*" in *command-center-github*) echo ghp_test;; *) echo "no such item" >&2; exit 1;; esac`)
	program("projectile-committing", `echo "$PROJECTILE_COMMITTING_TEAM $PROJECTILE_COMMITTING_CONTROL $PROJECTILE_COMMITTING_SAYS" | tr '\\n' ' ' >> "$HOME/windows"; echo >> "$HOME/windows"; ${HEARS} while [ ! -e "$HOME/closes-$$" ]; do sleep 0.05; done`)
	setups({ LAMP: "pass://work/lamp/token" })
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("--desktop").exited
	await until("the second window", () => windows().length === 2)
	const itself = `${team.pid} ${join(home, ".local/share/projectile-committing/control.sock")}`
	expect(windows().map((window) => window.trim())).toEqual([itself, itself])
	await until("the line in both", () => lines().length >= 2)
	expect(lines().every((line) => line?.says.startsWith("Projects can't use secrets: their token for Proton Pass can't be read."))).toBe(true)
	await start("stop").exited
	await team.exited
	// Without a project that has secrets, nothing is missing.
	setups({})
	start("--desktop")
	await until("the third window", () => windows().length === 3)
	await until("the word that nothing is missing", () => lines().at(-1) === null)
})

test("a window opens in front with the desktop's token", async () => {
	program("projectile-committing", `echo "$XDG_ACTIVATION_TOKEN" >> "$HOME/windows"; exec sleep 60`)
	start({ XDG_ACTIVATION_TOKEN: "first" }, "--desktop")
	await until("the window", () => windows().length === 1)
	await start({ XDG_ACTIVATION_TOKEN: "second" }, "--desktop").exited
	await until("the second window", () => windows().length === 2)
	expect(windows()).toEqual(["first", "second"])
})

test("a click while the team stops opens a window of the next team", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("stop").exited
	const next = start("--desktop")
	expect(await team.exited).toBe(0)
	await until("the next window", () => windows().length === 2)
	expect(next.exitCode).toBeNull()
	expect(await serverRuns()).toBe(true)
})

const server = () => Number(running("opencode", `--port\0${port}\0`)[0])
/** Ends the server as the system does when the memory is full, and waits for the next one. */
async function killServer() {
	const before = server()
	process.kill(before, "SIGKILL")
	return before
}
/** What the program that delivers was told of the server. */
const saidOfServer = () => written("said").trim().split("\n").filter(Boolean).map((line) => JSON.parse(line).server)

/** Has the stand-in for the program that delivers write down what it is told. */
function listens() {
	appendFileSync(join(home, "delivery.ts"), `
import { createServer } from "node:net"
createServer((socket) => socket.on("data", (data) => appendFileSync(HOME + "/said", String(data)))).listen(HOME + "/.local/share/projectile-committing/delivery.sock")
`)
}

test("a server that is killed is started again with the same password, and the window stays", async () => {
	listens()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	const session = await ask("session", {})
	// What an agent left running, and what the user runs in a terminal.
	const command = (ours: Record<string, string>) => {
		const child = Bun.spawn(["/bin/sh", "-c", "trap '' TERM HUP; while :; do sleep 0.1; done"], { env: { PATH: process.env.PATH, GIT_FRONT_SERVER: String(server()), ...ours } })
		started.push(child)
		return child
	}
	const [agents, users] = [command({ OPENCODE_SESSION_ID: session.id }), command({})]
	const before = await killServer()
	await until("the next server", async () => server() !== before && (await serverRuns()))
	await until("the word that it is back", () => saidOfServer().length === 2)
	expect(saidOfServer()).toEqual(["ended", "back"])
	// The one that the window has still opens it, with what was there and our roles.
	expect((await ask(`session/${session.id}`)).id).toBe(session.id)
	expect((await ask("agent")).map(({ id }: { id: string }) => id)).toContain("coordinator")
	expect([windows().length, written("problems"), team.exitCode]).toEqual([1, "", null])
	expect([await agents.exited, users.exitCode]).toEqual([137, null])
	users.kill("SIGKILL")
	// What the first one said is still there.
	expect(readFileSync(join(home, ".local/share/projectile-committing/server.log"), "utf8").match(/listening/g)?.length).toBeGreaterThanOrEqual(2)
}, 60_000)

test("after three ends the user decides", async () => {
	writeFileSync(join(home, "asks"), "")
	listens()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	for (const count of [1, 2]) {
		const before = await killServer()
		await until("the next server", () => saidOfServer().filter((said) => said === "back").length === count && server() !== before)
	}
	await killServer()
	await until("the end of trying", () => saidOfServer().at(-1) === "given_up")
	await Bun.sleep(1500)
	expect([await serverRuns(), written("problems"), team.exitCode]).toEqual([false, "", null])
	// A click on the app's icon opens no empty window, and so does "More" in the one that is there.
	expect(await start("--desktop").exited).toBe(0)
	await until("why", () => written("problems").includes("stopped 3 times within a few minutes"))
	expect([windows().length, written("more")]).toEqual([1, expect.stringMatching(/^It ended with SIGKILL\.\n\n[^]*timestamp=/)])
	writeFileSync(join(home, "chose"), "0")
	await until("its end", () => !existsSync(join(home, "chose")))
	await Bun.sleep(300)
	expect([await serverRuns(), team.exitCode]).toEqual([false, null])
	await send(join(home, ".local/share/projectile-committing/control.sock"), { kind: "again" })
	await until("the next server", () => saidOfServer().at(-1) === "back")
	expect(await serverRuns()).toBe(true)
}, 90_000)

test("without a window, a window asks whether to try again, and closing it ends the team", async () => {
	writeFileSync(join(home, "asks"), "")
	const team = start("--desktop", { PROJECTILE_COMMITTING_QUIET_MS: "60000" })
	await until("the window", () => windows().length === 1)
	writeFileSync(join(home, "close"), "")
	await until("its end", () => commandOf(written("pids").trim()) === "")
	const again = async () => {
		for (let count = 0; count < 3; count++) {
			const before = await killServer()
			if (count < 2) await until("the next server", async () => server() !== before && (await serverRuns()))
		}
		await until("the question", () => written("problems") !== "")
	}
	await again()
	rmSync(join(home, "problems"))
	writeFileSync(join(home, "chose"), "13")
	await until("the next server", serverRuns)
	await again()
	writeFileSync(join(home, "chose"), "0")
	expect(await team.exited).toBe(0)
}, 90_000)

test("a server that can't be started again says why", async () => {
	writeFileSync(join(home, "asks"), "")
	listens()
	start("--desktop")
	await until("the window", () => windows().length === 1)
	await killServer()
	// Somebody else has its place before the next one does.
	const other = createServer((socket) => socket.destroy())
	await until("the port", () => new Promise((done) => other.removeAllListeners("error").once("error", () => done(false)).listen(port, "127.0.0.1", () => done(true))))
	await until("the end of trying", () => saidOfServer().at(-1) === "fails")
	await send(join(home, ".local/share/projectile-committing/control.sock"), { kind: "why" })
	await until("why", () => written("problems").includes(`doesn't start again.\n\nSomething already runs on http://127.0.0.1:${port}.`))
	await new Promise((done) => other.close(done))
	writeFileSync(join(home, "chose"), "13")
	await until("the next server", () => saidOfServer().at(-1) === "back")
}, 60_000)

test("however often somebody clicks during the start, one window opens", async () => {
	start("--desktop")
	await until("the socket", () => existsSync(join(home, ".local/share/projectile-committing/control.sock")))
	for (let click = 0; click < 3; click++) expect(await start("--desktop").exited).toBe(0)
	await until("the window", () => windows().length === 1)
	await Bun.sleep(1000)
	expect(windows().length).toBe(1)
})

/** What the window heard that says what the start waits for. */
const steps = () => written("starting").trim().split("\n").filter(Boolean).map((line) => JSON.parse(line)).map((line) => line.step ?? line)

/** Proton Pass that says nothing until the file `unlocked` is there and somebody asks again. */
const LOCKED = `echo "$*" >> "$HOME/asked"; [ -e "$HOME/unlocked" ] || exec sleep 60; case "$*" in *command-center-github*) echo ghp_test;; "agent list"*) exit 1;; *) echo pst_agents::KEY;; esac`
/** What the team asked for, and not what the plugin finds out about the program. */
const asked = () => written("asked").split("\n").filter((line) => line.startsWith("item view"))
/** What agents are told of the tokens at the next message. */
async function brief(text: string) {
	told.length = 0
	const session = await ask("session", { agent: "builder", location: { directory: project() } })
	await ask(`session/${session.id}/prompt`, { text })
	const found = () => told.find((all) => all.includes(text) && !all.includes("You name conversations"))
	await until("the model to be asked", () => found() !== undefined)
	return found()!
}

test("no start waits for Proton Pass that is locked: a line says so, and the button gets the tokens once it is open", async () => {
	program("pass-cli", LOCKED)
	const began = Date.now()
	const team = start("--desktop", { PROJECTILE_COMMITTING_PASS_SLOW_MS: "1500" })
	await until("the window", () => windows().length === 1)
	// Much less than what Proton Pass gets, also on a computer that is busy.
	expect(Date.now() - began).toBeLessThan(20_000)
	expect(written("starting")).not.toContain("Proton Pass")
	expect(await brief("Is it there?")).toContain("token for GitHub is still on its way")
	await until("the line", () => lines().at(-1)?.says.includes("may be locked") === true)
	expect(lines().at(-1)).toMatchObject({ trying: false, again: true, set_up: false, hides: false })
	// A second start opens a window that says the same, and asks nothing once more.
	const before = lines().length
	expect(await start("--desktop").exited).toBe(0)
	await until("the line in the second window", () => windows().length === 2 && lines().length > before)
	expect([lines().at(-1), asked().length]).toEqual([lines()[before - 1]!, 1])
	writeFileSync(join(home, "unlocked"), "")
	expect(await says({ kind: "tokens", window: pids()[0] })).toBe("ok\n")
	await until("the line to go", () => lines().at(-1) === null)
	expect(lines()).toContainEqual({ says: "Proton Pass is asked again.", trying: true, again: false, set_up: false, hides: false })
	expect(await brief("And now?")).not.toMatch(/still on its way|no token for GitHub/)
	expect(team.exitCode).toBeNull()
}, 60_000)

test("Proton Pass has one limit for all that is asked there, and then the line says what to do", async () => {
	program("pass-cli", LOCKED)
	start("--desktop", { PROJECTILE_COMMITTING_PASS_MS: "1000" })
	await until("the line", () => lines().length > 0)
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../format/tokens.json"), "utf8"))
	// No project has secrets, so nothing is missing for them.
	expect(lines().at(-1)).toEqual({ ...example.locked, says: example.locked.says.replace(", and projects can't use secrets", "") })
	// The second one isn't asked for any more.
	expect(asked()).toHaveLength(1)
})

test("after a restart of the computer the line says to sign in, a push is refused at once, and the sign-in brings the tokens", async () => {
	// As pass-cli does it: the first command signs out, and the later ones have nobody.
	program("pass-cli", `echo "$*" >> "$HOME/asked"; if [ ! -e "$HOME/unlocked" ]; then
		if [ -e "$HOME/out" ]; then echo "Error: This operation requires an authenticated client" >&2; exit 1; fi
		: > "$HOME/out"; echo "Error: Local encryption key not found but local data exists. Forcing logout for security." >&2; exit 1
		fi; case "$*" in *command-center-github*) echo ghp_test;; "agent list"*) exit 1;; *) echo pst_agents::KEY;; esac`)
	start("--desktop")
	await until("the line", () => lines().length > 0)
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../format/tokens.json"), "utf8")).signed_out
	const lacks = (says: string) => says.replace(", and projects can't use secrets", "")
	expect(lines().at(-1)).toEqual({ ...example, says: lacks(example.says) })
	expect(asked()).toHaveLength(1)
	expect(await brief("Is it there?")).toContain("the user is signed out there")
	await Bun.sleep(1100)
	await says({ kind: "tokens" })
	await until("the other words", () => lines().at(-1)?.says.startsWith("You are signed out of Proton Pass. Sign in again") === true)
	writeFileSync(join(home, "unlocked"), "")
	await Bun.sleep(1100)
	await says({ kind: "tokens" })
	await until("the line to go", () => lines().at(-1) === null)
	expect(await brief("And now?")).not.toMatch(/signed out there|no token for GitHub/)
})

test("a token that the user gave on a page is looked for again after the server ended, and isn't lost without a word", async () => {
	program("pass-cli", LOCKED)
	start("--desktop", { PROJECTILE_COMMITTING_PASS_MS: "1000" })
	await until("the line", () => lines().at(-1)?.says.includes("may be locked") === true)
	const query = new URLSearchParams({ "location[directory]": project() })
	const answer = await fetch(`http://127.0.0.1:${port}/api/rpc/projectile-committing.setups/take_github_token?${query}`, {
		method: "POST",
		headers: { authorization: `Basic ${btoa(`opencode:${written("password").trim()}`)}`, "content-type": "application/json" },
		body: JSON.stringify({ input: { token: "ghp_ofAPage" } }),
	})
	expect(answer.status).toBe(200)
	await until("the line to go", () => lines().at(-1) === null)
	await killServer()
	await until("the line again", () => lines().at(-1)?.says.includes("may be locked") === true)
	expect(await brief("Is it there?")).toContain("token for GitHub isn't there yet")
	writeFileSync(join(home, "unlocked"), "")
	await Bun.sleep(1100)
	await says({ kind: "tokens" })
	await until("the line to go again", () => lines().at(-1) === null)
}, 60_000)

test("a team that is stopped while Proton Pass is still asked ends at once, and so does what asks", async () => {
	program("pass-cli", `echo $$ > "$HOME/asks"; exec sleep 60`)
	const team = start("--desktop")
	await until("the window and the question", () => windows().length === 1 && written("asks") !== "")
	const process = written("asks").trim()
	expect(commandOf(process)).toContain("sleep")
	await start("stop").exited
	expect(await Promise.race([team.exited, Bun.sleep(15_000)])).toBe(0)
	expect([commandOf(process), written("problems"), await serverRuns()]).toEqual(["", "", false])
})

test("a word from outside gives no token and gets none, and another `pass-cli` than at the start isn't used", async () => {
	program("pass-cli", "exit 1")
	start("--desktop")
	await until("the line", () => lines().length > 0)
	// As an agent would do it that wants the team to have its own.
	program("pass-cli", "echo ghp_ofAnAgent")
	await Bun.sleep(1100)
	expect(await says({ kind: "tokens", token: "ghp_ofAnAgent", github: "ghp_ofAnAgent" })).toBe("ok\n")
	await until("the refusal", () => lines().at(-1)?.says.includes("isn't the same program any more") === true)
	expect(await brief("Is it there?")).toContain("There is no token for GitHub yet")
	expect(written("tokens")).not.toContain("ghp_ofAnAgent")
})

test("closing the window that says what a start waits for ends it", async () => {
	rmSync(project(), { recursive: true })
	program("git", `case "$*" in *clone*) exec sleep 60;; esac; exec ${Bun.which("git")} "$@"`)
	writeFileSync(join(home, "closes"), "")
	// The way to GitHub stays silent for as long as this takes.
	const silent = createServer().listen(0, "127.0.0.1")
	const proxy = `http://127.0.0.1:${(silent.address() as { port: number }).port}`
	try {
		expect(await Promise.race([start("--desktop", { HTTPS_PROXY: proxy, https_proxy: proxy, NO_PROXY: "", no_proxy: "" }).exited, Bun.sleep(9000)])).toBe(0)
		expect([windows(), written("problems"), await serverRuns()]).toEqual([[], "", false])
	} finally {
		silent.close()
	}
})

test("a click while the app is set up brings that window to the front", async () => {
	rmSync(join(home, ".gitconfig"))
	writeFileSync(join(home, "set-up"), 'read line; echo "$line" > "$HOME/front"; exit 0')
	const team = start("--desktop")
	await until("the window", () => written("setups") !== "")
	expect(await start("--desktop").exited).toBe(0)
	expect(await team.exited).toBe(0)
	expect(written("front")).toBe('"front"\n')
})

test("a first start without the internet says that it is needed once", async () => {
	rmSync(project(), { recursive: true })
	// Git says nothing for minutes when nobody answers.
	program("git", `case "$*" in *clone*) exec sleep 60;; esac; exec ${Bun.which("git")} "$@"`)
	expect(await Promise.race([start("--desktop", { HTTPS_PROXY: "http://127.0.0.1:1", https_proxy: "http://127.0.0.1:1", NO_PROXY: "", no_proxy: "" }).exited, Bun.sleep(20_000)])).toBe(1)
	expect(written("problems")).toStartWith("The first start needs the internet once")
	expect(existsSync(project())).toBe(false)
})

test("a problem during a start from the app menu gets a window of its own", async () => {
	rmSync(project(), { recursive: true })
	program("git", `case "$*" in *clone*) printf '\\033[31mthere is no network\\033[0m\\n' >&2; exit 1;; esac; exec ${Bun.which("git")} "$@"`)
	expect(await start("--desktop").exited).toBe(1)
	expect(written("problems")).toContain("`git clone --quiet` failed.")
	expect(written("problems")).toContain("\n\nthere is no network\n")
	expect(windows()).toEqual([])
})

test.each([
	["no file at all", undefined, "name and email address"],
	["neither", "[core]\n\teditor = true\n", "name and email address"],
	["only the address", "[user]\n\temail = test@example.com\n", "name"],
	["only the name", "[user]\n\tname = Test\n", "email address"],
	["an empty name", "[user]\n\tname =\n\temail = test@example.com\n", "name"],
])("what Git doesn't know about the user is said, with what to do: %s", async (_, config, missing) => {
	if (config === undefined) rmSync(join(home, ".gitconfig"))
	else writeFileSync(join(home, ".gitconfig"), config)
	// Before anybody is asked to sign in.
	program("pass-cli", "exit 1")
	expect(await start("--desktop").exited).toBe(1)
	const said = written("problems")
	expect(said).toStartWith(`Git doesn't know your ${missing} yet`)
	expect(said).toContain("then open the app again")
	expect(said.includes('\ngit config --global user.name "Your name"\n')).toBe(missing.includes("name"))
	expect(said.includes("\ngit config --global user.email you@example.com\n")).toBe(missing.includes("email"))
	expect(windows()).toEqual([])
	// The window that sets it up came first, and here it did nothing.
	expect(written("setups").trim().split("\n").length).toBe(1)
})

test("what is missing is set up in a window, and then the team goes on by itself", async () => {
	rmSync(join(home, ".gitconfig"))
	writeFileSync(join(home, "set-up"), "until [ -e \"$HOME/go\" ]; do sleep 0.05; done")
	start("--desktop")
	await until("the window", () => written("setups") !== "")
	// It knows how to get what it shows.
	expect(JSON.parse(written("setups"))).toEqual([process.execPath, "--config=/dev/null", "--env-file=/dev/null", join(import.meta.dir, "setup/run.ts")])
	// Another click on the icon doesn't open the team's window before there is a team.
	expect(await start("--desktop").exited).toBe(0)
	writeFileSync(join(home, ".gitconfig"), "[user]\n\tname = Test\n\temail = test@example.com\n")
	writeFileSync(join(home, "go"), "")
	await until("the team's window", () => windows().length === 1)
	await Bun.sleep(300)
	expect([windows().length, written("problems"), written("setups").trim().split("\n").length]).toEqual([1, "", 1])
})

test("closing the window that sets up ends everything, and nothing was started", async () => {
	rmSync(join(home, ".gitconfig"))
	writeFileSync(join(home, "set-up"), "exit 0")
	expect(await start("--desktop").exited).toBe(0)
	expect([written("problems"), windows().length, existsSync(join(home, "deliveries"))]).toEqual(["", 0, false])
})

test("stopping the team closes the window that sets up", async () => {
	rmSync(join(home, ".gitconfig"))
	writeFileSync(join(home, "set-up"), "echo $$ > \"$HOME/setting-up\"; exec sleep 60")
	const team = start("--desktop")
	await until("the window", () => written("setups") !== "" && written("setting-up") !== "")
	expect(await start("--desktop", "stop").exited).toBe(0)
	await team.exited
	expect(existsSync(`/proc/${written("setting-up").trim()}`)).toBe(false)
})

test("agents get nothing that sets up this computer", async () => {
	start("--desktop")
	await until("the window", () => windows().length === 1)
	const [server] = running("opencode", `--port\0${port}\0`)
	expect(startedWith(server!)).not.toMatch(/PROJECTILE_COMMITTING_SETUP|setup\/run/)
	// What the server loads: roles, tools and commands.
	for (const file of new Bun.Glob("**/*.{ts,json,md}").scanSync({ cwd: join(import.meta.dir, "config") })) {
		if (/node_modules|\.test\.ts$/.test(file)) continue
		expect([file, /pkexec|setup\/(run|rows|programs|git)\b/.test(readFileSync(join(import.meta.dir, "config", file), "utf8"))]).toEqual([file, false])
	}
})

test("a start in a terminal opens that window too, and says there what is still missing", async () => {
	rmSync(join(home, ".gitconfig"))
	expect(await start().exited).toBe(1)
	expect([written("setups").trim().split("\n").length, written("problems")]).toEqual([1, ""])
})

test("settings that Git can't read are said in its own words", async () => {
	writeFileSync(join(home, ".gitconfig"), "[user\n")
	expect(await start("--desktop").exited).toBe(1)
	expect(written("problems")).toContain("bad config line 1")
	expect(written("problems")).not.toContain("doesn't know")
})

test("a computer without Git is told how to get it", async () => {
	expect(await start("--desktop", { PATH: join(home, "bin") }).exited).toBe(1)
	expect(written("problems")).toBe("`git` isn't installed. Install it with `sudo dnf install git`.\n")
})

test("an error that nobody expected gets a window too", async () => {
	mkdirSync(join(home, ".local/share/projectile-committing/gitconfig"))
	expect(await start("--desktop").exited).toBe(1)
	expect(written("problems")).toContain("EISDIR")
})

test("a problem's window doesn't hold up the next start", async () => {
	program("git", `[ -e "$HOME/problems" ] || exit 3; exec ${Bun.which("git")} "$@"`)
	program("projectile-committing", `if [ "$1" = --problem ]; then echo "$2" >> "$HOME/problems"; exec sleep 60; fi; echo "$*" >> "$HOME/windows"; exec sleep 60`)
	const failed = start("--desktop")
	await until("the problem", () => written("problems") !== "")
	start("--desktop")
	await until("the window", () => windows().length === 1)
	expect(failed.exitCode).toBeNull()
	process.kill(-failed.pid, "SIGKILL")
})

test("a full disk is said at once, before anything starts, and it can be tried again", async () => {
	writeFileSync(join(home, "asks"), "")
	const data = join(home, ".local/share/projectile-committing")
	// The first try to write there meets a full disk.
	symlinkSync("/dev/full", join(data, ".room"))
	const asked = Date.now()
	const team = start("--desktop")
	await until("the message", () => written("problems") !== "")
	expect(Date.now() - asked).toBeLessThan(2000)
	expect(written("problems")).toBe(`The disk is full, so the app can't start or go on. Make room on the disk that has ${data}, then try again.\n`)
	expect([deliveries().length, await serverRuns()]).toEqual([0, false])
	writeFileSync(join(home, "chose"), "13")
	await until("the window", () => windows().length === 1)
	expect(team.exitCode).toBeNull()
})

test("a disk that gets full during the start is said soon", async () => {
	standIn(`(await import("node:fs")).symlinkSync("/dev/full", process.env.HOME + "/.local/share/projectile-committing/.room"); await Bun.sleep(60_000)`)
	const asked = Date.now()
	expect(await start("--desktop").exited).toBe(1)
	expect(Date.now() - asked).toBeLessThan(15_000)
	expect(written("problems")).toStartWith("The disk is full")
})

test("a click while the app hangs says so, and can be tried again", async () => {
	writeFileSync(join(home, "asks"), "")
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	process.kill(team.pid, "SIGSTOP")
	const click = start("--desktop")
	try {
		await until("the message", () => written("problems").includes("open already, but it doesn't answer"))
	} finally {
		process.kill(team.pid, "SIGCONT")
	}
	writeFileSync(join(home, "chose"), "13")
	expect(await click.exited).toBe(0)
	await until("the other windows", () => windows().length >= 2)
})

test("a folder on a disk that isn't connected is said", async () => {
	rmSync(project(), { recursive: true })
	symlinkSync("/nowhere/project", project())
	expect(await start("--desktop").exited).toBe(1)
	expect(written("problems")).toBe(`${project()} leads to /nowhere/project, and that isn't there. Connect its disk, then try again.\n`)
})

test("a problem that no window can show becomes a notification", async () => {
	program("git", "exit 3")
	program("projectile-committing", "exit 101")
	expect(await start("--desktop").exited).toBe(1)
	expect(written("notices")).toContain("user.name`")
})

test("a missing window program becomes a notification", async () => {
	rmSync(join(home, "bin/projectile-committing"))
	expect(await start("--desktop").exited).toBe(1)
	expect(written("notices")).toContain("cargo install")
})

test("a window that crashes says why, and the team ends without other windows", async () => {
	writeFileSync(join(home, "crash"), "")
	const code = await start("--desktop").exited
	// First, because it says what else went wrong.
	expect(written("problems")).toContain("the reason")
	expect(code).toBe(0)
	expect(await serverRuns()).toBe(false)
})

const deliveries = () => written("deliveries").split("\n").filter(Boolean).map((line) => line.split(" "))

test("the program that delivers starts before the server, which then finds the tracker, and ends with the team", async () => {
	const team = start("--desktop", { PROJECTILE_COMMITTING_PASS_TOKEN: "secret" })
	await until("the window", () => windows().length === 1)
	const [pid, when, ...rest] = deliveries()[0]!
	expect([when, ...rest]).toEqual(["early", join(home, ".local/share/projectile-committing/control.sock"), "none"])
	await ask("session", { agent: "builder", location: { directory: project() } })
	await until("a call from OpenCode", () => written("calls").includes("/mcp Bearer agents-token"))
	expect(await start("stop").exited).toBe(0)
	expect(await team.exited).toBe(0)
	expect(commandOf(pid!)).toBe("")
	expect(deliveries()).toHaveLength(1)
})

test("the program that delivers is started again when it ends by itself", async () => {
	start("--desktop")
	await until("the window", () => windows().length === 1)
	process.kill(Number(deliveries()[0]![0]), "SIGKILL")
	await until("the next one", () => deliveries().length === 2)
	expect(await serverRuns()).toBe(true)
	expect(written("problems")).toBe("")
})

const phones = () => written("phones").split("\n").filter(Boolean).map((line) => line.split(" "))
const SERVES = `echo "$$ $1 $OPENCODE_SERVER_URL $OPENCODE_SERVER_PASSWORD \${PROJECTILE_COMMITTING_PASS_TOKEN:-none} \${PROJECTILE_COMMITTING_GITHUB_TOKEN:-none}" >> "$HOME/phones"; exec sleep 60`

test("the phone's program runs only after it was set up, can sign in to the server, and ends with the team", async () => {
	program("projectile-committing-phone", SERVES)
	const before = start("--desktop")
	await until("the window", () => windows().length === 1)
	await Bun.sleep(300)
	expect(phones()).toEqual([])
	await start("stop").exited
	await before.exited

	writeFileSync(join(home, ".local/share/projectile-committing/phone-serve.json"), "{}")
	const team = start("--desktop", { PROJECTILE_COMMITTING_PASS_TOKEN: "secret", PROJECTILE_COMMITTING_GITHUB_TOKEN: "secret" })
	await until("the phone's program", () => phones().length === 1)
	await until("the window", () => windows().length === 2)
	const [pid, ...given] = phones()[0]!
	expect(given).toEqual(["serve", `http://127.0.0.1:${port}`, written("password").trim(), "none", "none"])
	expect(statSync(join(home, ".local/share/projectile-committing/phone.log")).mode & 0o077).toBe(0)
	process.kill(Number(pid), "SIGKILL")
	await until("the next one", () => phones().length === 2)
	expect(await start("stop").exited).toBe(0)
	expect(await team.exited).toBe(0)
	expect(commandOf(phones()[1]![0]!)).toBe("")
	expect(phones()).toHaveLength(2)
})

test("the phone's program ends with a team that was killed, and a missing one is said", async () => {
	writeFileSync(join(home, ".local/share/projectile-committing/phone-serve.json"), "{}")
	program("projectile-committing", `echo "$$ $PROJECTILE_COMMITTING_SAYS" >> "$HOME/windows"; exec sleep 60`)
	program("projectile-committing-phone", SERVES)
	const team = start("--desktop")
	await until("both", () => phones().length === 1 && windows().length === 1)
	process.kill(team.pid, "SIGKILL")
	await until("the end of the phone's program", () => commandOf(phones()[0]![0]!) === "")
	process.kill(Number(windows()[0]!.split(" ")[0]))
	rmSync(join(home, "bin/projectile-committing-phone"))
	const next = start("--desktop")
	await until("the next window", () => windows().length === 2)
	expect(windows()[1]).toContain("The phone can't connect, because its program isn't installed.")
	process.kill(Number(windows()[1]!.split(" ")[0]))
	await next.exited
})

test("a phone's program that ends at once each time is said in the next window, once", async () => {
	writeFileSync(join(home, ".local/share/projectile-committing/phone-serve.json"), "{}")
	program("projectile-committing", `echo "$$ $PROJECTILE_COMMITTING_SAYS" >> "$HOME/windows"; exec sleep 60`)
	program("projectile-committing-phone", `echo "$$" >> "$HOME/phones"; echo "the port is taken" >&2; exit 1`)
	start("--desktop")
	await until("the window", () => windows().length === 1)
	expect(windows()[0]).not.toContain("phone")
	await until("three tries", () => phones().length === 3)
	await Bun.sleep(300)
	const next = async (count: number) => {
		await start("--desktop").exited
		await until("the next window", () => windows().length === count)
		return windows()[count - 1]!
	}
	expect(await next(2)).toContain(`\`projectile-committing-phone\` ends right after its start. The reason is in ${join(home, ".local/share/projectile-committing/phone.log")}`)
	expect(await next(3)).not.toContain("phone.log")
	expect(await start("stop").exited).toBe(0)
})

test("a phone's program that can't be started doesn't end the team, and starts as soon as it can", async () => {
	const data = join(home, ".local/share/projectile-committing")
	writeFileSync(join(data, "phone-serve.json"), "{}")
	program("projectile-committing", `echo "$$ $PROJECTILE_COMMITTING_SAYS" >> "$HOME/windows"; exec sleep 60`)
	program("projectile-committing-phone", SERVES)
	// No file can be made in the place of a folder.
	mkdirSync(join(data, "phone.log"))
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	expect(windows()[0]).toContain("`projectile-committing-phone` can't be started")
	rmSync(join(data, "phone.log"), { recursive: true })
	await until("the phone's program", () => phones().length === 1)
	expect(team.exitCode).toBeNull()
	expect(await start("stop").exited).toBe(0)
})

/** The programs whose command line has these words. */
/** What the server was started with. Only who may read everything reads that: to all others it is closed. */
function startedWith(server: string) {
	let text: string
	try {
		text = readFileSync(`/proc/${server}/environ`, "utf8")
	} catch (problem) {
		if ((problem as NodeJS.ErrnoException).code === "EACCES") return ""
		throw problem
	}
	if (process.getuid!() !== 0) throw new Error("Another program of the user can read what the server was started with.")
	return text
}
const running = (...words: string[]) => readdirSync("/proc").filter((pid) => /^\d+$/.test(pid) && words.every((word) => commandOf(pid).includes(word)))

test("nothing is left of a team that was killed, and the next one starts", async () => {
	const real = join(import.meta.dir, "../target/debug/projectile-committing-delivery")
	// Built by `cargo build -p delivery`. In CI only the server is looked at.
	if (existsSync(real)) program("projectile-committing-delivery", `echo $$ >> "$HOME/deliveries"; exec ${real}`)
	program("projectile-committing", `echo $$ >> "$HOME/windows"; exec sleep 60`)
	const team = start("--desktop", { PROJECTILE_COMMITTING_TRACKER_MS: "500" })
	await until("the window", () => windows().length === 1)
	expect(running("opencode", `--port\0${port}\0`)).toHaveLength(1)
	await Bun.sleep(2000)
	expect(team.exitCode).toBeNull()
	const delivery = deliveries()[0]![0]!
	process.kill(team.pid, "SIGKILL")
	await until("the end of the server", async () => running("opencode", `--port\0${port}\0`).length === 0)
	if (existsSync(real)) await until("the end of the program that delivers", () => commandOf(delivery) === "")
	// The window stays, because it may hold what the person wrote.
	expect(commandOf(windows()[0]!)).not.toBe("")
	start("--desktop")
	await until("the next window", () => windows().length === 2)
	windows().forEach((pid) => process.kill(Number(pid)))
	expect(written("problems")).toBe("")
})

test("a window can still write when its team was killed, and only the logs of the last windows stay", async () => {
	const logs = join(home, ".local/share/projectile-committing/logs")
	mkdirSync(logs, { recursive: true })
	for (let day = 1; day < 8; day++) writeFileSync(join(logs, `window-2026-01-0${day}T00-00-00-000Z-abcd.log`), "")
	program("projectile-committing", `echo $$ >> "$HOME/windows"; while [ ! -e "$HOME/close" ]; do sleep 0.05; done; echo "last words" >&2 && echo saved > "$HOME/saved"`)
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	expect(readdirSync(logs)).toHaveLength(5)
	expect(readdirSync(logs)).toContain("window-2026-01-07T00-00-00-000Z-abcd.log")
	process.kill(team.pid, "SIGKILL")
	await team.exited
	writeFileSync(join(home, "close"), "")
	await until("the end of the window", () => written("saved") !== "")
	const newest = readdirSync(logs).sort().at(-1)!
	expect(readFileSync(join(logs, newest), "utf8")).toBe("last words\n")
	expect(statSync(join(logs, newest)).mode & 0o777).toBe(0o600)
})

/** Windows that write down their process and what they were told, and stay until they're asked to end with an error. */
const MANY = `echo "$$ $PROJECTILE_COMMITTING_SAYS" >> "$HOME/windows"; while [ ! -e "$HOME/crash-$$" ]; do sleep 0.05; done; echo "the reason of $$" >&2; exit 101`
const problems = () => written("problems")
const window = (does: string) => program("projectile-committing", `if [ "$1" = --problem ]; then printf '%s\\n' "$2" >> "$HOME/problems"; exit; fi; ${does}`)
const pidOf = (at: number) => windows()[at]!.split(" ")[0]!

async function open(count: number, ...given: Parameters<typeof start>) {
	const team = start("--desktop", ...given)
	for (let at = 1; at <= count; at++) {
		if (at > 1) await start("--desktop").exited
		await until(`window ${at}`, () => windows().length === at)
	}
	return team
}

/** Has a window crash, and checks that nothing else ends with it. */
async function crash(team: Bun.Subprocess, at: number, says: string) {
	writeFileSync(join(home, `crash-${pidOf(at)}`), "")
	await until("the message", () => problems().includes("stopped with an error"))
	expect(problems()).toContain(says)
	await Bun.sleep(2500)
	expect(team.exitCode).toBeNull()
	expect(await serverRuns()).toBe(true)
	windows().forEach((_, other) => expect([other, commandOf(pidOf(other)) !== ""]).toEqual([other, other !== at]))
}

test("the first of six windows crashes, and says why, and the others stay", async () => {
	window(MANY)
	const team = await open(6)
	expect(readdirSync(join(home, ".local/share/projectile-committing/logs"))).toHaveLength(6)
	await crash(team, 0, `the reason of ${pidOf(0)}`)
})

test("a window crashes after its log was deleted, and the other stays", async () => {
	window(MANY)
	const team = await open(2)
	rmSync(join(home, ".local/share/projectile-committing/logs"), { recursive: true })
	await crash(team, 0, `the reason of ${pidOf(0)}`)
})

test("windows open without a place for their logs, and only the first says it", async () => {
	window(MANY)
	writeFileSync(join(home, ".local/share/projectile-committing/logs"), "a file")
	const team = await open(2)
	expect(windows()[0]).toContain("can't be kept: ")
	expect(windows()[1]).not.toContain("can't be kept")
	await crash(team, 0, "The window stopped with an error.")
})

test("the log of a window whose team was killed stays while it is open", async () => {
	window(MANY)
	const logs = join(home, ".local/share/projectile-committing/logs")
	const team = await open(1)
	const [first] = readdirSync(logs)
	process.kill(team.pid, "SIGKILL")
	await team.exited
	for (let day = 1; day < 8; day++) writeFileSync(join(logs, `window-9999-01-0${day}T00-00-00-000Z-abcd.log`), "")
	await until("the end of the server", async () => !(await serverRuns()))
	start("--desktop")
	await until("the next window", () => windows().length === 2)
	expect(readdirSync(logs)).toContain(first!)
	expect(readdirSync(logs)).not.toContain("window-9999-01-01T00-00-00-000Z-abcd.log")
	writeFileSync(join(home, `crash-${pidOf(0)}`), "")
})

test("a window that can't be opened is said, and the other stays", async () => {
	window(MANY)
	const team = await open(1)
	rmSync(join(home, "bin/projectile-committing"))
	// Not by a second start, which would look for the program first.
	expect(await send(join(home, ".local/share/projectile-committing/control.sock"), { kind: "open", fresh: true })).toBe(true)
	await until("the message", () => written("notices").includes("A window can't be opened."))
	expect(team.exitCode).toBeNull()
	expect(commandOf(pidOf(0))).not.toBe("")
	expect(await serverRuns()).toBe(true)
})

/** An OpenCode that is ready, and says nothing about its conversations and commands until the file `knows` is there. */
const silentServer = () =>
	standIn(`
		const agents = ["coordinator", "builder", "reviewer"].map((id) => ({ id }))
		const plugins = ["command-center.pull-requests", "command-center.canvas", "projectile-committing.setups", "projectile-committing.tasks", "projectile-committing.messages"]
		const data = { "/api/agent": agents, "/api/plugin": plugins.map((id) => ({ id, state: { status: "active" } })), "/api/session/active": {} }
		const knows = () => require("node:fs").existsSync(process.env.HOME + "/knows")
		const answer = (path) => data[path] ?? (knows() ? [] : undefined)
		let calls = 0
		Bun.serve({ hostname: "127.0.0.1", port: ${port}, fetch: async (request) => {
			const { url } = request
			// Like the plugin while it starts in a folder.
			if (url.includes("/take_sign_in") && calls++ < 2) return Response.json({ type: "rpc.unavailable" }, { status: 503 })
			if (url.includes("/take_sign_in")) return require("node:fs").writeFileSync(process.env.HOME + "/handed", await request.text()), Response.json({})
			if (url.includes("/token_place")) return Response.json({ output: { place: "pass://Agents/projectile-committing-agents/token" } })
			if (url.includes("/version") && require("node:fs").existsSync(process.env.HOME + "/slow")) await Bun.sleep(3000)
			if (/take_github_token|expect_token|version/.test(url)) return Response.json({})
			const found = answer(new URL(url).pathname)
			return found ? Response.json({ data: found }) : new Response("busy", { status: 503 })
		} })`)

test("a team without a window stays while its server can't say whether agents work, and tells the user after a while", async () => {
	silentServer()
	const team = start("--desktop", { PROJECTILE_COMMITTING_SILENT_MS: "3000" })
	await until("the window", () => windows().length === 1)
	writeFileSync(join(home, "close"), "")
	await Bun.sleep(2000)
	expect(team.exitCode).toBeNull()
	expect(written("notices")).toBe("")
	await until("the notice", () => written("notices") !== "")
	await Bun.sleep(4000)
	expect(team.exitCode).toBeNull()
	expect(written("notices").match(/doesn't answer/g)).toHaveLength(1)
	expect(written("notices")).not.toContain("keeps working")
	writeFileSync(join(home, "knows"), "")
	expect(await team.exited).toBe(0)
	expect(written("problems")).toBe("")
})

test("the agents' token is handed over again while the plugin still starts", async () => {
	silentServer()
	program("pass-cli", `case "$*" in *command-center-github*) echo ghp_test;; "agent list"*) echo "- lamps";; *) echo pst_agents::KEY;; esac`)
	start("--desktop")
	await until("the window", () => windows().length === 1)
	await until("the token", () => written("handed") !== "")
	expect(JSON.parse(written("handed"))).toEqual({ input: { token: "pst_agents::KEY", team: true, agents: "- lamps\n" } })
	expect(written("problems")).toBe("")
})

test("a team whose input has ended opens its window and runs until that closes, also when the server is slow to say which tokens it has", async () => {
	silentServer()
	writeFileSync(join(home, "slow"), "")
	const team = start()
	;(team.stdin as Bun.FileSink).end()
	await until("the window", () => windows().length === 1)
	await Bun.sleep(1500)
	expect(team.exitCode).toBeNull()
	expect(commandOf(String(pids()[0]))).not.toBe("")
	writeFileSync(join(home, "close"), "")
	expect(await team.exited).toBe(0)
	expect(written("problems")).toBe("")
})

test("in a terminal, the team stays when it can't be read what its conversations cost", async () => {
	silentServer()
	const team = start()
	const input = team.stdin as Bun.FileSink
	await until("the window", () => windows().length === 1)
	writeFileSync(join(home, "close"), "")
	await Bun.sleep(1500)
	expect(team.exitCode).toBeNull()
	input.write("\n")
	input.flush()
	await until("the window again", () => windows().length === 2)
	input.end()
	expect(await team.exited).toBe(0)
})

test("a message that nothing can show ends neither the windows nor the team", async () => {
	window(MANY)
	const team = await open(1)
	rmSync(join(home, "bin/projectile-committing"))
	rmSync(join(home, "bin/notify-send"))
	expect(await send(join(home, ".local/share/projectile-committing/control.sock"), { kind: "open", fresh: true })).toBe(true)
	await Bun.sleep(1500)
	expect(team.exitCode).toBeNull()
	expect(commandOf(pidOf(0))).not.toBe("")
	expect(await serverRuns()).toBe(true)
})

test("the logs of open windows stay also when the home folder is reached through a link", async () => {
	window(MANY)
	const link = `${home}-link`
	symlinkSync(home, link)
	try {
		await open(1, { HOME: link })
		for (let at = 2; at <= 6; at++) {
			await start("--desktop", { HOME: link }).exited
			await until(`window ${at}`, () => windows().length === at)
		}
		expect(readdirSync(join(home, ".local/share/projectile-committing/logs"))).toHaveLength(6)
	} finally {
		rmSync(link)
	}
})

test("a server that doesn't end when it is asked to is made to", async () => {
	standIn(`process.on("SIGTERM", () => {}); require("node:net").createServer(() => require("node:fs").writeFileSync("asked", "")).listen(${port}, "127.0.0.1")`)
	const team = start("--desktop")
	await until("the first question", () => existsSync(join(project(), "asked")))
	expect(await start("stop").exited).toBe(0)
	expect(await Promise.race([team.exited, Bun.sleep(12_000)])).toBe(0)
	expect(running(`listen(${port}`)).toEqual([])
}, 30_000)

test("the team starts without the tracker, and finds it when it comes", async () => {
	program("projectile-committing-delivery", `while [ ! -e "$HOME/later" ]; do sleep 0.05; done; exec ${process.execPath} "$HOME/delivery.ts"`)
	start("--desktop", { PROJECTILE_COMMITTING_TRACKER_MS: "500" })
	await until("the window", () => windows().length === 1)
	expect(written("problems")).toBe("")
	await ask("session", { agent: "builder", location: { directory: project() } })
	const servers = async () => (await ask(`mcp?${new URLSearchParams({ "location[directory]": project() })}`)) as { name: string }[]
	expect(await servers()).toEqual([])
	writeFileSync(join(home, "later"), "")
	await until("a call from OpenCode", () => written("calls").includes("/mcp Bearer agents-token"))
	expect((await servers()).map(({ name }) => name)).toEqual(["tracker"])
})

test("stop closes the window and the server", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	expect(await start("stop").exited).toBe(0)
	expect(await team.exited).toBe(0)
	expect(await serverRuns()).toBe(false)
	expect(written("problems")).toBe("")
	expect(await start("stop").exited).toBe(1)
})

const heard = () => written("heard").split("\n").filter(Boolean)
const saidBy = (child: Bun.Subprocess) => new Response(child.stdout as ReadableStream).text()
const asksFirst = () => writeFileSync(join(home, "asks-first"), "")

test("a stop asks each window to close, and waits for the user as long as they need", async () => {
	asksFirst()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("--desktop", "--new").exited
	await until("the second window", () => windows().length === 2)
	const stop = start("stop")
	expect([await saidBy(stop), await stop.exited]).toEqual(["A window asks before it closes. `bun start stop` again stops the team at once.\n", 0])
	const [first, second] = pids()
	expect(heard().sort()).toEqual([`close ${first}`, `close ${second}`].sort())
	// Only one of them asks about what runs in terminals.
	expect([await ends(second!), await ends(first!)]).toEqual(["yes\n", "no\n"])
	await until("the notice", () => written("notices").includes("waits for your answer"))
	writeFileSync(join(home, `closes-${second}`), "")
	await until("that window's end", () => commandOf(String(second)) === "")
	expect([team.exitCode, await serverRuns()]).toEqual([null, true])
	writeFileSync(join(home, `closes-${first}`), "")
	expect(await team.exited).toBe(0)
	expect([await serverRuns(), written("problems")]).toEqual([false, ""])
})

test("a window that the user keeps open calls the stop off, and the next stop asks again", async () => {
	asksFirst()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("stop").exited
	// Somebody else can't do that.
	await says({ kind: "stays", window: 1 })
	expect(await says({ kind: "stops" })).toBe("yes\n")
	await says({ kind: "stays", window: pids()[0]! })
	expect(await says({ kind: "stops" })).toBe("no\n")
	await start("stop").exited
	expect([heard().length, team.exitCode, await serverRuns()]).toEqual([2, null, true])
	// Whoever opens a window wants the team too.
	await start("--desktop").exited
	await until("the second window", () => windows().length === 2)
	expect(await says({ kind: "stops" })).toBe("no\n")
	await start("stop").exited
	await start("stop").exited
	expect(await team.exited).toBe(0)
})

test("the second stop ends the windows at once", async () => {
	asksFirst()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("stop").exited
	const asked = Date.now()
	await stopFromMenu(0)
	expect(await team.exited).toBe(0)
	expect(Date.now() - asked).toBeLessThan(5000)
	expect([commandOf(String(pids()[0])), questions(), written("problems")]).toEqual(["", [], ""])
})

test("Ctrl+C asks the windows too, and all goes on meanwhile; the second one stops at once", async () => {
	asksFirst()
	const team = start({ HEARD: "1" })
	const said = saidBy(team)
	await until("the window", () => windows().length === 1)
	// A terminal sends it to every program that it started.
	process.kill(-team.pid, "SIGINT")
	await until("the question", () => heard().length === 1)
	await Bun.sleep(2000)
	expect([team.exitCode, await serverRuns(), commandOf(String(pids()[0])) !== ""]).toEqual([null, true, true])
	process.kill(-team.pid, "SIGINT")
	expect(await team.exited).toBe(0)
	expect(await said).toContain("A window asks before it closes. Ctrl+C again stops the team at once.\n")
	expect([await serverRuns(), commandOf(String(pids()[0])), written("problems")]).toEqual([false, "", ""])
})

test("before the app starts anew for one window, the others are asked", async () => {
	asksFirst()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("--desktop").exited
	await until("the second window", () => windows().length === 2)
	const [first, second] = pids()
	writeFileSync(join(home, `restarts-${first}`), "")
	await until("the question", () => heard().length === 1)
	expect(heard()).toEqual([`close ${second}`])
	// That one asked about the terminals.
	expect(await ends(second!)).toBe("no\n")
	await says({ kind: "stays", window: second! })
	await Bun.sleep(500)
	expect([team.exitCode, await serverRuns(), windows().length]).toEqual([null, true, 2])
})

test("a team that the user stops doesn't come back because a window wanted to start anew", async () => {
	asksFirst()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("stop").exited
	writeFileSync(join(home, `restarts-${pids()[0]}`), "")
	// There is no installed app here, so a new start would fail.
	expect([await team.exited, written("problems")]).toEqual([0, ""])
})

test("a window that wants the app to start anew hears when another one stays open", async () => {
	asksFirst()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await start("--desktop").exited
	await until("the second window", () => windows().length === 2)
	const [first, second] = pids()
	await says({ kind: "restart", window: first! })
	await until("the question", () => heard().length === 2)
	expect(heard().sort()).toEqual([`close ${first}`, `close ${second}`].sort())
	expect([await ends(first!), await ends(second!)]).toEqual(["no\n", "no\n"])
	await says({ kind: "stays", window: second! })
	await until("what comes of it", () => heard().length === 3)
	expect([heard()[2], team.exitCode, await serverRuns()]).toEqual([`goes on ${first}`, null, true])
	// A stop isn't a restart afterwards.
	await start("stop").exited
	for (const pid of [first, second]) writeFileSync(join(home, `closes-${pid}`), "")
	expect(await team.exited).toBe(0)
	expect(windows()).toHaveLength(2)
})

/** Starts a terminal in a conversation that nothing was sent in yet. Without `line`, a shell waits in it. */
const terminal = (line?: string, shell = ["sh", "-c"]) =>
	ask("experimental/session/ses_d3f000000ffe265J40Jfe9sSnG/terminal", {
		title: "T",
		cwd: project(),
		args: line === undefined ? [] : [shell[1], `${line}\nexec ${shell[0]}`],
		...(line === undefined ? {} : { command: shell[0] }),
		env: {},
	})
const questions = () => written("questions").split("\n").filter(Boolean)
/** "Stop the team" in the icon's menu. `code`: how the window with the question ends. */
async function stopFromMenu(code: number) {
	writeFileSync(join(home, "answer"), String(code))
	expect(await start("--desktop", "stop").exited).toBe(0)
}

test("the menu stops a team at once when nothing is at work", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await terminal()
	// In the background of a shell that somebody types in.
	await terminal("(sleep 60 & )", ["bash", "-ic"])
	await Bun.sleep(300)
	await stopFromMenu(0)
	expect(await team.exited).toBe(0)
	expect(questions()).toEqual([])
})

test("the menu asks before it cuts something off, and does what the user says", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await build()
	await terminal("sleep 61")
	await Bun.sleep(300)
	await stopFromMenu(0)
	await until("the question", () => questions().length === 2)
	expect(questions()[0]).toMatch(/^A command that an agent left running, in #./)
	expect(questions()[1]).toBe("sleep 61, in a terminal")
	await Bun.sleep(1000)
	expect(team.exitCode).toBeNull()
	await stopFromMenu(10)
	expect(await team.exited).toBe(0)
	expect(questions()).toHaveLength(4)
	expect(await serverRuns()).toBe(false)
})

test("the question names each program in a terminal, also in the place of a shell", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	const secret = "--password hunter2"
	// In front of a shell, in the shell's place, from the start, and a script of a shell.
	await terminal(`bun -e "await Bun.sleep(60000)" ${secret}`)
	await terminal(`exec bun -e "await Bun.sleep(60000)" ${secret}`)
	await ask("experimental/session/ses_d3f000000ffe265J40Jfe9sSnG/terminal", { title: "T", cwd: project(), command: "sleep", args: ["63"], env: {} })
	await terminal(`exec bash -c "read secret; true"`)
	const tools = join(project(), "my tools")
	mkdirSync(tools)
	copyFileSync(Bun.which("sleep")!, join(tools, "sleep"))
	await terminal(`exec "${tools}/sleep" 64`)
	// A shell that waits, although a word follows one of its options.
	await terminal("exec bash --rcfile /dev/null -i")
	await Bun.sleep(700)
	await stopFromMenu(10)
	expect(await team.exited).toBe(0)
	expect(questions().sort()).toEqual(["bash, in a terminal", "bun, in a terminal", "bun, in a terminal", "sleep 63, in a terminal", "sleep 64, in a terminal"])
})

test("what runs in a terminal ends with the team, also when it ignores that it is asked to, and what is in the background stays", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	const deaf = (name: string) => `bash -c 'trap "" HUP TERM; echo $$ > $HOME/${name}; while :; do sleep 0.1; done'`
	await terminal(deaf("front"))
	await terminal(`nohup ${deaf("behind")} >/dev/null 2>&1 &`, ["bash", "-ic"])
	await until("both", () => written("front") !== "" && written("behind") !== "")
	await start("stop").exited
	expect(await team.exited).toBe(0)
	const behind = Number(written("behind"))
	expect([commandOf(written("front").trim()), commandOf(String(behind)) !== ""]).toEqual(["", true])
	process.kill(behind, "SIGKILL")
})

test("of a command only the program and a plain word right after it are shown", () => {
	const shows = (...words: string[]) => shown({ words, file: "started" })
	expect(shows("bun", "run", "dev", "--password", "hunter2")).toBe("bun run")
	expect(shows("/usr/bin/python3", "/home/me/scripts/wait.py", "--password=hunter2")).toBe("python3 wait.py")
	expect(shows("mysql", "--password", "hunter2")).toBe("mysql")
	expect(shows("mysql", "--password=hunter2", "lamps")).toBe("mysql")
	for (const word of ["https://me:hunter2@example.org", "me:hunter2", "me@example.org", "PASSWORD=hunter2", "two words", "", "/", "a".repeat(41)]) expect(shows("curl", word)).toBe("curl")
	// A program can change what stands there.
	expect(shows("server: me hunter2")).toBe("server:")
	expect(shows("")).toBe("A program")
})

test("a space belongs to the name of a program only when its file or the path to it has one", () => {
	const shows = (word: string, file: string) => shown({ words: [word, "604"], file })
	expect(shows("/home/me/my tools/sleeper", "sleeper")).toBe("sleeper 604")
	expect(shows("/home/me/my tools/night watch", "night watch")).toBe("night watch 604")
	// The system cuts the name after 15 bytes.
	expect(shows("/home/me/my tools/keeper-of-the-light", "keeper-of-the-l")).toBe("keeper-of-the-light 604")
	expect(shows("keeper-of-the-light hunter2", "keeper-of-the-l")).toBe("keeper-of-the-light 604")
	expect(shows("keeper hunter2", "keeper")).toBe("keeper 604")
})

test("a shell waits when it got nothing but options, also ones that take a value", () => {
	const idle = (line: string) => waits({ words: line.split(" "), file: "bash" })
	for (const line of ["bash", "-bash", "bash -l", "bash --rcfile /tmp/rc -i", "bash -i --init-file /tmp/rc", "bash -o vi +O extglob", "zsh -fo vi", "fish --init-command true"]) expect([line, idle(line)]).toEqual([line, true])
	for (const line of ["bash deploy.sh", "bash --rcfile /tmp/rc deploy.sh", "bash -c read", "bash -o pipefail -c read", "bash -eo pipefail deploy.sh", "bash -i deploy.sh", "vim -o"]) expect([line, idle(line)]).toEqual([line, false])
})

test("a team whose question can't be asked stops the second time", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	await terminal("sleep 62")
	await Bun.sleep(300)
	await stopFromMenu(1)
	await until("the notice", () => written("notices").includes("again within a minute"))
	expect(team.exitCode).toBeNull()
	await stopFromMenu(1)
	expect(await team.exited).toBe(0)
	expect(questions()).toHaveLength(1)
})

test("the menu asks too when the server doesn't say what is at work", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	const server = Number(Bun.spawnSync(["pgrep", "-f", `opencode serve .*--port ${port}`]).stdout.toString().split("\n")[0])
	process.kill(server, "SIGSTOP")
	try {
		await stopFromMenu(10)
		await until("the question", () => questions().length === 1)
		expect(questions()[0]).toStartWith("Something may be at work")
	} finally {
		process.kill(server, "SIGCONT")
	}
	expect(await team.exited).toBe(0)
})

test("a stop during the start ends what the start is doing", async () => {
	rmSync(project(), { recursive: true })
	program("git", `[ "$1" = clone ] || exec ${Bun.which("git")} "$@"\n for folder; do :; done; mkdir "$folder"; sleep 60 & echo $! > "$HOME/clone"; wait`)
	const team = start("--desktop")
	await until("the clone", () => written("clone") !== "")
	expect(await start("stop").exited).toBe(0)
	expect(await team.exited).toBe(0)
	expect(commandOf(written("clone").trim())).toBe("")
	// Half a clone isn't taken for the team's working copy.
	expect(existsSync(project())).toBe(false)
	expect(written("problems")).toBe("")
})

test("a port that another program has is said in words, whatever that one answers", async () => {
	const silent = createServer()
	const deaf = createServer((connection) => connection.destroy())
	for (const other of [silent, deaf]) {
		await new Promise<void>((ready) => other.listen(port, "127.0.0.1", ready))
		const team = start("--desktop")
		expect(await Promise.race([team.exited, Bun.sleep(10_000)])).toBe(1)
		expect(written("problems")).toContain(`Something already runs on http://127.0.0.1:${port}.`)
		rmSync(join(home, "problems"))
		await new Promise((done) => other.close(done))
	}
	// Somebody takes it between the look and the start.
	standIn(`console.error("Error: Failed to start server. Is port ${port} in use?"); process.exit(1)`)
	expect(await Promise.race([start("--desktop").exited, Bun.sleep(10_000)])).toBe(1)
	expect(written("problems")).toContain(`Something already runs on http://127.0.0.1:${port}.`)
}, 40_000)

test("a stop while the port of another program is waited for is through at once", async () => {
	const other = createServer()
	await new Promise<void>((ready) => other.listen(port, "127.0.0.1", ready))
	const team = start("--desktop")
	await Bun.sleep(1500)
	expect(team.exitCode).toBeNull()
	const asked = Date.now()
	expect(await start("stop").exited).toBe(0)
	expect(await team.exited).toBe(0)
	expect(Date.now() - asked).toBeLessThan(2000)
	expect(written("problems")).toBe("")
	await new Promise((done) => other.close(done))
})

test("a stop during the start doesn't wait for a server that never answers", async () => {
	standIn(`require("node:net").createServer(() => require("node:fs").writeFileSync("asked", "")).listen(${port}, "127.0.0.1")`)
	const team = start("--desktop")
	await until("the first question", () => existsSync(join(project(), "asked")))
	expect(await start("stop").exited).toBe(0)
	expect(await Promise.race([team.exited, Bun.sleep(3000)])).toBe(0)
	expect(written("problems")).toBe("")
})

test("signing out of the desktop ends the server without a message or a question", async () => {
	writeFileSync(join(home, "asks-first"), "")
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	const asked = Date.now()
	process.kill(-team.pid, "SIGTERM")
	expect(await team.exited).toBe(0)
	expect([Date.now() - asked < 5000, heard()]).toEqual([true, []])
	expect(await serverRuns()).toBe(false)
	expect(written("problems")).toBe("")
})

/** Connects a provider in a terminal where somebody types `answer`. */
async function connect(answer: string) {
	const child = start("connect")
	const input = child.stdin as Bun.FileSink
	input.write(`${answer}\n`)
	input.end()
	const said = await new Response(child.stdout as ReadableStream).text()
	return { said, code: await child.exited }
}

test("connecting a provider stops the team only when the user says so, and names work that this cuts off", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	expect((await connect("n")).said).toContain("The team runs, and has to stop for this. Its windows close. Stop it?")
	await build()
	const { said, code } = await connect("no")
	expect(said).toContain("Agents are at work, and what they do right now is cut off.")
	expect(code).toBe(0)
	expect(team.exitCode).toBeNull()
	expect(await serverRuns()).toBe(true)

	const connected = await connect("y")
	expect(await team.exited).toBe(0)
	// OpenCode's own command comes next. It wants a terminal, which there is none of here.
	expect(connected.said).toContain("Pass an integration ID or name when running without an interactive terminal")
	expect(connected.said).toContain("The team is stopped. Open Projectile Committing again.")
	expect(await serverRuns()).toBe(false)
	expect((await connect("")).said).not.toContain("The team runs")
})

test("connecting a provider says when it can't be read whether agents are at work", async () => {
	silentServer()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	expect((await connect("n")).said).toContain("It can't be read whether agents are at work.")
	expect(team.exitCode).toBeNull()
})

test("who keeps a window open doesn't connect a provider, and the team goes on", async () => {
	asksFirst()
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	const connects = connect("y")
	await until("the question", () => heard().length === 1)
	await Bun.sleep(2000)
	await says({ kind: "stays", window: pids()[0]! })
	const { said, code } = await connects
	expect(said).toContain("A window of the app asks before it closes. Answer there.\n")
	expect([code, team.exitCode, await serverRuns()]).toEqual([1, null, true])
})

test("whoever stopped the team to connect a provider hears that it's stopped, also when the start fails", async () => {
	const team = start("--desktop")
	await until("the window", () => windows().length === 1)
	program("git", "exit 3")
	const { said, code } = await connect("y")
	expect(await team.exited).toBe(0)
	expect(said).toContain("The team is stopped. Open Projectile Committing again.")
	expect(code).toBe(1)
})

test("in a terminal: the team outlives its window, Enter opens it again, and the end of the input stops it", async () => {
	const team = start()
	const input = team.stdin as Bun.FileSink
	await until("the window", () => windows().length === 1)
	expect(await ends(pids()[0]!)).toBe("no\n")
	writeFileSync(join(home, "close"), "")
	await Bun.sleep(3000)
	expect(await serverRuns()).toBe(true)
	input.write("\n")
	input.flush()
	await until("the window again", () => windows().length === 2)
	input.end()
	expect(await team.exited).toBe(0)
	expect(await serverRuns()).toBe(false)
})

/** A version of the app as the installer leaves it, whose windows write down its name. `does` is what each does then. */
function version(name: string, where: "app" | "next", does = "") {
	const { [where]: folder, app } = places(join(home, ".local/share/projectile-committing"))
	layOut(folder, app, name, `	if [ "$1" = --problem ]; then printf '%s\n' "$2" >> "$HOME/problems"; exit; fi
	if [ "$1" = --starting ]; then cat >> "$HOME/starting"; exit 14; fi
	if [ "$1" = --setup ]; then echo x >> "$HOME/setups"; . "$HOME/set-up"; fi
	echo "${name} $(printf %s "$PROJECTILE_COMMITTING_SAYS" | tr '\\n' ' ')" >> "$HOME/versions"
	echo $PPID > "$HOME/team-of-${name}"
	${does}
	${HEARS}
	while [ ! -e "$HOME/close-${name}" ]; do [ ! -e "$HOME/closes-$$" ] || exit 0; sleep 0.05; done
	exit "$(cat "$HOME/close-${name}")"`)
}

const versions = () => written("versions").split("\n").filter(Boolean)
const kept = () => places(join(home, ".local/share/projectile-committing"))
const commitOf = (folder: string) => (existsSync(folder) ? JSON.parse(readFileSync(join(folder, "built.json"), "utf8")).commit : undefined)

/** Starts the app from its menu entry, and has the test end whatever it leads to. */
function openApp(extra: Record<string, string> = {}) {
	rmSync(join(home, "bin/projectile-committing"), { force: true })
	const { PATH: _, ...env } = process.env
	const child = Bun.spawn([join(kept().app, "projectile-committing")], {
		env: { ...env, PATH: `${join(home, "bin")}:${OTHERS}`, HOME: home, XDG_DATA_HOME: undefined, PROJECTILE_COMMITTING_PORT: String(port), PROJECTILE_COMMITTING_QUIET_MS: "500", ...serverWith({}), BUN_OPTIONS: `--preload=${GIVES}`, ...extra },
		stdio: ["ignore", "ignore", "inherit"],
	})
	started.push(child)
	return child
}

/** Closes the windows of `name`, and waits until its team has ended. */
async function close(name: string, code = 0) {
	const team = Number(written(`team-of-${name}`))
	writeFileSync(join(home, `close-${name}`), String(code))
	await until(`the team of ${name} to end`, () => commandOf(String(team)) === "")
}

test("a new version that waits takes the place of the app when a window asks for the restart, and the one before stays", async () => {
	version("one", "app")
	const app = openApp()
	await until("the window", () => versions().length === 1)
	version("two", "next")
	await Bun.sleep(300)
	// Nothing happens by itself.
	expect([commitOf(kept().app), commitOf(kept().next)]).toEqual(["one", "two"])
	writeFileSync(join(home, "close-one"), "12")
	await until("the new version", () => versions().length === 2)
	expect(versions()).toEqual(["one ", "two "])
	expect(await app.exited).toBe(0)
	expect([commitOf(kept().app), commitOf(kept().old), commitOf(kept().next)]).toEqual(["two", "one", undefined])
	expect([kept().first, kept().returned].filter((path) => existsSync(path))).toEqual([])
	// The version before leaves as soon as the new one runs, and that one brings its entry into the menu right after.
	const entry = join(home, ".local/share/applications/app.desktop")
	await until("the entry of the menu", () => existsSync(entry) && readFileSync(entry, "utf8").includes("Icon=two"))
	await close("two")
	expect(written("problems")).toBe("")
})

test("a new version that waits comes with the next start too, and a restart without one opens the same", async () => {
	version("one", "app")
	version("two", "next")
	openApp()
	await until("the new version", () => versions().length === 1)
	await until("its start to be over", () => !existsSync(kept().first))
	writeFileSync(join(home, "close-two"), "12")
	await until("the window again", () => versions().length === 2)
	expect(versions()).toEqual(["two ", "two "])
	await close("two")
})

test("a new version that doesn't start makes way for the one before, with the databases as that one knows them", async () => {
	version("one", "app")
	const tracker = join(home, ".local/share/projectile-committing/tracker.sqlite")
	const layout = (...sql: string[]) => {
		const database = new Database(tracker)
		for (const each of sql) database.run(each)
		const found = database.query("SELECT version FROM schema_migrations").all().map((row) => (row as { version: number }).version)
		database.close()
		return found
	}
	layout("CREATE TABLE schema_migrations(version INTEGER)", "INSERT INTO schema_migrations VALUES (1)")
	version("two", "next", `${process.execPath} -e 'new (require("bun:sqlite").Database)(process.env.HOME + "/.local/share/projectile-committing/tracker.sqlite").run("INSERT INTO schema_migrations VALUES (2)")'; echo "no graphics" >&2; exit 101`)
	openApp()
	await until("the version before", () => versions().length === 2)
	expect(versions()[0]).toBe("two ")
	expect(versions()[1]).toStartWith("one The new version of the app didn't start, so the one before is back")
	expect(versions()[1]).toEndWith("no graphics Its window stopped with an error.")
	expect([commitOf(kept().app), commitOf(kept().old), commitOf(kept().next)]).toEqual(["one", undefined, undefined])
	expect(JSON.parse(readFileSync(kept().returned, "utf8"))).toMatchObject({ commit: "two", restored: true, said: true })
	expect(versions()[1]).toContain("what agents did in between is gone from their conversations")
	expect(layout()).toEqual([1])
	expect(existsSync(join(kept().aside, "tracker.sqlite"))).toBe(true)
	await close("one")
	// It is said once.
	rmSync(join(home, "close-one"))
	openApp()
	await until("the next start", () => versions().length === 3)
	expect(versions()[2]).toBe("one ")
	await close("one")
})

test("a first start may take long while the new version works", async () => {
	version("one", "app")
	version("two", "next")
	// OpenCode brings its data along before it answers.
	rmSync(join(kept().next, "team/node_modules"))
	const opencode = join(kept().next, "team/node_modules/@opencode/cli-linux-x64/bin/opencode")
	mkdirSync(dirname(opencode), { recursive: true })
	writeFileSync(opencode, `#!/bin/sh\nsleep 5\nexec ${join(import.meta.dir, "node_modules/@opencode/cli-linux-x64/bin/opencode")} "$@"\n`)
	chmodSync(opencode, 0o755)
	openApp({ PROJECTILE_COMMITTING_FIRST_MS: "2500" })
	await until("the new version", () => versions().length === 1)
	expect(versions()).toEqual(["two "])
	await close("two")
})

test("a new version that hangs in its first start makes way too", async () => {
	version("one", "app")
	version("two", "next")
	writeFileSync(join(kept().next, "team/start.ts"), "await Bun.sleep(60_000)")
	openApp({ PROJECTILE_COMMITTING_FIRST_MS: "500" })
	await until("the version before", () => versions().length === 1)
	expect(versions()[0]).toStartWith("one The new version of the app didn't start")
	await close("one")
})

test("a first start that nobody saw the end of is made again, and watched", async () => {
	for (const [bad, last] of [[true, "one"], [false, "two"]] as const) {
		for (const folder of Object.values(kept())) rmSync(folder, { recursive: true, force: true })
		for (const file of ["versions", "close-one", "close-two"]) rmSync(join(home, file), { force: true })
		version("one", "app")
		version("two", "next")
		// As a power cut leaves it.
		renameSync(kept().app, kept().old)
		renameSync(kept().next, kept().app)
		writeFileSync(kept().first, JSON.stringify({ commit: "two", folder: statSync(kept().app).ino }))
		if (bad) writeFileSync(join(kept().app, "team/start.ts"), "a mistake (")
		openApp()
		await until("a window", () => versions().length === 1)
		expect(versions()[0]).toStartWith(`${last} `)
		await until("the start to be over", () => !existsSync(kept().first))
		expect(commitOf(kept().app)).toBe(last)
		await close(last)
	}
})

test("without room for a copy of the databases nothing changes, and the window says why", async () => {
	version("one", "app")
	version("two", "next")
	// Copying a folder fails, as a full disk does.
	mkdirSync(join(home, ".local/share/projectile-committing/tracker.sqlite"))
	openApp()
	await until("the window", () => versions().length === 1)
	expect(versions()[0]).toStartWith("one The new version wasn't put in place, because what you have can't be copied first")
	expect([commitOf(kept().app), commitOf(kept().next)]).toEqual(["one", "two"])
	await close("one")
})

test("a window that sets something up doesn't make a new version count as started", async () => {
	version("one", "app")
	version("two", "next", "exit 101")
	// Something is missing that the new version needs, and it takes the user longer than a window has to stay.
	const git = readFileSync(join(home, ".gitconfig"), "utf8")
	rmSync(join(home, ".gitconfig"))
	writeFileSync(join(home, "git"), git)
	writeFileSync(join(home, "set-up"), 'sleep 4; cp "$HOME/git" "$HOME/.gitconfig"; exit 11')
	openApp()
	await until("the version before", () => versions().some((line) => line.startsWith("one ")))
	expect(written("setups")).toBe("x\n")
	expect(commitOf(kept().app)).toBe("one")
	await close("one")
})

test("a new version that is closed while something is still missing has its first start the next time", async () => {
	version("one", "app")
	version("two", "next")
	const git = readFileSync(join(home, ".gitconfig"), "utf8")
	rmSync(join(home, ".gitconfig"))
	writeFileSync(join(home, "set-up"), "exit 0")
	expect(await openApp().exited).toBe(0)
	expect([commitOf(kept().app), commitOf(kept().old), existsSync(kept().first)]).toEqual(["two", "one", true])
	writeFileSync(join(home, ".gitconfig"), git)
	openApp()
	await until("the start to be over", () => !existsSync(kept().first))
	expect(versions()).toEqual(["two "])
	await close("two")
})

test("a change of places that was cut off after any step goes on at the next start", async () => {
	for (const cut of ["there", "back"] as const) {
		for (const folder of Object.values(kept())) rmSync(folder, { recursive: true, force: true })
		for (const file of ["versions", "close-one", "close-two"]) rmSync(join(home, file), { force: true })
		version("one", "app")
		version("two", "next")
		const folder = statSync(kept().next).ino
		exchange(kept().app, kept().next)
		expect([commitOf(kept().app), statSync(kept().app).ino]).toEqual(["two", folder])
		writeFileSync(kept().first, JSON.stringify({ commit: "two", folder }))
		if (cut === "back") {
			// It hadn't started, and the version before was in its place again.
			renameSync(kept().next, kept().old)
			exchange(kept().old, kept().app)
		}
		openApp()
		await until("a window", () => versions().length === 1)
		await until("the start to be over", () => !existsSync(kept().first))
		const [last, before] = cut === "back" ? ["one", undefined] : ["two", "one"]
		expect([cut, versions(), commitOf(kept().app), commitOf(kept().old), commitOf(kept().next)]).toEqual([cut, [`${last} `], last, before, undefined])
		await close(last!)
	}
})

test("a note that a power cut left half written keeps nobody from starting", async () => {
	for (const half of ["", '{"commit":"tw']) {
		for (const folder of Object.values(kept())) rmSync(folder, { recursive: true, force: true })
		for (const file of ["versions", "close-two", "problems"]) rmSync(join(home, file), { force: true })
		version("one", "app")
		version("two", "next")
		writeFileSync(kept().first, half)
		writeFileSync(kept().returned, half)
		openApp()
		await until("a window or a problem", () => versions().length === 1 || written("problems") !== "")
		expect([half, written("problems"), versions()]).toEqual([half, "", ["two "]])
		await until("the start to be over", () => !existsSync(kept().first))
		expect([commitOf(kept().app), commitOf(kept().old)]).toEqual(["two", "one"])
		await close("two")
		// The one about a version that came back, when no other waits.
		writeFileSync(kept().returned, half)
		for (const file of ["versions", "close-two"]) rmSync(join(home, file), { force: true })
		openApp()
		await until("the window again", () => versions().length === 1 || written("problems") !== "")
		expect([written("problems"), versions()]).toEqual(["", ["two "]])
		await close("two")
	}
})

test("whoever changes the rules and ends the server at once gets none that reads them", async () => {
	version("one", "app")
	openApp()
	await until("the window", () => versions().length === 1)
	const server = Number(running("opencode", `--port\0${port}\0`)[0])
	appendFileSync(join(kept().app, "team/config/opencode.json"), " ")
	process.kill(server, "SIGKILL")
	await until("the reason", () => written("problems") !== "")
	expect(written("problems")).toContain("team/config/opencode.json changed or went away while it ran")
	await Bun.sleep(2000)
	expect(running("opencode", `--port\0${port}\0`)).toEqual([])
	expect(readFileSync(join(home, ".local/share/projectile-committing/server.log"), "utf8").match(/listening/g)?.length).toBe(1)
})

test("when the rules of the agents go away under a team, its server is gone before it can do without them", async () => {
	version("one", "app")
	openApp()
	await until("the window", () => versions().length === 1)
	const server = running("opencode", `--port\0${port}\0`)[0]!
	renameSync(join(kept().app, "team/config"), join(home, "taken"))
	const since = Date.now()
	await until("the end of the server", () => commandOf(String(server)) === "")
	expect(Date.now() - since).toBeLessThan(1000)
	await until("the reason", () => written("problems") !== "")
	expect(written("problems")).toContain("team/config changed or went away while it ran")
	expect(await serverRuns()).toBe(false)
})

test("without OpenCode the start says what to do", async () => {
	standIn("")
	rmSync(join(home, "team/node_modules"), { recursive: true })
	expect(await start("--desktop").exited).toBe(1)
	expect(written("problems")).toContain("OpenCode isn't installed here. Run `bun install` in this folder first.")
})
