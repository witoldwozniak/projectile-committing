// Everything that the phone needs, for tests: the stand-in model, a real OpenCode server, the program that serves the
// phone, a stand-in for the user's own server in front of it, one for the push service, and a browser like a phone.
// Nothing leaves the computer, and all of it is in a temporary home.

import { createHmac } from "node:crypto"
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Browser, type BrowserContext, type Locator, type Page, chromium } from "playwright"
import { type Script, type StandIn, standIn } from "../../../dev/model.ts"
import { testPort } from "../../../team/test-port.ts"

const root = join(import.meta.dir, "../../..")
const OPENCODE = join(root, "team/node_modules/@opencode/cli-linux-x64/bin/opencode")
const PROGRAM = join(root, "target/debug/projectile-committing-phone")
const auth = `Basic ${btoa("opencode:test")}`

/** An iPhone SE, the smallest that is still sold. */
export const PHONE = { viewport: { width: 375, height: 667 }, deviceScaleFactor: 2, hasTouch: true, isMobile: true }

export async function until<T>(what: string, find: () => T | Promise<T>, patience = 20_000): Promise<NonNullable<T>> {
	const end = Date.now() + patience
	let last: unknown
	while (Date.now() < end) {
		try {
			const found = await find()
			if (found) return found
		} catch (problem) {
			last = problem
		}
		await Bun.sleep(50)
	}
	throw new Error(`Waited too long for ${what}. ${last ?? ""}`)
}

/** A port that no other server of these tests was given, also when that one hasn't started yet. */
const given = new Set<number>()
async function freePort() {
	for (;;) {
		const port = await testPort()
		if (!given.has(port)) {
			given.add(port)
			return port
		}
	}
}

/** A push service that keeps what it gets. */
class PushService {
	readonly got: { headers: Headers; body: Uint8Array<ArrayBuffer>; path: string }[] = []
	/** What it answers, one after the other, and then 201. */
	readonly answers: number[] = []
	/** How long after it got a message it answers, in milliseconds. */
	late = 0
	private readonly server = Bun.serve({
		hostname: "127.0.0.1",
		port: 0,
		fetch: async (request) => {
			const status = this.answers.shift() ?? 201
			if (status === 201) this.got.push({ headers: request.headers, body: await request.bytes(), path: new URL(request.url).pathname })
			await Bun.sleep(this.late)
			return new Response(null, { status })
		},
	})
	readonly url = `http://127.0.0.1:${this.server.port}`
	stop = () => this.server.stop(true)
}

const TOKENS = { window: "window-token-for-the-tests", agents: "agents-token-for-the-tests", delivery: "delivery-token-for-tests" }
export const ACCESS = { tokens: TOKENS, proof: "proof-for-the-tests-of-the-phone" }
/** What the tracker answers when it is asked who it is (`format/README.md`). */
export function health(url: URL) {
	const about = { program: "projectile-committing-tracker", format: 1, history: "history_1" }
	const challenge = url.searchParams.get("challenge")
	return Response.json(challenge ? { ...about, proof: createHmac("sha256", ACCESS.proof).update(`${url.port}:${challenge}`).digest("hex") } : about)
}
/** The tracker's own program. The tests run with it when this says where it is, and with a stand-in otherwise, because it
 * is written in a language that needs a compiler of its own. */
const REAL = process.env.PROJECTILE_COMMITTING_TRACKER

/** Keeps records as `format/README.md` says, in memory. */
class StandInTracker {
	private readonly records = new Map<string, any>()
	/** The revision of what was removed, by its id. */
	private readonly removed = new Map<string, number>()
	private revision = 0
	private readonly listeners = new Set<() => void>()
	private readonly server = Bun.serve({ hostname: "127.0.0.1", port: 0, idleTimeout: 0, fetch: (request) => this.answer(request) })
	readonly url = `http://127.0.0.1:${this.server.port}`
	stop = () => this.server.stop(true)

	private async answer(request: Request): Promise<Response> {
		const url = new URL(request.url)
		const { pathname, searchParams } = url
		const history = "history_1"
		if (pathname === "/v1/health") return health(url)
		const problem = (status: number, error: string, message: string, more = {}) => Response.json({ error, message, ...more }, { status })
		if (request.headers.has("origin")) return problem(403, "not_allowed", "This is a web page.")
		const signed = request.headers.get("authorization")
		const agent = signed === `Bearer ${TOKENS.agents}` ? request.headers.get("x-agent") : null
		if (!agent && signed !== `Bearer ${TOKENS.window}` && signed !== `Bearer ${TOKENS.delivery}`) return problem(401, "signed_out", "No token.")
		if (pathname === "/v1/changes") {
			let end = () => {}
			let told = Number(searchParams.get("after"))
			if (told > this.revision) return problem(400, "invalid", "There is no such change yet.")
			const stream = new ReadableStream<Uint8Array>({
				start: (controller) => {
					const send = (text: string) => controller.enqueue(new TextEncoder().encode(text))
					send(": here\n\n")
					const tell = () => {
						const gone = [...this.removed].map(([id, revision]) => ({ revision, id, record: null }))
						const there = [...this.records.values()].map((record) => ({ revision: record.revision, id: record.id, record }))
						const news = [...gone, ...there].filter(({ revision }) => revision > told).sort((a, b) => a.revision - b.revision)
						for (const change of news) send(`id: ${change.revision}\ndata: ${JSON.stringify(change)}\n\n`)
						told = this.revision
					}
					tell()
					this.listeners.add(tell)
					end = () => this.listeners.delete(tell)
				},
				cancel: () => end(),
			})
			request.signal.addEventListener("abort", () => end())
			return new Response(stream, { headers: { "content-type": "text/event-stream" } })
		}
		const id = pathname.slice("/v1/records/".length)
		if (!id) return Response.json({ revision: this.revision, history, records: [...this.records.values()] })
		const known = this.records.get(id)
		const changed = () => problem(409, "conflict", `${id} was changed since.`, { record: known ?? null, removed: this.removed.get(id) })
		if (request.method === "PUT") {
			const { kind, fields, revision } = (await request.json()) as { kind: string; fields: unknown; revision: number }
			if ((known?.revision ?? this.removed.get(id) ?? 0) !== revision) return changed()
			const mark = { by: agent ? { agent } : signed!.endsWith(TOKENS.window) ? "user" : { program: "delivery" }, at: Date.now() }
			const record = { id, kind, fields, revision: ++this.revision, changed_from: revision, made: known?.made ?? mark, changed: mark }
			this.records.set(id, record)
			this.removed.delete(id)
			for (const tell of this.listeners) tell()
			return Response.json(record)
		}
		if (!searchParams.has("revision")) return problem(400, "invalid", "The revision is missing.")
		if (!known) return this.removed.has(id) ? new Response(null, { status: 204 }) : problem(404, "unknown", `There is no ${id}.`)
		if (known.revision !== Number(searchParams.get("revision"))) return changed()
		this.records.delete(id)
		this.removed.set(id, ++this.revision)
		for (const tell of this.listeners) tell()
		return new Response(null, { status: 204 })
	}
}

/** The program that delivers to agents, which asks the user on the computer whether a new phone is theirs
 * (`crates/delivery/format`). The tests say it with `say`. */
class StandInDelivery {
	/** The phones that it was told of. */
	readonly told: { id: string; name: string; at: number }[] = []
	/** What was answered, to any of its questions. The real program takes each answer from whoever is connected. */
	readonly chose: { key: string; choice: string }[] = []
	/** The notes with answers that wait, by their keys. */
	private readonly asks = new Map<string, object>()
	private readonly lines = new Set<{ write(text: string): unknown }>()
	private readonly server
	constructor(private readonly folder: string) {
		const { told, chose, asks, lines } = this
		this.server = Bun.listen({
			unix: join(folder, "delivery.sock"),
			socket: {
				open(socket) {
					lines.add(socket)
					for (const note of asks.values()) socket.write(`${JSON.stringify({ note })}\n`)
				},
				close: (socket) => void lines.delete(socket),
				data: (socket, bytes) => {
					const { paired, chose: answer } = JSON.parse(bytes.toString())
					if (answer) {
						chose.push(answer)
						return this.settle(answer.key)
					}
					if (!told.some(({ id }) => id === paired.id)) told.push(paired)
					socket.write(`{"rests":false}\n${JSON.stringify({ paired: paired.id })}\n`)
				},
			},
		})
	}
	/** Asks something with `choices`, as the real program does in every window (`crates/delivery/format/told.json`). */
	ask(note: { key: string; choices: { id: string; label: string }[]; [more: string]: unknown }) {
		this.asks.set(note.key, note)
		for (const line of this.lines) line.write(`${JSON.stringify({ note })}\n`)
	}
	/** The question with this key was answered. */
	settle(key: string) {
		this.asks.delete(key)
		for (const line of this.lines) line.write(`${JSON.stringify({ note_gone: key })}\n`)
	}
	/** Hands on what the user said about a phone. Returns the answer. */
	say(what: "keep" | "remove", id: string) {
		return new Promise<unknown>((done, failed) => {
			const socket = { close: () => failed(new Error("It went away.")), open: (to: { write(text: string): unknown }) => void to.write(`${JSON.stringify({ [what]: id })}\n`), data: (_: unknown, bytes: Buffer) => done(JSON.parse(bytes.toString())) }
			Bun.connect({ unix: join(this.folder, "phone.sock"), socket }).catch(failed)
		})
	}
	stop = () => this.server.stop(true)
}

/** The user's own server: it says that the user is signed in, and serves the program under a path of its own. */
class Front {
	private server?: ReturnType<typeof Bun.serve>
	constructor(
		readonly port: number,
		private readonly to: number,
		/** Whether the program gets the path as the phone sent it. */
		public keepsPath: boolean,
	) {
		this.start()
	}
	start() {
		const { to } = this
		const keepsPath = () => this.keepsPath
		this.server = Bun.serve({
			hostname: "127.0.0.1",
			port: this.port,
			idleTimeout: 0,
			fetch(request) {
				const { pathname, search } = new URL(request.url)
				if (!pathname.startsWith("/committing/")) return new Response("Nothing here", { status: 404 })
				const headers = new Headers(request.headers)
				for (const name of ["remote-user", "x-forwarded-user", "x-forwarded-email", "tailscale-user-login"]) headers.set(name, "owner")
				headers.set("authorization", "Bearer signed-in")
				const path = keepsPath() ? pathname : pathname.slice("/committing".length)
				const init = { method: request.method, headers, body: request.body, redirect: "manual", decompress: false, signal: request.signal } as const
				return fetch(`http://127.0.0.1:${to}${path}${search}`, init)
			},
		})
	}
	stop = () => this.server?.stop(true)
}

export class World {
	readonly push = new PushService()
	/** What the pages tried to load from elsewhere, or to run, and weren't allowed to. */
	readonly blocked: string[] = []
	delivery!: StandInDelivery
	private standInTracker?: StandInTracker
	private trackerUrl = ""
	readonly home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-phone-")))
	readonly project = join(this.home, "lighthouse")
	readonly model: StandIn
	private opencodePort = 0
	private port = 0
	private readonly running = new Map<string, Bun.Subprocess>()
	front!: Front
	browser!: Browser

	private constructor(script: Script) {
		this.model = standIn(script)
	}

	static async start(script: Script): Promise<World> {
		const world = new World(script)
		try {
			mkdirSync(world.project)
			writeFileSync(join(world.project, "notes.md"), "# Notes\n\nThe lamp burns at night.\n")
			writeFileSync(join(world.project, "lamp.txt"), "Lit since 1870\n")
			// Its command tells that the server has the team's plugin for tasks, whose work the tests do themselves.
			mkdirSync(join(world.project, ".opencode/commands"), { recursive: true })
			writeFileSync(join(world.project, ".opencode/commands/report.md"), "---\ndescription: Write a report\n---\nWrite a report.\n")
			const git = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"]
			for (const args of [["init", "-q"], ["add", "."], ["commit", "-q", "-m", "Start"]]) Bun.spawnSync(["git", ...git, ...args], { cwd: world.project })
			const settings = join(world.home, ".config/opencode")
			mkdirSync(settings, { recursive: true })
			writeFileSync(join(settings, "opencode.json"), JSON.stringify(world.config()))
			;[world.opencodePort, world.port] = [await freePort(), await freePort()]
			await world.startOpencode()
			world.front = new Front(await freePort(), world.port, false)
			world.deliver()
			await world.serve()
			// The whole browser and not only its shell, which shows no notifications.
			world.browser = await chromium.launch({ channel: "chromium" })
			return world
		} catch (problem) {
			await world.stop()
			throw problem
		}
	}

	private config() {
		return {
			update: "disable",
			share: "disabled",
			model: "standin/standin",
			providers: {
				standin: {
					name: "Stand-in",
					package: "@opencode/ai/providers/openai-compatible",
					settings: { baseURL: this.model.url, apiKey: "a-key-that-stays-here" },
					models: { standin: { name: "Stand-in" } },
				},
			},
			permissions: [{ action: "shell", resource: "*", effect: "ask" }, { action: "edit", resource: "guarded/*", effect: "ask" }],
			agents: { coordinator: { mode: "primary" }, build: { permissions: [{ action: "shell", resource: "git push *", effect: "deny" }] } },
			plugins: [{ package: join(root, "team/config/canvas"), options: { panes: 6 } }],
		}
	}

	private get env() {
		// Without what a command of an agent has, because an agent may run these tests, and the program refuses agents.
		return {
			PATH: (process.env.PATH ?? "").split(":").filter((folder) => !folder.includes("projectile-committing-shells-")).join(":"),
			HOME: this.home,
			OPENCODE_SERVER_URL: `http://127.0.0.1:${this.opencodePort}`,
			OPENCODE_SERVER_PASSWORD: "test",
			OPENCODE_DISABLE_MODELS_FETCH: "1",
			OPENCODE_DISABLE_FREE_MODELS: "1",
		}
	}

	private spawn(name: string, command: string[]) {
		const log = Bun.file(join(this.home, `${name}.log`))
		this.running.set(name, Bun.spawn(command, { cwd: this.project, env: this.env, stdin: "ignore", stdout: log, stderr: log }))
	}

	private async end(name: string, signal?: NodeJS.Signals) {
		const child = this.running.get(name)
		child?.kill(signal)
		await child?.exited
		this.running.delete(name)
	}

	async startOpencode() {
		this.spawn("opencode", [OPENCODE, "serve", "--print-logs", "--hostname", "127.0.0.1", "--port", String(this.opencodePort)])
		await until("OpenCode", async () => (await this.opencode("GET", "/api/project")).ok)
	}
	stopOpencode = () => this.end("opencode")

	options = () => ["--listen", `127.0.0.1:${this.port}`, "--address", this.url, "--page", join(root, "target/phone"), "--push-service", this.push.url]
	/** Starts the program that serves the phone. */
	async serve(options = this.options()) {
		this.spawn("phone", [PROGRAM, "serve", ...options])
		await until("the program for the phone", () => this.log("phone").includes("The phone opens")).catch((problem) => {
			throw new Error(`${problem.message} It said: ${this.log("phone")}`)
		})
	}
	unserve = (signal?: NodeJS.Signals) => this.end("phone", signal)

	log = (name: string) => readFileSync(join(this.home, `${name}.log`), "utf8")

	/** What the phone opens: the user's own server. */
	get url() {
		return `http://localhost:${this.front.port}/committing/`
	}
	/** The program itself, as another program on the computer reaches it. */
	get direct() {
		return `http://127.0.0.1:${this.port}/`
	}

	/** Runs one of the program's commands. */
	command(...args: string[]) {
		return this.commandWith({}, ...args)
	}
	/** The same with more variables. */
	commandWith(more: Record<string, string>, ...args: string[]) {
		const done = Bun.spawnSync([PROGRAM, ...args], { env: { ...this.env, ...more } })
		return { ok: done.success, text: done.stdout.toString() + done.stderr.toString() }
	}
	code() {
		return /\b[2-9A-Z]{4}-[2-9A-Z]{4}\b/.exec(this.command("pair").text)![0]
	}

	/** Starts the stand-in for the program that delivers. */
	deliver() {
		const data = join(this.home, ".local/share/projectile-committing")
		mkdirSync(data, { recursive: true })
		rmSync(join(data, "delivery.sock"), { force: true })
		this.delivery = new StandInDelivery(data)
	}

	/** The phone that was paired last, once the program that delivers has heard of it. */
	newest() {
		const all = JSON.parse(readFileSync(join(this.home, ".local/share/projectile-committing/phones.json"), "utf8")) as { id: string }[]
		return until("the new phone", () => this.delivery.told.find(({ id }) => id === all.at(-1)!.id))
	}

	/** Says on the computer that the phone that was paired last is the user's. Returns its name. */
	async keep() {
		const newest = await this.newest()
		const answer = JSON.stringify(await this.delivery.say("keep", newest.id))
		if (answer !== '{"kept":true}') throw new Error(answer)
		return newest.name
	}

	/** Calls OpenCode, as the window on the computer does. */
	opencode(method: string, path: string, body?: unknown) {
		const headers = { authorization: auth, "content-type": "application/json" }
		return fetch(`http://127.0.0.1:${this.opencodePort}${path}`, { method, headers, body: JSON.stringify(body) })
	}

	/** Starts the tracker, which knows the project, and lets the program find it. */
	async track() {
		const folder = join(this.home, ".local/share/projectile-committing")
		if (!REAL) this.standInTracker = new StandInTracker()
		this.trackerUrl = this.standInTracker?.url ?? `http://127.0.0.1:${await freePort()}`
		writeFileSync(join(folder, "tracker.json"), JSON.stringify({ url: this.trackerUrl, ...ACCESS }), { mode: 0o600 })
		if (REAL) this.spawn("tracker", [REAL, folder])
		await until("the tracker", () => fetch(`${this.trackerUrl}/v1/health`).then((health) => health.ok, () => false))
		await this.record("project_lighthouse", "project", { name: "lighthouse", directory: this.project, state: "active" })
	}
	private async ask(path: string, init?: RequestInit, signs: Record<string, string> = { authorization: `Bearer ${TOKENS.delivery}` }) {
		const answer = await fetch(`${this.trackerUrl}/v1/records${path}`, { ...init, headers: signs })
		if (!answer.ok) throw new Error(`The tracker said ${answer.status}: ${await answer.text()}`)
		return (await answer.json()) as any
	}
	/** The tracker's records of one kind. */
	records = async (kind: string): Promise<any[]> => (await this.ask("")).records.filter((record: any) => record.kind === kind)
	/** Makes or changes a record, as the program that delivers to agents does. */
	record = (id: string, kind: string, fields: unknown, revision = 0) => this.ask(`/${id}`, { method: "PUT", body: JSON.stringify({ kind, fields, revision }) })
	/** Makes a record as the agent in `session` does. The real tracker takes that from its tools only. */
	agentRecord = (session: string, id: string, kind: string, fields: unknown) => this.ask(`/${id}`, { method: "PUT", body: JSON.stringify({ kind, fields, revision: 0 }) }, { authorization: `Bearer ${TOKENS.agents}`, "x-agent": session })

	/** Starts a conversation on the computer. Returns its id. */
	async say(text: string, agent?: string) {
		const made = (await (await this.opencode("POST", "/api/session", { location: { directory: this.project }, agent })).json()) as { data: { id: string } }
		await this.tell(made.data.id, text)
		return made.data.id
	}
	tell = (session: string, text: string) => this.opencode("POST", `/api/session/${session}/prompt`, { text })

	/** A phone's browser of its own, with nothing kept in it. */
	async phone(options = {}): Promise<{ context: BrowserContext; page: Page }> {
		const context = await this.browser.newContext({ ...PHONE, ...options })
		context.setDefaultTimeout(15_000)
		const page = await context.newPage()
		page.on("pageerror", (problem) => console.error("In the page:", problem.message))
		page.on("console", (said) => said.text().includes("Content Security Policy") && this.blocked.push(said.text()))
		page.on("console", (said) => said.type() === "error" && console.error("In the page:", said.text()))
		return { context, page }
	}

	/** Removes all phones, because the program takes only so many. */
	unpair() {
		for (const [, name] of this.command("phones").text.matchAll(/^(.+) \(paired /gm)) this.command("remove", name!)
	}
	/** One that is paired and shows the app. */
	async paired(options = {}) {
		const phone = await this.phone(options)
		await phone.page.goto(this.url)
		await phone.page.getByLabel("Code from the computer").fill(this.code())
		await phone.page.getByRole("button", { name: "Pair" }).tap()
		await phone.page.getByText("Say on the computer that this device is yours").waitFor()
		await this.keep()
		await this.opened(phone.page)
		return phone
	}

	/** Waits until the app has heard from the computer. */
	async opened(page: Page) {
		await page.getByRole("button", { name: "Not now" }).or(page.locator("[data-rune-a11y] [role=tab]").first()).first().waitFor({ state: "attached", timeout: 30_000 })
		const later = page.getByRole("button", { name: "Not now" })
		if (await later.isVisible()) await later.tap()
		await page.locator("[data-rune-a11y] [role=tab]").first().waitFor({ state: "attached", timeout: 30_000 })
		// The line that says so goes then, and all below it moves up.
		await until("the app to hear from the computer", async () => !/Connecting…/.test(await words(page)))
	}

	async stop() {
		await this.browser?.close()
		this.front?.stop()
		await Promise.all([...this.running.keys()].map((name) => this.end(name)))
		this.push.stop()
		this.delivery?.stop()
		this.standInTracker?.stop()
		await this.model.stop()
		rmSync(this.home, { recursive: true, force: true })
	}
}

/** Where `what` is, once it stands still. While the page is drawn anew, nothing in it has a place. */
export async function placeOf(what: Locator) {
	let box = await what.boundingBox()
	return until(`${what} to stand still`, async () => {
		await Bun.sleep(100)
		const before = box
		box = await what.boundingBox()
		return box && before && box.x === before.x && box.y === before.y ? box : undefined
	})
}

/** Touches the middle of what has this name, as a finger does. A person waits until it stands still and is in sight. */
export async function touch(page: Page, role: Parameters<Page["getByRole"]>[0], name: string | RegExp) {
	await tap(page, page.locator("[data-rune-a11y]").getByRole(role, { name }).first(), name, role === "tab")
}

/** The same for words, such as those of a message that has buttons of its own in it. */
export async function touchWords(page: Page, words: string | RegExp) {
	await tap(page, page.locator("[data-rune-a11y]").getByText(words).first(), words, false)
}

async function tap(page: Page, found: Locator, name: string | RegExp, atBar: boolean) {
	await found.waitFor({ state: "attached" })
	const box = await placeOf(found)
	const { height } = page.viewportSize()!
	const bar = atBar ? height : height - 56
	if (box.y + box.height / 2 > bar) throw new Error(`${name} is out of sight, at ${box.y} of ${height}.`)
	await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2)
}

/** Everything that a screen reader finds. */
export const words = (page: Page) => page.locator("[data-rune-a11y]").evaluateAll((all) => all.map((one) => (one as HTMLElement).textContent + [...one.querySelectorAll("[aria-label]")].map((e) => e.getAttribute("aria-label")).join("\n")).join("\n"))
