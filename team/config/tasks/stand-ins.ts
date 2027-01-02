// A real OpenCode server with the team's own settings and roles, and stand-ins for the model, GitHub, the tracker and the
// program that delivers messages. Nothing it does leaves its temporary home.
//
// With PROJECTILE_COMMITTING_TRACKER and PROJECTILE_COMMITTING_DELIVERY, which name the real programs, those two take the
// place of their stand-ins (README.md, "Try it").

import { createHash, createHmac } from "node:crypto"
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Rule as Answers, standIn, type Turn } from "../../../dev/model.ts"
import { standIns } from "../../sign-ins.ts"
import { mustRun, onFreePort, testPort } from "../../test-port.ts"
import { WAKES } from "./harness.ts"
import { type Author, type Kept, newId, type Task } from "./tracker.ts"
import { quoted } from "./words.ts"

/** A stand-in that gets the tool `patch`, which OpenCode gives by a part of the name (`usesPatch`), instead of `edit` and `write`. */
export const PATCHES = "gpt-standin"

const PASSWORD = "stand-in-password-of-the-server"
const headers = { authorization: `Basic ${btoa(`opencode:${PASSWORD}`)}`, "content-type": "application/json" }
const CONFIG = join(import.meta.dir, "..")
const REAL = { tracker: process.env.PROJECTILE_COMMITTING_TRACKER, delivery: process.env.PROJECTILE_COMMITTING_DELIVERY }
if (REAL.tracker) console.log("With the real tracker and the real program that delivers")
if (!REAL.tracker !== !REAL.delivery) throw new Error("Name both real programs, or none: Delivery starts the tracker.")
/** The plugin with a storage that ends the server when the file `kill` says so. What it has written down since then stands in `written`
 * beside it: each key, and what a job is about. */
const KILLED = (plugin: string, file: string) => `import plugin from ${JSON.stringify(plugin)}
import { appendFileSync, existsSync, readFileSync } from "node:fs"
let armed = "", left = 0
const moment = () => {
	if (!existsSync(${JSON.stringify(file)})) return void (armed = "")
	if (armed === "") left = Number(armed = readFileSync(${JSON.stringify(file)}, "utf8"))
	if (--left === 0) process.kill(process.pid, "SIGKILL")
}
const over = (target, change) => new Proxy(target, { get: (from, name) => change[name] ?? (typeof from[name] === "function" ? from[name].bind(from) : from[name]) })
const watched = (storage) => {
	const around = (name) => async (...all) => {
		moment()
		const answer = await storage[name](...all)
		if (name === "set" && armed !== "") appendFileSync(${JSON.stringify(`${file}-written`)}, all[0] + " " + (all[1]?.about ?? "") + "\\n")
		moment()
		return answer
	}
	return over(storage, { set: around("set"), remove: around("remove") })
}
export default { ...plugin, setup: (ctx) => plugin.setup(over(ctx, { storage: watched(ctx.storage) })) }
`
/** As in crates/delivery/src/policy.rs. */
export const TALK_BETWEEN_TWO = 20

/** The tracker as far as this plugin and Delivery's stand-in use it (format/README.md). It keeps to what agents may do. */
export class Tracker {
	records = new Map<string, Kept & { changed_from: number }>()
	revision = 0
	/** Another one after an older file took the place of the records. */
	history = "history_1"
	/** Answers nothing, as while it is started again. */
	away = false
	/** Called before a change is saved, to do something in between. With `false` the change never arrives. */
	before: ((id: string, fields: any) => boolean | void) | undefined
	/** Whoever lists something waits for this. */
	#unseen: Promise<void> | undefined
	readonly #server: Bun.Server<undefined>

	/** Does several changes of which the plugin sees only the last, however fast it looks. */
	async unseen(changes: () => Promise<unknown>) {
		const over = Promise.withResolvers<void>()
		this.#unseen = over.promise
		try {
			await changes()
		} finally {
			this.#unseen = undefined
			over.resolve()
		}
	}

	constructor() {
		this.#server = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: async (request) => {
			const gone = () => new Response("away", { status: 503 })
			if (this.away) return gone()
			const answer = await this.#answer(request)
			return this.away ? gone() : answer
		} })
	}

	get access() {
		return { url: `http://127.0.0.1:${this.#server.port}`, tokens: { window: "window-token", delivery: "delivery-token", agents: "agents-token" }, proof: "0123456789abcdef0123456789abcdef" }
	}

	/** Is away for some time. Called while something is saved, only the answer to that is lost, and what comes after it. */
	mute(ms: number) {
		this.away = true
		setTimeout(() => (this.away = false), ms)
	}

	stop() {
		return this.#server.stop(true)
	}

	save(by: Author, id: string, revision: number, fields: any): { record: Kept } | { conflict: Kept | null; why: string } | { refused: string } {
		if (this.before?.(id, fields) === false) return { refused: "It never arrived." }
		const kind = id.split("_")[0]!
		const there = this.records.get(id)
		const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)
		if (there && there.changed_from === revision && same(there.changed.by, by) && same(there.fields, fields)) return { record: there }
		if (typeof by === "object" && "agent" in by) {
			if (kind === "project" || kind === "edit") return { refused: "Only the user can do that." }
			if (there && !["issue", "task"].includes(kind) && !same(there.made.by, by)) return { refused: "You didn't make this record." }
			if (kind === "event" && !fields.who?.agent) return { refused: "In an event, name an agent in who." }
		}
		// As `fits` in tracker/src/records.blood has it.
		if (id.length > 128 || !new RegExp(`^${kind}_[A-Za-z0-9]+$`).test(id)) return { refused: `The id of a record is "${kind}_" and letters or digits.` }
		if ((there?.revision ?? 0) !== revision) return { conflict: there ?? null, why: `${id} was changed since.` }
		if (fields.project && !this.records.has(fields.project)) return { refused: `There is no project ${fields.project}.` }
		const mark = { by, at: Date.now() }
		const record = { id, revision: ++this.revision, made: there?.made ?? mark, changed: mark, kind, fields, changed_from: revision }
		this.records.set(id, record)
		return { record }
	}

	async #answer(request: Request): Promise<Response> {
		const { pathname, searchParams } = new URL(request.url)
		const token = request.headers.get("authorization")?.replace("Bearer ", "")
		const { tokens, proof } = this.access
		if (pathname === "/v1/health") {
			const challenge = searchParams.get("challenge")
			return Response.json({ program: "projectile-committing-tracker", format: 1, history: this.history, ...(challenge && { proof: createHmac("sha256", proof).update(`${this.#server.port}:${challenge}`).digest("hex") }) })
		}
		const all = [...this.records.values()]
		if (pathname === "/mcp") {
			if (token !== tokens.agents) return new Response("no", { status: 401 })
			const { id, params } = (await request.json()) as any
			const session = params._meta?.["ai.opencode/sessionID"]
			const say = (value: unknown, isError = false) => Response.json({ jsonrpc: "2.0", id, result: { content: [{ type: "text", text: isError ? value : JSON.stringify(value) }], ...(isError && { isError }) } })
			if (!session) return say("This call doesn't say which agent makes it, so nothing was done.", true)
			const { kind, skip = 0, limit = 100, revision, fields, id: record } = params.arguments
			if (params.name === "list") {
				await this.#unseen
				// What it is now, and not when it was asked for.
				const all = [...this.records.values()]
				const found = all.filter((one) => !kind || one.kind === kind)
				if (kind === "event") found.sort((a, b) => (a.fields as any).at - (b.fields as any).at || (a.id < b.id ? -1 : 1))
				const end = skip + Math.min(limit, 100)
				return say({ history: this.history, revision: this.revision, ...(found.length > limit && { total: found.length, ...(end < found.length && { next: { skip: end } }) }), records: found.slice(skip, end) })
			}
			if (params.name === "remove") {
				const there = this.records.get(record)
				if (JSON.stringify(there?.made.by) !== JSON.stringify({ agent: session }) || there!.revision !== revision) return say("You didn't make this record, or it was changed since.", true)
				this.records.delete(record)
				return say({ removed: ++this.revision })
			}
			const saved = this.save({ agent: session }, record, revision, fields)
			if (this.away) return new Response("away", { status: 503 })
			if ("record" in saved) return say(saved.record)
			// As `call_tool` in tracker/src/tools.blood says it.
			if ("conflict" in saved) return say(`${saved.why} Nothing was changed.${saved.conflict ? ` This is how it is now: ${JSON.stringify(saved.conflict)}` : ""}`, true)
			return say(saved.refused, true)
		}
		if (token !== tokens.window) return new Response("no", { status: 401 })
		if (request.method === "GET") return Response.json({ history: this.history, revision: this.revision, records: all })
		const { revision, fields } = (await request.json()) as any
		const saved = this.save("user", pathname.slice("/v1/records/".length), revision, fields)
		return "record" in saved ? Response.json(saved.record) : Response.json({ error: "conflict" }, { status: 409 })
	}
}

/** GitHub as far as the tools use it, for the repository `own/lamps`. */
export class GitHubStandIn {
	pulls = new Map<number, any>()
	/** The workflows on `main`. */
	workflows = ["check.yml"]
	/** What every pull request changes, as far as GitHub names it. */
	files: string[] = ["lamp.txt"]
	/** The runs of other workflows than the first, by their names. */
	others: Record<string, { status: string; conclusion: string | null }> = {}
	/** When the runs began. Long ago, so that no other is waited for. */
	began = Date.now() - 3_600_000
	/** The run of the first workflow, or nothing when none has begun. */
	check: { status: string; conclusion: string | null } | undefined = { status: "completed", conclusion: "success" }
	/** The checks of that run, each with its own end. */
	jobs: { name: string; status: string; conclusion: string | null; html_url: string }[] = []
	/** Answers nothing of use, as when GitHub is down. */
	down = false
	/** How often it was asked. */
	asked = 0
	reviews: any[] = []
	merges: any[] = []
	/** Merges and then says nothing, as when the connection breaks. */
	silent = false
	/** Takes requests to merge without doing them, and answers nothing of use. They are counted in `unheard`. */
	deaf = false
	unheard = 0
	/** Merges and then breaks off in the middle of its answer. */
	broken = false
	readonly #server: Bun.Server<undefined>

	constructor(readonly merge: (pull: any) => string) {
		this.#server = Bun.serve({
			hostname: "127.0.0.1",
			port: 0,
			idleTimeout: 5,
			fetch: async (request) => {
				const [, number, rest] = /\/repos\/own\/lamps\/pulls\/(\d+)(\/\w+)?$/.exec(new URL(request.url).pathname) ?? []
				this.asked++
				if (this.down) return new Response("Bad Gateway", { status: 502 })
				if (request.url.includes("/contents/.github/workflows?")) return Response.json(this.workflows.map((name) => ({ name, type: "file" })))
				const { searchParams } = new URL(request.url)
				const all = [...this.pulls.values()]
				if (request.url.includes("/pulls?")) return Response.json(all.filter(({ head }) => `own:${head.ref}` === searchParams.get("head")).map(({ commits, ...info }) => info))
				if (/\/issues\/\d+\/events\?/.test(request.url)) return Response.json([])
				if (request.url.includes("/actions/runs?")) {
					const [usual = "check.yml"] = this.workflows
					const runs = Object.entries({ ...(this.check && { [usual]: this.check }), ...this.others })
					const of = { head_repository: { full_name: "own/lamps" }, created_at: new Date(this.began).toISOString() }
					// Each pull request has runs of its own, also when two of them have the same commit.
					const same = all.filter(({ head }) => head.sha === searchParams.get("head_sha"))
					return Response.json({ workflow_runs: same.flatMap(({ head }) => runs.map(([name, run], at) => ({ id: at + 1, path: `.github/workflows/${name}`, head_branch: head.ref, ...of, ...run, html_url: `https://github.test/run${at === 0 ? "" : at + 1}` }))) })
				}
				if (request.url.includes("/actions/runs/1/jobs")) return Response.json({ jobs: this.jobs })
				if (/\/actions\/runs\/\d+\/jobs/.test(request.url)) return Response.json({ jobs: [] })
				if (/\/pulls\/\d+\/files\?/.test(request.url)) return Response.json(this.files.map((filename) => ({ filename })))
				const pull = this.pulls.get(Number(number))
				if (!pull) return new Response("Not Found", { status: 404 })
				const { commits, ...info } = pull
				if (request.method === "GET") return Response.json(rest === "/commits" ? commits : { ...info, commits: commits.length })
				const body = (await request.json()) as any
				if (rest === "/reviews") {
					this.reviews.push({ number: Number(number), ...body })
					return Response.json({ html_url: "https://github.test/review" })
				}
				if (body.sha !== pull.head.sha || pull.state !== "open") return new Response("Head branch was modified", { status: 409 })
				if (this.deaf) return new Response(`Bad Gateway ${++this.unheard}`, { status: 502 })
				this.merges.push({ number: Number(number), ...body })
				Object.assign(pull, { state: "closed", merged: true, merge_commit_sha: this.merge(pull) })
				if (this.silent) return new Promise<Response>(() => {})
				if (this.broken) return new Response(new ReadableStream({ start: (stream) => stream.enqueue(new TextEncoder().encode('{"sha": "')), pull: (stream) => stream.error(new Error("The connection broke.")) }), { headers: { "content-type": "application/json" } })
				return Response.json({ sha: pull.merge_commit_sha })
			},
		})
	}

	get url() {
		return `http://127.0.0.1:${this.#server.port}`
	}

	open(number: number, title: string, commits: { sha: string; message: string }[]) {
		this.pulls.set(number, {
			number, title, state: "open", draft: false, mergeable: true, merged: false, merge_commit_sha: null,
			html_url: `https://github.com/own/lamps/pull/${number}`, head: { sha: commits.at(-1)!.sha, ref: `change-${number}`, repo: { full_name: "own/lamps" } }, created_at: new Date(this.began).toISOString(), closed_at: null, base: { ref: "main" },
			commits: commits.map(({ sha, message }) => ({ sha, commit: { message } })),
		})
	}

	stop() {
		return this.#server.stop(true)
	}
}

export class World {
	readonly tracker = REAL.tracker ? undefined : new Tracker()
	readonly github
	readonly #model
	#server: Bun.Subprocess | undefined
	#delivery: Bun.Subprocess | ReturnType<typeof setInterval> | undefined
	#url = ""
	#port = 0
	/** Where the server finds the model, when it isn't to go there directly. It counts from the next start. */
	door: string | undefined
	/** More variables for the server. They count from the next start, too. */
	readonly variables: Record<string, string> = {}
	/** What Delivery's stand-in told. */
	readonly #told = new Set<string>()

	private constructor(
		readonly home: string,
		readonly answers: Answers[],
	) {
		this.#model = standIn({ rules: answers, title: "A chat" })
		this.github = new GitHubStandIn((pull) => {
			// The branch goes into `main` on the server, in one commit.
			const git = (...words: string[]) => this.git(join(home, "merges"), ...words)
			if (!existsSync(join(home, "merges"))) this.git(home, "clone", "-q", join(home, "lamps.git"), "merges")
			git("fetch", "-q", "origin")
			git("switch", "-q", "-C", "main", "origin/main")
			git("merge", "-q", "--squash", pull.head.sha)
			git("commit", "-q", "--allow-empty", "-m", pull.title)
			git("push", "-q", "origin", "main")
			return git("rev-parse", "HEAD")
		})
	}

	/** `options` are put over those of the plugin in the team's opencode.json, and `pulls` over those of ../pull-requests. */
	static async start(options: object = {}, pulls: object = {}) {
		const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-tasks-")))
		const world = new World(home, [])
		for (const folder of ["bin", "tmp", "config/plugins", ".config/projectile-committing", ".local/share/projectile-committing"]) mkdirSync(join(home, folder), { recursive: true })
		writeFileSync(join(home, ".gitconfig"), "[user]\n\tname = Test\n\temail = test@example.com\n[init]\n\tdefaultBranch = main\n")
		// GitHub's address leads to a folder, but only when something is fetched or pushed.
		const git = Bun.which("git")!
		world.#program("git", `case " $* " in *" fetch "*|*" push "*) exec ${git} -c "url.${home}/.insteadOf=https://github.com/own/" "$@";; esac; exec ${git} "$@"`)
		world.#program("gh", "exit 0")
		standIns(join(home, "bin"))
		for (const name of ["pw-play", "notify-send"]) world.#program(name, "exit 0")
		world.#program("systemd-inhibit", "cat > /dev/null")
		// The team's own settings, with the plugins by their full paths.
		cpSync(join(CONFIG, "agents"), join(home, "config/agents"), { recursive: true })
		writeFileSync(join(home, "config/plugins/setups.ts"), `export { default } from ${JSON.stringify(join(CONFIG, "setups/index.ts"))}\n`)
		const settings = JSON.parse(readFileSync(join(CONFIG, "opencode.json"), "utf8"))
		for (const plugin of settings.plugins) {
			const own = plugin.package === "./tasks"
			if (own) plugin.options = { ...plugin.options, ...options }
			if (plugin.package === "./pull-requests") plugin.options = { ...plugin.options, ...pulls }
			plugin.package = join(CONFIG, plugin.package)
			if (own) {
				mkdirSync(join(home, "config/tasks"))
				writeFileSync(join(home, "config/tasks/index.ts"), KILLED(plugin.package, join(home, "kill")))
				plugin.package = "./tasks"
			}
		}
		writeFileSync(join(home, "config/opencode.json"), JSON.stringify(settings))
		if (world.tracker) writeFileSync(world.data("tracker.json"), JSON.stringify(world.tracker.access), { mode: 0o600 })
		await world.serve()
		await world.deliver()
		return world
	}

	data(file: string) {
		return join(this.home, ".local/share/projectile-committing", file)
	}

	#program(name: string, script: string) {
		const path = join(this.home, "bin", name)
		writeFileSync(path, `#!/bin/sh\n${script}\n`)
		chmodSync(path, 0o755)
	}

	git(cwd: string, ...words: string[]) {
		const { exitCode, stdout, stderr } = Bun.spawnSync(["git", ...words], { cwd, env: { PATH: process.env.PATH, HOME: this.home } })
		if (exitCode !== 0) throw new Error(`git ${words.join(" ")}: ${stderr}`)
		return stdout.toString().trim()
	}

	get #env() {
		// A server that is killed leaves its temporary files behind, so they are where the test clears up.
		return { PATH: `${join(this.home, "bin")}:${process.env.PATH}`, HOME: this.home, TMPDIR: join(this.home, "tmp") }
	}

	/** On the same port as before, unless somebody took it while the server was gone. */
	serve() {
		let last = this.#port
		return onFreePort(
			(port) => this.#serveOn(port),
			async () => {
				if (last === 0 && REAL.delivery && this.#delivery) throw new Error(`Delivery knows the server at port ${this.#port}, which somebody else has now.`)
				const port = last || (await testPort())
				last = 0
				return port
			},
		)
	}

	async #serveOn(port: number) {
		this.#port = port
		this.#url = `http://127.0.0.1:${port}`
		const log = Bun.file(join(this.home, "server.log"))
		const provider = (name: string) => ({
			name,
			package: "@opencode/ai/providers/openai-compatible",
			settings: { baseURL: this.door ?? this.#model.url, apiKey: "none" },
			models: { standin: { name: "Stand-in", variants: ["low", "high"].map((id) => ({ id, settings: { reasoningEffort: id } })) }, other: { name: "Other stand-in" }, "heron-2": { name: "Heron 2" }, "wagtail-3": { name: "Wagtail 3" }, "reed-4": { name: "Reed 4" }, [PATCHES]: { name: "A stand-in that patches" } },
		})
		this.#server = Bun.spawn([join(CONFIG, "../node_modules/@opencode/cli-linux-x64/bin/opencode"), "serve", "--print-logs", "--port", String(port)], {
			cwd: this.home,
			env: {
				...this.#env,
				...this.variables,
				OPENCODE_CONFIG_DIR: join(this.home, "config"),
				OPENCODE_CONFIG_PROJECT_DISABLE: "1",
				OPENCODE_DISABLE_MODELS_FETCH: "1",
				OPENCODE_DISABLE_FREE_MODELS: "1",
				OPENCODE_SERVER_PASSWORD: PASSWORD,
				GH_TOKEN: "github-token",
				PROJECTILE_COMMITTING_GITHUB_API: this.github.url,
				OPENCODE_CONFIG_CONTENT: JSON.stringify({ model: "first/standin", providers: { first: provider("First"), second: provider("Second Meadow") } }),
			},
			stdout: log,
			stderr: log,
		})
		await until("the server", async () => {
			mustRun(this.#server!, port, () => this.log())
			const plugins = (await this.call("GET", "plugin").catch(() => undefined))?.data ?? []
			const failed = plugins.find((one: any) => one.state.status === "failed")
			if (failed) throw new Error(`A plugin doesn't load: ${failed.id} ${failed.state.error}`)
			return ["command-center.pull-requests", "projectile-committing.links", "projectile-committing.setups", "projectile-committing.tasks"].every((id) => plugins.some((one: any) => one.id === id && one.state.status === "active"))
		}, 40_000)
		if (!REAL.delivery && this.#delivery) await this.#readsOn()
	}

	/** The server ends itself as a crash does at its `nth` write into the plugin's storage from now on, before and after each of
	 * them. What the plugin does elsewhere lies between two of these, so every step is reached. */
	killAtWrite(nth: number) {
		writeFileSync(join(this.home, "kill-written"), "")
		writeFileSync(join(this.home, "kill"), String(nth))
	}

	/** Whether something with this key was written down since `killAtWrite`, for a job about `about`. */
	wrote(key: string, about = ""): boolean {
		return readFileSync(join(this.home, "kill-written"), "utf8").split("\n").some((line) => line.startsWith(key) && line.endsWith(` ${about}`))
	}

	/** Whether it did, after which it is started again. Otherwise it doesn't happen any more. */
	async wasKilled(): Promise<boolean> {
		rmSync(join(this.home, "kill"), { force: true })
		// Whoever answers now didn't read the file just before. This process may hear only later that the server is gone.
		const lives = await this.call("GET", "plugin").then(() => true, () => false)
		if (lives) return false
		await this.#server!.exited
		if (this.#server!.signalCode !== "SIGKILL") throw new Error(`The server ended by itself, with ${this.#server!.exitCode}:\n${this.log().slice(-3000)}`)
		await this.serve()
		return true
	}


	get port() {
		return this.#port
	}

	get gone() {
		return this.#server!.exitCode !== null || this.#server!.signalCode !== null
	}

	/** Ends the server as a crash does, at once. */
	async kill() {
		this.#server?.kill("SIGKILL")
		await this.#server?.exited
	}

	/** Kills the server when `when` holds for a change that the tracker gets, before or after it is saved, and starts it again. */
	async killAt(saved: boolean, when: (id: string, fields: any) => boolean) {
		const killed = Promise.withResolvers<void>()
		this.tracker!.before = (id, fields) => {
			if (!when(id, fields)) return
			this.tracker!.before = undefined
			this.kill().then(killed.resolve, killed.reject)
			return saved
		}
		return async () => {
			await killed.promise
			await this.serve()
		}
	}

	async deliver() {
		if (REAL.delivery) {
			const log = Bun.file(join(this.home, "delivery.log"))
			this.#delivery = Bun.spawn([REAL.delivery], { env: { ...this.#env, OPENCODE_SERVER_URL: this.#url, OPENCODE_SERVER_PASSWORD: PASSWORD, PROJECTILE_COMMITTING_TRACKER: REAL.tracker, DBUS_SESSION_BUS_ADDRESS: "" }, stdin: "ignore", stdout: log, stderr: log })
			await until("the tracker", async () => (await this.records().catch(() => undefined)) !== undefined, 30_000)
			return
		}
		let busy = false
		this.#delivery = setInterval(async () => {
			if (busy) return
			busy = true
			// The server may be gone in a test that kills it. Then the post waits, as in Delivery itself.
			await this.#passOn().catch(() => {})
			busy = false
		}, 50)
	}

	/** What the real Delivery has told the user and not taken back. Its stand-in tells nothing. */
	async shown(): Promise<{ title: string; text: string; session?: string }[] | undefined> {
		if (!REAL.delivery) return
		const kept = await Bun.file(join(this.home, ".local/share/projectile-committing/delivery.json")).json()
		return Object.values(kept.shown ?? {}).map((one: any) => one.notice)
	}

	/** What Delivery does after a restart for a Coordinator that was cut off before it got to its letters: it has the run go on, which
	 * reads them (`go_on` in crates/opencode/src/calls.rs). OpenCode leaves them lying there. When the run hadn't begun yet, it wakes
	 * the Coordinator for a letter that is meant to (`left_unread` in halts.rs there). Delivery does it for everybody. Here the plugin
	 * alone looks after the Workers, so that the tests see what it does. */
	async #readsOn() {
		const settings = join(this.home, ".config/projectile-committing/settings.json")
		if (existsSync(settings) && JSON.parse(readFileSync(settings, "utf8")).go_on === false) return
		for (const { id, agent, time } of await this.sessions()) {
			if (agent !== "coordinator") continue
			const unread = ((await this.call("GET", `session/${id}/inbox`)).data ?? []) as { id: string; time: { created: number }; payload: { metadata?: object } }[]
			if (unread.length === 0 || (await this.active()).includes(id)) continue
			if (!(time.busy > (time.idle ?? 0))) {
				const left = unread.find(({ time: { created }, payload }) => created > (time.idle ?? 0) && payload.metadata && WAKES in payload.metadata)
				for (const delivery of left ? ["queue", "steer"] : []) await this.call("PATCH", `session/${id}/inbox/${left!.id}`, { delivery })
			} else await this.call("POST", `session/${id}/synthetic`, { text: "Your work was interrupted. Continue from where you left off, without repeating what is done." })
		}
	}

	/** What Delivery does with a post, in few words: it hands it on once, and holds back too many between the same two. */
	async #passOn() {
		const posts = [...this.tracker!.records.values()].filter(({ kind }) => kind === "post")
		const talks = new Map<string, number>()
		for (const { id, made, fields } of posts) {
			const from = (made.by as { agent: string }).agent
			const to = fields.to.session ?? (await this.sessions(this.tracker!.records.get(fields.to.project)!.fields.directory)).filter(({ agent }) => agent === "coordinator").sort((one, other) => other.time.created - one.time.created)[0]?.id
			if (!to) continue
			const pair = ["between", ...[from, to].sort()].join(" ")
			talks.set(pair, (talks.get(pair) ?? 0) + 1)
			if (talks.get(pair)! > TALK_BETWEEN_TWO) {
				if (!existsSync(this.data("delivery.json"))) writeFileSync(this.data("delivery.json"), JSON.stringify({ held: { [pair]: { since: Date.now(), stopped: false, notice: {} } } }))
				continue
			}
			if (this.#told.has(id)) continue
			const { status } = await this.call("POST", `session/${to}/synthetic`, { id: `msg_${id.replace("post_", "f")}`, text: `From: the agent ${from}, not the user\nThat agent writes to you:\n${quoted(fields.text)}`, metadata: { [WAKES]: true } })
			if (status === 200) this.#told.add(id)
		}
	}

	async stop() {
		if (typeof this.#delivery === "object" && "kill" in this.#delivery) {
			this.#delivery.kill()
			await this.#delivery.exited
		} else clearInterval(this.#delivery as ReturnType<typeof setInterval>)
		this.#server?.kill()
		await this.#server?.exited
		await Promise.all([this.#model.stop(), this.tracker?.stop(), this.github.stop()])
		rmSync(this.home, { recursive: true, force: true })
	}

	// Projects and records

	/** A new project with a repository, which the user has in the window. */
	async project(name: string, files: Record<string, string> = {}, origin = false) {
		const folder = join(this.home, name)
		mkdirSync(folder, { recursive: true })
		for (const [file, text] of Object.entries({ "README.md": `# ${name}\n`, ...files })) writeFileSync(join(folder, file), text)
		this.git(folder, "init", "-q")
		this.git(folder, "add", "-A")
		this.git(folder, "commit", "-qm", "Begin")
		if (origin) {
			this.git(this.home, "clone", "-q", "--bare", folder, "lamps.git")
			this.git(folder, "remote", "add", "origin", "https://github.com/own/lamps.git")
			this.git(folder, "config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
		}
		// As the window makes it: from the whole path, so that two windows make the same one.
		const id = `project_${createHash("sha256").update(folder).digest("hex").slice(0, 16)}`
		await this.save(id, { name, directory: folder, state: "active" })
		return { id, folder }
	}

	async #ask(method: string, path: string, body?: object) {
		const { url, tokens } = JSON.parse(readFileSync(this.data("tracker.json"), "utf8"))
		const response = await fetch(`${url}/v1/${path}`, { method, headers: { authorization: `Bearer ${tokens.window}`, "content-type": "application/json" }, body: body && JSON.stringify(body) })
		if (!response.ok) throw new Error(`The tracker answered ${response.status}: ${await response.text()}`)
		return response.json() as Promise<any>
	}

	async records<Fields = any>(kind?: string): Promise<Kept<Fields>[]> {
		return ((await this.#ask("GET", "records")).records as Kept<Fields>[]).filter((record) => !kind || record.kind === kind)
	}

	/** As the user does it in the window. */
	save(id: string, fields: object, revision = 0): Promise<Kept> {
		return this.#ask("PUT", `records/${id}`, { kind: id.split("_")[0], revision, fields })
	}

	#started = 0
	/** The user starts a task in the window, which writes down their word first. */
	async start(id: string, fields: { project?: string; [name: string]: unknown }, revision: number): Promise<Kept> {
		await this.save(`event_start${++this.#started}`, { project: fields.project, task: id, who: "user", what: "started", text: "Started it.", at: Date.now() })
		return this.save(id, { ...fields, state: "working" }, revision)
	}

	async task(id: string): Promise<Kept<Task>> {
		return (await this.records<Task>("task")).find((task) => task.id === id)!
	}

	async events(task?: string) {
		return (await this.records("event")).filter(({ fields }) => !task || fields.task === task).map(({ fields }) => fields)
	}

	/** What the window saves when the user starts a duel, in its order: the duel, the task, and one for each model, the first
	 * of which is A. */
	async duel(project: string, folder: string, goal: string, models: { provider: string; id: string }[], more: object = {}) {
		const ids = { duel: newId("duel"), task: newId("task"), attempts: models.map(() => newId("task")) }
		const task = { project, goal, agent: "builder", check: "It is lit", place: { new_worktree: { of: folder } }, state: "working", position: 1, ...more }
		await this.save(ids.duel, { project, task: ids.task, attempts: ids.attempts, kind_of_work: "tests" })
		await this.save(ids.task, task)
		for (const [at, model] of models.entries()) await this.save(ids.attempts[at]!, { ...task, model })
		return ids
	}

	/** The user picks. */
	async choose(duel: string, choice: "tie" | "none" | { winner: string }) {
		const record = (await this.records("duel")).find(({ id }) => id === duel)!
		return this.save(duel, { ...record.fields, choice }, record.revision)
	}

	// Sessions

	async call(method: string, path: string, body?: unknown): Promise<any> {
		const response = await fetch(`${this.#url}/api/${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) })
		const text = await response.text()
		return text === "" ? { status: response.status } : { status: response.status, ...JSON.parse(text) }
	}

	/** Sets what agents have to work with, as the window does: the file alone changes nothing. */
	async setups(setups: object) {
		const file = join(this.home, ".config/projectile-committing/setups.json")
		const before = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {}
		let answer: any
		// The plugin starts for each folder when it's first used.
		await until("the plugin for setups", async () => (answer = await this.call("POST", `rpc/projectile-committing.setups/take_setups?location%5Bdirectory%5D=${encodeURIComponent(this.home)}`, { input: { before, setups } })).type !== "rpc.unavailable")
		if (!answer.output) throw new Error(`The setup wasn't taken: ${JSON.stringify(answer)}`)
	}

	async session(directory: string, agent = "coordinator", more: object = {}): Promise<string> {
		const { data } = await this.call("POST", "session", { location: { directory }, agent, model: { providerID: "first", id: "standin" }, ...more })
		return data.id
	}

	/** What a role may do in a folder. */
	async rulesOf(directory: string, agent: string) {
		let found: any
		// OpenCode reads the settings when a folder is first used.
		await until(`the rules of ${agent}`, async () => (found = (await this.call("GET", `agent?location%5Bdirectory%5D=${encodeURIComponent(directory)}`)).data.find(({ id }: any) => id === agent)) !== undefined)
		return found.permissions
	}

	async info(session: string): Promise<any> {
		return (await this.call("GET", `session/${session}`)).data
	}

	async sessions(directory?: string): Promise<any[]> {
		return (await this.call("GET", `session?limit=200&order=desc${directory ? `&directory=${encodeURIComponent(directory)}` : ""}`)).data
	}

	#said = 0
	/** The user says something, and the model answers with `turns` and then a word that ends it. */
	async say(session: string, ...turns: Turn[]) {
		const words = `Message number ${++this.#said} of the user.`
		this.answers.unshift({ said: words, turns: [...turns, { text: "(quiet)" }] })
		const { status } = await this.call("POST", `session/${session}/prompt`, { text: words, metadata: { "projectile-committing-by": "user" } })
		if (status !== 200) throw new Error(`The message was answered with ${status}`)
	}

	/** Has the agent call a tool, and gives what came back. */
	async use(session: string, name: string, input: object): Promise<string> {
		const before = (await this.steps(session)).length
		await this.say(session, { tools: [{ name, input }] })
		let last: any
		await until(`${name} to end`, async () => {
			const quiet = !(await this.active()).includes(session)
			last = (await this.steps(session))[before]
			// A message of an agent came in the same moment. The stand-in answers only the last one, so this one was read and not
			// answered. Only then: right after it was sent the run hasn't begun, and the tool would be called twice.
			if (!last && quiet) {
				const all = await this.messages(session)
				const said = all.findIndex(({ text }) => text === `Message number ${this.#said} of the user.`)
				if (said >= 0 && all.slice(said).some(({ type, time }) => type === "assistant" && time.completed)) await this.say(session, { tools: [{ name, input }] })
			}
			return ["completed", "error"].includes(last?.state.status)
		}, 40_000)
		await this.idle(session)
		return last.state.status === "error" ? `Error: ${last.state.error?.message ?? JSON.stringify(last.state)}` : JSON.stringify(last.state)
	}

	/** Answers whatever has `said` in the last message, and stays quiet otherwise. */
	answer(said: string, ...turns: Turn[]) {
		this.answers.unshift({ said, turns: [...turns, { text: "(quiet)" }] })
	}

	/** What a Worker does with a task of this goal. Others can read the goal too, as the name of its conversation. */
	work(goal: string, ...turns: Turn[]) {
		this.answer(`What to do:\n> ${goal}`, ...turns)
	}

	/** Everybody who has nothing else to do stays quiet. */
	quiet() {
		this.answers.push({ turns: [{ text: "(quiet)" }], again: true })
	}

	async messages(session: string): Promise<any[]> {
		return (await this.call("GET", `session/${session}/context`)).data
	}

	async steps(session: string): Promise<any[]> {
		return (await this.messages(session)).flatMap((message) => message.content ?? []).filter((part) => part.type === "tool")
	}

	async active(): Promise<string[]> {
		return Object.keys((await this.call("GET", "session/active")).data)
	}

	async idle(session: string) {
		await until(`${session} to be idle`, async () => !(await this.active()).includes(session))
	}

	get model() {
		return this.#model.url
	}

	/** The calls to the model so far. */
	get calls() {
		return this.#model.calls
	}

	log() {
		return readFileSync(join(this.home, "server.log"), "utf8")
	}
}

export async function until(what: string, holds: () => Promise<boolean> | boolean, limit = 20_000) {
	const end = Date.now() + limit
	while (!(await holds())) {
		if (Date.now() > end) throw new Error(`It took too long: ${what}`)
		await Bun.sleep(40)
	}
}
