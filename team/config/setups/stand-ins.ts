// A real OpenCode server with this plugin, a stand-in for the model, for the tracker and for every known tool. Nothing it
// does leaves its temporary home.

import { createHmac } from "node:crypto"
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Rule as Answers, standIn, type Turn } from "../../../dev/model.ts"
import { inFront, started } from "../../front/front.ts"
import { mustRun, onFreePort } from "../../test-port.ts"
import { marked, TOKEN } from "./ours.ts"
import type { Rule } from "./tracker.ts"

export const SECRET = "lamp-oil-4711-and-more"
export const PASS_TOKEN = "pst_stand-in::KEY"
/** That of the example, `format/tracker/access.json`. */
export const PROOF = "proof-of-the-tracker-in-the-example"
export const PASSWORD = "stand-in-password-of-the-server"
const headers = { authorization: `Basic ${btoa(`opencode:${PASSWORD}`)}`, "content-type": "application/json" }

/** The names of the tracker's tools, out of the examples that the tracker is tested with. */
const examples = join(import.meta.dir, "../../../format/tracker")
const TOOLS = new Set(readdirSync(examples).filter((file) => file.startsWith("tool-")).map((file) => JSON.parse(readFileSync(join(examples, file), "utf8")).request.body.params.name))

/** Each writes down what it was called with. How it behaves is in the files of `$STANDINS`. */
export const PROGRAMS: Record<string, string> = {
	gh: `case "$1 $2" in "--version "*) echo "gh version 2.80.0 (2026-01-01)";; "auth status") [ -e "$STANDINS/gh-in" ] || { echo "You are not logged into any GitHub hosts." >&2; exit 1; };; *) echo "gh did: $*";; esac`,
	cf: `case "$*" in --version) echo 0.9.0;; "auth whoami") echo '{ "authenticated": true }';; *) echo "cf did: $*";; esac`,
	"proton-drive": `case "$*" in version) echo "proton-drive 1.0.2";; *) echo "drive did: $*";; esac`,
	protonvpn: `case "$*" in --version) echo "Proton VPN CLI 1.0.0";; info) echo "Account: 'None'";; *) echo "vpn did: $*";; esac`,
	just: `case "$*" in --version) echo "just 1.48.0";; *--dump*) cat "$PWD/just.json";; *) echo "just did: $*"; [ "$1" != fail ];; esac`,
	direnv: `if [ "$1" = version ]; then echo 2.37.0; exit; fi
if [ "$1" = allow ]; then dirname "$2" >> "$STANDINS/allowed"; exit; fi
[ "$1 $2" = "export json" ] || { echo "direnv did: $*"; exit; }
grep -qxF "$PWD" "$STANDINS/allowed" 2>/dev/null || { echo "direnv: error $PWD/.envrc is blocked. Run \\\`direnv allow\\\` to approve its content" >&2; exit 1; }
sed -n 's/^export \\([A-Z_]*\\)=\\(.*\\)$/"\\1": "\\2",/p' .envrc | tr -d '\\n' | sed 's/^/{/; s/,$/}/'`,
	// With the user's own sign-in it only shows what is in these files, and nothing else may be asked of it.
	"pass-cli": `[ "$1" = --version ] && { echo "pass-cli 2.1.0"; exit; }
# The sign-in of agents is in their folder, or in the one beside it where a new token is tried. Every other one is the user's own.
case "$PROTON_PASS_SESSION_DIR" in
"$HOME/.local/share/projectile-committing/proton-pass" | "$HOME/.local/share/projectile-committing/proton-pass"-try-*) ;;
*)
	echo "$*" >> "$STANDINS/users-own"
	[ -z "$PROTON_PASS_PERSONAL_ACCESS_TOKEN$PROJECTILE_COMMITTING_PASS_TOKEN" ] || { echo "the agents' token came along" >&2; exit 9; }
	case "$*" in
	"item view pass://Agents/projectile-committing-agents/token") cat "$STANDINS/pass-saved" 2>/dev/null || { echo "no such item" >&2; exit 1; };;
	"agent list --output human") cat "$STANDINS/pass-agents" 2>/dev/null;;
	*) echo "this is the user's own sign-in" >&2; exit 9;;
	esac
	exit;;
esac
good=$(cat "$STANDINS/pass-good" 2>/dev/null || echo "${PASS_TOKEN}")
# So that no test finds the token here.
mark=$(echo "$good" | sha256sum)
case "$1 $2" in
"info ") [ "$(cat "$PROTON_PASS_SESSION_DIR/in" 2>/dev/null)" = "$mark" ] && echo "- Personal Access Token: lamps";;
"login ") [ "$PROTON_PASS_PERSONAL_ACCESS_TOKEN" = "$good" ] || { echo "invalid token" >&2; exit 1; }; echo "$mark" > "$PROTON_PASS_SESSION_DIR/in";;
"logout ") rm -f "$PROTON_PASS_SESSION_DIR/in";;
"item view") [ "$(cat "$PROTON_PASS_SESSION_DIR/in" 2>/dev/null)" = "$mark" ] || { echo "not signed in" >&2; exit 1; }; [ -n "$PROTON_PASS_AGENT_REASON" ] || exit 2; [ "$3" = "pass://work/lamp/token" ] || { echo "no such item" >&2; exit 1; }; echo "${SECRET}";;
*) echo "pass did: $*";;
esac`,
}

export class Server {
	readonly #model
	readonly #tracker
	readonly #proved = new Set<number>()
	#process: Bun.Subprocess | undefined
	#url = ""
	#said = 0
	#service = false
	#given: Record<string, string> = {}
	#pass = true
	readonly rules: { id: string; revision: number; kind: "rule"; fields: Rule }[] = []
	/** What the plugin told the user in the timeline. */
	readonly events: { id: string; revision: number; kind: "event"; fields: object }[] = []
	/** The id of each that it wanted to tell, and whether the tracker refuses all of them. */
	readonly said: string[] = []
	refuses = false
	/** The sessions that the tracker was called for. */
	readonly callers = new Set<string>()

	private constructor(
		readonly home: string,
		readonly answers: Answers[],
	) {
		this.#model = standIn({ rules: answers })
		this.#tracker = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: async (request, server) => {
				// It proves itself, and takes a token only on the connection on which it did, once.
				const from = server.requestIP(request)!.port
				const { pathname, searchParams } = new URL(request.url)
				if (pathname === "/v1/health") {
					this.#proved.add(from)
					return Response.json({ proof: createHmac("sha256", PROOF).update(`${server.port}:${searchParams.get("challenge")}`).digest("hex") })
				}
				if (!this.#proved.delete(from)) return new Response("no proof was asked for", { status: 403 })
				return this.#track((await request.json()) as any, request.headers)
			},
		})
	}

	/** As a `service`, it writes down where it is and how to sign in, and `opencode api` finds it. `agents` is a folder with roles. `settings` are added to those of the server, and `given` to its variables, as team/start.ts does it. Without `pass`
	 * the agents' token for Proton Pass isn't in its variables, as at the start of the app. Without the plugin it is OpenCode as it comes. */
	static async start({ settings = {}, plugin = true, agents, service = false, given = {}, pass = true }: { pass?: boolean; given?: Record<string, string>; settings?: object; plugin?: boolean; agents?: string; service?: boolean } = {}) {
		const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-test-")))
		const server = new Server(home, [])
		for (const folder of ["bin", "standins", "config", ".config/projectile-committing", ".local/share/projectile-committing"]) mkdirSync(join(home, folder), { recursive: true })
		for (const [name, script] of Object.entries(PROGRAMS)) {
			writeFileSync(join(home, "bin", name), `#!/bin/bash\necho "${name} $*" >> "$STANDINS/log"\n${script}\n`)
			chmodSync(join(home, "bin", name), 0o755)
		}
		if (agents) cpSync(agents, join(home, "config/agents"), { recursive: true })
		// Like in the team's own folder: beside opencode.json, and not named in it.
		if (plugin) {
			mkdirSync(join(home, "config/plugins"))
			writeFileSync(join(home, "config/plugins/setups.ts"), `export { default } from ${JSON.stringify(join(import.meta.dir, "index.ts"))}\n`)
		}
		server.settings({ mcp: { servers: { lamps: { type: "local", command: ["false"], disabled: true } } }, ...settings })
		writeFileSync(join(home, ".local/share/projectile-committing/tracker.json"), JSON.stringify({ url: `http://127.0.0.1:${server.#tracker.port}`, tokens: { window: "window-token", agents: "agents-token", delivery: "delivery-token" }, proof: PROOF }))
		server.#service = service
		server.#given = given
		server.#pass = pass
		// A service reads its password here, and the command that finds it does too.
		if (service) for (const folder of ["config", ".config/opencode"]) {
			mkdirSync(join(home, folder), { recursive: true })
			writeFileSync(join(home, folder, "service.json"), JSON.stringify({ password: PASSWORD }))
		}
		await server.#serve(plugin)
		return server
	}

	get pid() {
		return this.#process!.pid
	}

	/** What the server was started with, as every program of the user can see it. */
	commandLine() {
		return readFileSync(`/proc/${this.#process!.pid}/cmdline`, "utf8").replaceAll("\0", " ")
	}

	get url() {
		return this.#url
	}

	/** Replaces opencode.json, with `text` when it is no JSON. */
	settings(settings: object | string) {
		writeFileSync(join(this.home, "config/opencode.json"), typeof settings === "string" ? settings : JSON.stringify(settings))
	}

	/** Ends the server as a crash does, does something while it is gone, and starts it again. */
	async restart(meanwhile: () => void = () => {}) {
		this.#process?.kill("SIGKILL")
		await this.#process?.exited
		meanwhile()
		await this.#serve(true)
	}

	#serve(ours: boolean) {
		return onFreePort((port) => this.#serveOn(port, ours))
	}

	async #serveOn(port: number, ours: boolean) {
		this.#url = `http://127.0.0.1:${port}`
		this.#process = Bun.spawn(started([join(import.meta.dir, "../../node_modules/@opencode/cli-linux-x64/bin/opencode"), "serve", ...(this.#service ? ["--service"] : []), "--print-logs", "--port", String(port)]), {
			cwd: this.home,
			env: inFront({
				PATH: `${join(this.home, "bin")}:${process.env.PATH}`,
				HOME: this.home,
				STANDINS: join(this.home, "standins"),
				OPENCODE_CONFIG_DIR: join(this.home, "config"),
				OPENCODE_CONFIG_PROJECT_DISABLE: "1",
				OPENCODE_DISABLE_MODELS_FETCH: "1",
				OPENCODE_DISABLE_FREE_MODELS: "1",
				...marked({ OPENCODE_SERVER_PASSWORD: PASSWORD, ...this.#given }),
				...(this.#pass && { [TOKEN]: PASS_TOKEN }),
				// Not in opencode.json, so that the model is there when a test breaks that file.
				OPENCODE_CONFIG_CONTENT: JSON.stringify({
					update: "disable",
					share: "disabled",
					model: "standin/standin",
					providers: {
						standin: {
							name: "Stand-in",
							package: "@opencode/ai/providers/openai-compatible",
							settings: { baseURL: this.#model.url, apiKey: "none" },
							models: { standin: { name: "Stand-in" } },
						},
					},
				}),
			}),
			stdout: Bun.file(join(this.home, "server.log")),
			stderr: Bun.file(join(this.home, "server-errors.log")),
		})
		const said = (file: string) => readFileSync(join(this.home, file), "utf8")
		await until("the server", async () => {
			mustRun(this.#process!, port, () => said("server-errors.log"))
			const plugins = await this.call("GET", "plugin").catch(() => undefined)
			if (!ours) return plugins?.status === 200
			const plugin = plugins?.data?.find((one: { id: string }) => one.id === "projectile-committing.setups")
			if (plugin?.state.status === "failed") throw new Error(`The plugin doesn't load: ${plugin.state.error}`)
			return plugin?.state.status === "active"
		}, 30_000).catch((problem) => {
			if (this.#process!.exitCode !== null) throw problem
			throw new Error(`${problem.message}. It says:\n${said("server-errors.log").slice(-3000)}\n${said("server.log").slice(-3000)}`)
		})
	}

	async stop() {
		this.#process?.kill()
		await this.#process?.exited
		await this.#model.stop()
		await this.#tracker.stop(true)
		rmSync(this.home, { recursive: true, force: true })
	}

	/** A new folder with a repository in it. */
	project(name: string, files: Record<string, string> = {}) {
		const folder = join(this.home, name)
		mkdirSync(folder)
		for (const [file, text] of Object.entries({ "README.md": `# ${name}\n`, ...files })) writeFileSync(join(folder, file), text)
		const git = (...words: string[]) => Bun.spawnSync(["git", "-c", "user.name=A", "-c", "user.email=a@example.com", ...words], { cwd: folder })
		git("init", "-q")
		git("add", "-A")
		git("commit", "-qm", "Begin")
		return folder
	}

	/** Where the setup stands for everybody to read. */
	get setupFile() {
		return join(this.home, ".config/projectile-committing/setups.json")
	}

	/** Sets it as the window does. */
	async setups(setups: { general?: object; projects?: Record<string, object> }) {
		const before = existsSync(this.setupFile) ? JSON.parse(readFileSync(this.setupFile, "utf8")) : {}
		return this.rpc("take_setups", { before, setups })
	}

	/** The user reads the `.envrc` of a project and allows it in the window. */
	async allow(project: string) {
		const { file, mark } = (await this.look(project)).envrc
		return this.rpc("allow_envrc", { file, mark }, project)
	}

	/** A call of the window, and what it is answered. */
	async rpc(method: string, input: object, directory = this.home) {
		let answer: any
		// The plugin starts for each folder when it's first used.
		await until("the plugin", async () => (answer = await this.call("POST", `rpc/projectile-committing.setups/${method}?location%5Bdirectory%5D=${encodeURIComponent(directory)}`, { input })).type !== "rpc.unavailable")
		const { output, ...rest } = answer
		if (!output) throw new Error(JSON.stringify(rest))
		return output
	}

	standin(file: string, text = "") {
		writeFileSync(join(this.home, "standins", file), text)
	}

	/** What the stand-ins were called with. */
	log() {
		return readFileSync(join(this.home, "standins/log"), "utf8")
	}

	async call(method: string, path: string, body?: unknown): Promise<any> {
		const response = await fetch(`${this.#url}/api/${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) })
		const text = await response.text()
		return text === "" ? { status: response.status } : { status: response.status, ...JSON.parse(text) }
	}

	look(directory: string) {
		return this.rpc("look", {}, directory)
	}

	async session(directory: string, permissions: { action: string; resource: string; effect: string }[] = [{ action: "*", resource: "*", effect: "allow" }], agent?: string): Promise<string> {
		return (await this.call("POST", "session", { location: { directory }, permissions, ...(agent && { agent }) })).data.id
	}

	/** The number of the last thing that was said to each session. */
	readonly #last = new Map<string, number>()
	#next(session: string) {
		this.#last.set(session, ++this.#said)
		return this.#said
	}

	/** Says something, to which the model answers with `turns`. Returns right away. */
	async say(session: string, ...turns: Turn[]) {
		const words = `Message number ${this.#next(session)}.`
		this.answers.push({ said: words, turns: [...turns, { text: `Done with ${this.#last.get(session)}.` }] })
		const { status } = await this.call("POST", `session/${session}/prompt`, { text: words, metadata: { "projectile-committing-by": "user" } })
		if (status !== 200) throw new Error(`The message was answered with ${status}`)
		return words
	}

	/** Wakes a session without a message of the user, and has it run a command. */
	async wake(session: string, command: string) {
		const words = `Woken up, number ${this.#next(session)}.`
		this.answers.push({ said: words, turns: [{ tools: [{ name: "shell", input: { command, description: "Try it" } }] }, { text: `Done with ${this.#last.get(session)}.` }] })
		await this.call("POST", `session/${session}/synthetic`, { text: words })
		return this.outcome(session)
	}

	/** Has the agent run a command. Says how it went: what came back, or that it waits for the user, and why. */
	async shell(session: string, command: string): Promise<{ asked?: string; asks?: boolean; output: string }> {
		await this.say(session, { tools: [{ name: "shell", input: { command, description: "Try it" } }] })
		return this.outcome(session)
	}

	/** How the last tool call went. */
	async outcome(session: string): Promise<{ asked?: string; asks?: boolean; output: string }> {
		let asked: any
		let step: any
		const end = `Done with ${this.#last.get(session)}.`
		await until("the call to end or to ask", async () => {
			asked = (await this.call("GET", `session/${session}/permission`)).data[0]
			const messages = await this.messages(session)
			step = messages.flatMap((message) => message.content ?? []).findLast((part) => part.type === "tool")
			return asked !== undefined || JSON.stringify(messages).includes(end)
		})
		if (!asked) return { output: JSON.stringify(step?.state) }
		await this.call("POST", `session/${session}/permission/${asked.id}/reply`, { decision: "reject", message: "No." })
		await until("the end", async () => JSON.stringify(await this.messages(session)).includes(end))
		return { asks: true, asked: asked.message, output: "" }
	}

	/** The newest messages, the oldest of them first. */
	async messages(session: string): Promise<any[]> {
		return (await this.call("GET", `session/${session}/context`)).data
	}

	/** How often the model was asked with `words` as the last thing that somebody said. */
	asked(words: string) {
		return this.#model.calls.filter(({ messages }) => messages.findLast(({ role }) => role === "user")?.text === words).length
	}

	/** Every call of the model, the oldest first. */
	calls() {
		return this.#model.calls
	}

	/** Whether the model ever read `words` as something that somebody said. */
	read(words: string) {
		return this.#model.calls.some(({ messages }) => messages.some(({ role, text }) => role === "user" && text === words))
	}

	/** Everything the model was told in its last call. */
	seen() {
		return this.#model.calls.at(-1)!.messages.map(({ text }) => text).join("\n")
	}

	/** The files under the home that hold `text`, with the logs of the server and its database. */
	holding(text: string) {
		const all = readdirSync(this.home, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile() && entry.parentPath !== join(this.home, "bin"))
		return all.map((entry) => join(entry.parentPath, entry.name)).filter((path) => {
			try {
				return statSync(path).size < 200_000_000 && readFileSync(path).includes(text)
			} catch (problem) {
				// The server took it away since it was listed.
				if ((problem as NodeJS.ErrnoException).code === "ENOENT") return false
				throw problem
			}
		})
	}

	#track(body: any, head: Headers) {
		const { name, arguments: words, _meta } = body.params
		const answer = (value: unknown, isError = false) => Response.json({ jsonrpc: "2.0", id: body.id, result: { content: [{ type: "text", text: isError ? value : JSON.stringify(value) }], ...(isError && { isError }) } })
		if (head.get("authorization") !== "Bearer agents-token") return new Response("signed out", { status: 401 })
		this.callers.add(_meta["ai.opencode/sessionID"])
		const list = (records: object[]) => {
			// Two at a time, where the tracker itself sends a hundred.
			const [skip, end] = [words.skip ?? 0, (words.skip ?? 0) + 2]
			return answer({ history: "history_1", revision: 1, ...(records.length > 2 && { total: records.length, ...(end < records.length && { next: { skip: end } }) }), records: records.slice(skip, end) })
		}
		if (!TOOLS.has(name)) return answer(`There is no tool ${name}.`, true)
		if (name === "list" && words.kind === "project") return list([{ id: "project_one", revision: 1, kind: "project", fields: { name: "one", directory: join(this.home, "ruled"), state: "active" } }])
		if (name === "list" && words.kind === "event") return list(this.events)
		if (name === "list") return list(this.rules)
		if (words.kind === "event") {
			this.said.push(words.id)
			// As the real one (`fits` in tracker/src/records.blood).
			if (this.refuses || words.id.length > 128 || !/^event_[A-Za-z0-9]+$/.test(words.id)) return answer('The id of an event is "event_" and letters or digits.', true)
			this.events.push({ id: words.id, revision: 1, kind: "event", fields: words.fields })
			return answer(this.events.at(-1))
		}
		if (words.fields.state !== "suggested") return answer("Only the user can switch a rule on or off. Suggest it instead.", true)
		if (words.fields.against && !this.rules.some(({ id }) => id === words.fields.against)) return answer(`There is no rule ${words.fields.against}.`, true)
		const record = { id: `rule_${this.rules.length}`, revision: 1, kind: "rule" as const, fields: words.fields }
		this.rules.push(record)
		return answer(record)
	}
}

export async function until(what: string, holds: () => Promise<boolean> | boolean, limit = 15_000) {
	const end = Date.now() + limit
	while (!(await holds())) {
		if (Date.now() > end) throw new Error(`It took too long: ${what}`)
		await Bun.sleep(40)
	}
}
