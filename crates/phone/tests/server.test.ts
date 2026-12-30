// The door to the computer: who gets in, and what is passed on. Behind the program is a real OpenCode server.

import { afterAll, beforeAll, expect, setDefaultTimeout, test } from "bun:test"
import { request } from "node:http"
import { type AddressInfo, connect, createServer } from "node:net"
import { existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { ACCESS, World, health, until } from "./world.ts"

setDefaultTimeout(60_000)

let world: World
beforeAll(async () => {
	world = await World.start({ rules: [], otherwise: "words" })
})
afterAll(() => world?.stop())

interface Answer {
	status: number
	text: string
	headers: Record<string, string | string[] | undefined>
}

/** Sends exactly these headers, which `fetch` doesn't. */
function send(to: string, method: string, path: string, headers: Record<string, string | string[]> = {}, body?: string): Promise<Answer> {
	return new Promise((done, failed) => {
		const { hostname, port } = new URL(to)
		const call = request({ hostname, port, method, path, headers: { ...(body !== undefined && { "content-length": String(Buffer.byteLength(body)) }), ...headers }, agent: false }, (answer) => {
			let text = ""
			answer.setEncoding("utf8").on("data", (piece) => (text += piece))
			answer.on("end", () => done({ status: answer.statusCode!, text, headers: answer.headers }))
			answer.on("error", failed)
		})
		call.on("error", failed)
		call.end(body)
	})
}

/** The headers of our own page, as a browser sends them. */
const page = (origin: string) => ({ origin, "sec-fetch-site": "same-origin", "content-type": "application/json" })
const origin = () => new URL(world.url).origin
const own = () => new URL(world.direct).origin

const pair = (code: string, headers: Record<string, string> = page(own())) => send(world.direct, "POST", "/phone/pair", headers, JSON.stringify({ code, name: "Test phone" }))

async function paired(name = "Test phone") {
	const answer = await send(world.direct, "POST", "/phone/pair", page(own()), JSON.stringify({ code: world.code(), name }))
	expect(answer.status).toBe(200)
	const cookie = String(answer.headers["set-cookie"])
	const { phone, secret } = JSON.parse(answer.text) as { phone: string; secret: string }
	expect(await world.keep()).toBe(phone)
	const only = cookie.split(";")[0]!
	return { cookie: only, whole: cookie, name: phone, secret, signs: { cookie: only, "x-projectile-phone": secret } }
}

test("nobody gets in without pairing, whatever a server in front says about them", async () => {
	const signedIn = { "remote-user": "owner", "x-forwarded-user": "owner", "tailscale-user-login": "owner", authorization: `Basic ${btoa("opencode:test")}` }
	for (const path of ["/api/session", "/api/project", "/api/event", "/v1/records", "/phone/settings", "/phone/colors", "/phone/questions", "/anything"]) {
		const cookies = ["", "projectile-phone=", "projectile-phone=owner", `projectile-phone=${"0".repeat(64)}`]
		for (const cookie of cookies) {
			const answer = await send(world.direct, "GET", path, { ...signedIn, cookie })
			expect([path, cookie, answer.status]).toEqual([path, cookie, 401])
			expect(JSON.parse(answer.text)._tag).toBe("UnauthorizedError")
		}
		// The stand-in for the user's server adds that the user is signed in.
		expect((await send(world.url, "GET", `/committing${path}`)).status).toBe(401)
	}
	const write = await send(world.url, "POST", "/committing/api/session", page(origin()), "{}")
	expect(write.status).toBe(401)
	expect(JSON.parse((await send(world.direct, "GET", "/phone/state")).text).phone).toBeNull()
})

test("a code works once, and a wrong one says no more than that", async () => {
	const code = world.code()
	const wrong = await pair("AAAA-AAAA")
	expect(wrong.status).toBe(403)
	expect((await pair(code.toLowerCase())).status).toBe(200)
	const again = await pair(code)
	expect([again.status, again.text]).toEqual([wrong.status, wrong.text])
	const late = world.code()
	for (let tries = 0; tries < 5; tries++) expect((await pair("AAAA-AAAA")).status).toBe(403)
	expect((await pair(late)).status).toBe(403)
})

test("the cookie stays with our own page", async () => {
	const { whole } = await paired()
	for (const part of ["HttpOnly", "Secure", "SameSite=Strict", "Path=/;"]) expect(whole).toContain(part)
	const through = await send(world.url, "POST", "/committing/phone/pair", page(origin()), JSON.stringify({ code: world.code(), name: "x" }))
	expect(String(through.headers["set-cookie"])).toContain("Path=/committing/;")
})

test("another program on the computer gets the cookie, and can do nothing with it", async () => {
	const phone = await world.paired()
	// Browsers send a cookie to every port of the same name, so also to a server that an agent started.
	let got = ""
	const other = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: (request) => ((got = request.headers.get("cookie") ?? got), new Response("Hello")) })
	const page = await phone.context.newPage()
	await page.goto(`http://localhost:${other.port}/committing/`)
	expect(got).toMatch(/^projectile-phone=[0-9a-f]{64}$/)
	expect(await page.evaluate(() => Object.keys(localStorage))).toEqual([])
	const secret = (await phone.page.evaluate(() => localStorage.getItem("projectile-committing/secret")))!
	const headers = { cookie: got, "sec-fetch-site": "same-origin", origin: own(), "content-type": "application/json" }
	for (const more of [{}, { "x-projectile-phone": "" }, { "x-projectile-phone": got.split("=")[1]! }] as Record<string, string>[]) {
		for (const path of ["/api/session", "/api/event", "/v1/records", "/phone/settings", "/phone/colors"]) expect([path, (await send(world.direct, "GET", path, { ...headers, ...more })).status]).toEqual([path, 401])
		expect((await send(world.direct, "POST", "/phone/leave", { ...headers, ...more }, "{}")).status).toBe(401)
		expect(JSON.parse((await send(world.direct, "GET", "/phone/state", { ...headers, ...more })).text).phone).toBeNull()
	}
	// The other secret alone opens nothing either, and both do.
	expect((await send(world.direct, "GET", "/api/session", { "x-projectile-phone": secret })).status).toBe(401)
	expect((await send(world.direct, "GET", "/api/session", { cookie: got, "x-projectile-phone": secret })).status).toBe(200)
	await phone.context.close()
	await other.stop(true)
})

test("a new phone sees and does nothing until the user says on the computer that it's theirs", async () => {
	const answer = await pair(world.code())
	const signs = { cookie: String(answer.headers["set-cookie"]).split(";")[0]!, "x-projectile-phone": JSON.parse(answer.text).secret as string }
	const { phone } = JSON.parse(answer.text) as { phone: string }
	const ask = (method: string, path: string) => send(world.direct, method, path, { ...signs, ...page(own()) }, method === "GET" ? undefined : "{}")
	const calls = [["GET", "/api/session"], ["GET", "/api/event"], ["POST", "/api/session"], ["GET", "/v1/records"], ["GET", "/phone/settings"], ["GET", "/phone/limits"], ["GET", "/phone/colors"], ["GET", "/phone/questions"], ["POST", "/phone/questions"], ["PUT", "/phone/push"], ["POST", "/phone/newer"], ["POST", "/phone/leave"]] as const
	for (const [method, path] of calls) expect([path, (await ask(method, path)).status, (await ask(method, path)).text]).toEqual([path, 403, expect.stringContaining("Say on the computer")])
	expect(JSON.parse((await ask("GET", "/phone/state")).text)).toMatchObject({ phone, waits: true, newer: [] })
	expect(world.command("phones").text).toContain(`${phone} (paired 0 days ago, can do nothing until you say that it's yours)`)
	expect(await world.keep()).toBe(phone)
	expect((await ask("GET", "/api/session")).status).toBe(200)
	expect(JSON.parse((await ask("GET", "/phone/state")).text)).toMatchObject({ phone, waits: false })
	// The user can take it back there, and no command lets a phone in.
	const { id } = world.delivery.told.at(-1)!
	expect(await world.delivery.say("remove", id)).toEqual({ removed: true })
	expect([(await ask("GET", "/api/session")).status, await world.delivery.say("keep", id)]).toEqual([401, { kept: false }])
	expect(world.command("keep", phone).ok).toBe(false)
	world.delivery.stop()
	expect(world.command("pair").text).toContain("Open the app first.")
	world.deliver()
})

test("of what the window keeps, a phone gets only the colors of projects that OpenCode has", async () => {
	const { signs } = await paired("Painter")
	const colors = async () => {
		const answer = await send(world.direct, "GET", "/phone/colors", { ...signs, ...page(own()) })
		return [answer.status, JSON.parse(answer.text)]
	}
	await world.say("Hello")
	expect(await colors()).toEqual([200, {}])
	const folder = join(world.home, ".config/projectile-committing")
	mkdirSync(folder, { recursive: true })
	const file = join(folder, "window.json")
	const typed = "a secret that was typed and not sent"
	writeFileSync(file, JSON.stringify({ projects: { colors: { [world.project]: 5, "/elsewhere": 2 }, read: { typed: 1 } }, "text-box": { typed } }))
	await until("the color", async () => JSON.stringify(await colors()) === JSON.stringify([200, { [world.project]: 5 }]))
	writeFileSync(file, JSON.stringify({ projects: { colors: typed } }))
	const [status, why] = await colors()
	expect([status, why.message]).toEqual([500, "The colors of the projects can't be read on the computer."])
	expect(world.log("phone")).toContain("window.json has a mistake in line 1, column")
	expect(world.log("phone")).not.toContain(typed)
	rmSync(file)
})

test("a phone answers whether agents that write a lot go on, and nothing else that the program that delivers asks", async () => {
	const { signs } = await paired("Answers")
	const examples = JSON.parse(readFileSync(join(import.meta.dir, "../../delivery/format/told.json"), "utf8")) as { note?: any }[]
	const talk = examples.find(({ note }) => note?.choices)!.note
	const stranger = { key: "phone 0123abcd", kind: "question", title: "Is this device yours?", text: "It waits.", opens: "home", choices: [{ id: "remove", label: "Remove it" }, { id: "keep", label: "It's mine" }] }
	const ask = async (method: string, body?: unknown, headers: Record<string, string> = { ...signs, ...page(own()) }) => {
		const answer = await send(world.direct, method, "/phone/questions", headers, body === undefined ? undefined : JSON.stringify(body))
		return [answer.status, JSON.parse(answer.text)] as [number, any]
	}
	const open = async () => (await ask("GET"))[1].questions as { id: string; text: string }[]
	world.delivery.ask(stranger)
	world.delivery.ask(talk)
	const [question] = await until("the question", async () => ((await open()).length > 0 ? open() : undefined))
	expect(await open()).toEqual([{ id: expect.stringMatching(/^[0-9a-f]{32}$/), title: talk.title, text: talk.text, session: "ses_harbor" } as any])

	// Neither the stranger's phone nor any other answer, whatever it is called.
	const { id } = question!
	for (const [body, status] of [
		[{ id: stranger.key, answer: "keep" }, 400],
		[{ id: stranger.key, answer: "go_on" }, 200],
		[{ id: "0123abcd", answer: "go_on" }, 200],
		[{ id: talk.key, answer: "go_on" }, 200],
		[{ id, answer: "keep" }, 400],
		[{ id, answer: "go_on\"}}\n{\"chose\":{\"key\":\"phone 0123abcd\",\"choice\":\"keep" }, 400],
		[{ id: [id], answer: "stop" }, 400],
		[{ id }, 400],
		[[], 400],
	] as [any, number][]) {
		const [got, said] = await ask("POST", body)
		expect([body, got, said.open]).toEqual([body, status, status === 200 ? false : undefined])
	}
	// Another website, a page without the secret and nobody at all.
	expect((await ask("POST", { id, answer: "stop" }, { ...signs, ...page("https://a.example") }))[0]).toBe(403)
	expect((await ask("POST", { id, answer: "stop" }, { cookie: signs.cookie, ...page(own()) }))[0]).toBe(401)
	expect((await ask("POST", { id, answer: "stop" }, signs))[0]).toBe(403)
	expect(world.delivery.chose).toEqual([])

	// What else stands beside an answer goes nowhere. The first one counts.
	expect(await ask("POST", { id, answer: "stop", key: stranger.key, chose: { key: stranger.key, choice: "keep" } })).toEqual([200, { open: true }])
	expect(await ask("POST", { id, answer: "go_on" })).toEqual([200, { open: false }])
	await until("the answer", () => world.delivery.chose.length > 0)
	expect(world.delivery.chose).toEqual([{ key: talk.key, choice: "stop" }])
	expect(await open()).toEqual([])

	// Without that program there is nothing to answer, and it asks again when it is back.
	world.delivery.ask(talk)
	const [again] = await until("the question again", async () => ((await open()).length > 0 ? open() : undefined))
	expect(again!.id).not.toBe(id)
	world.delivery.stop()
	await until("nothing", async () => (await open()).length === 0)
	expect((await ask("POST", { id: again!.id, answer: "stop" }))[1]).toEqual({ open: false })
	world.deliver()
})

test("the program does nothing for a command of an agent", async () => {
	const { name } = await paired("Mine")
	const before = world.command("phones").text
	const agents: Record<string, string>[] = [{ OPENCODE: "1" }, { PATH: `/tmp/projectile-committing-shells-1-a/never-b:${process.env.PATH}` }]
	for (const agent of agents) {
		for (const args of [["pair"], ["phones"], ["remove", name], ["serve"], ["setup", "--address", "https://a.example/"]]) {
			const { ok, text } = world.commandWith(agent, ...args)
			expect([args, ok, text]).toEqual([args, false, expect.stringContaining("Agents may not use this program")])
		}
	}
	expect(world.command("phones").text).toBe(before)
})

test("the server in front may keep its path in the requests or take it out", async () => {
	const { signs } = await paired()
	for (const keeps of [true, false]) {
		world.front.keepsPath = keeps
		expect((await send(world.url, "GET", "/committing/")).text).toContain("Projectile Committing")
		expect((await send(world.url, "GET", "/committing/api/project", { ...signs })).status).toBe(200)
		expect((await send(world.url, "GET", "/committing/api/pty", { ...signs })).status).toBe(403)
	}
})

test("another website can't use the phone's cookie", async () => {
	const { signs } = await paired()
	const ask = (headers: Record<string, string>, method = "GET", path = "/api/project") => send(world.direct, method, path, { ...signs, ...headers }, method === "GET" ? undefined : "{}")
	expect((await ask({})).status).toBe(200)
	expect((await ask(page(own()))).status).toBe(200)
	for (const site of ["https://evil.example", "null", `${own()}.evil.example`, own().replace("http:", "https:")]) {
		expect([site, (await ask({ origin: site })).status]).toEqual([site, 403])
		expect([site, (await ask({ ...page(site) }, "POST", "/phone/leave")).status]).toEqual([site, 403])
	}
	for (const site of ["cross-site", "same-site", "none"]) expect((await ask({ "sec-fetch-site": site })).status).toBe(403)
	// Every browser names the page when something is changed.
	expect((await ask({}, "POST", "/phone/leave")).status).toBe(403)
	const evil = await pair(world.code(), page("https://evil.example"))
	expect(evil.status).toBe(403)
	const answer = await ask({ origin: own() })
	expect(Object.keys(answer.headers).filter((name) => name.startsWith("access-control"))).toEqual([])
})

test("a name that somebody points at this computer doesn't count", async () => {
	const { signs } = await paired()
	for (const host of ["evil.example", "evil.example:80", "127.0.0.1.evil.example"]) {
		expect([host, (await send(world.direct, "GET", "/api/project", { ...signs, host })).status]).toEqual([host, 421])
		expect((await send(world.direct, "GET", "/", { host })).status).toBe(421)
	}
})

test("no WebSocket is opened, from our page or another", async () => {
	const { signs } = await paired()
	const upgrade = { ...signs, connection: "Upgrade", upgrade: "websocket", "sec-websocket-version": "13", "sec-websocket-key": btoa("0123456789abcdef") }
	for (const site of ["https://evil.example", own()]) {
		for (const path of ["/api/event", "/api/pty/pty_1/connect"]) {
			expect((await send(world.direct, "GET", path, { ...upgrade, origin: site })).status).toBe(403)
		}
	}
})

test("only what the phone needs is passed on", async () => {
	const { signs } = await paired()
	const ask = (method: string, path: string, body?: unknown) => send(world.direct, method, path, { ...signs, ...page(own()) }, body === undefined ? undefined : JSON.stringify(body))
	const session = await world.say("Hello")
	expect((await ask("GET", `/api/session/${session}/message?limit=80&order=desc`)).status).toBe(200)
	const refused: [string, string, unknown?][] = [
		["POST", `/api/session/${session}/shell`, { command: "touch stolen" }],
		["POST", "/api/pty", {}],
		["GET", "/api/credential"],
		["GET", `/api/session/${session}/../../pty`],
		["GET", `/api/session/%2e%2e/pty`],
		["POST", "/mcp", {}],
		["DELETE", `/api/session/${session}`],
		["POST", "/api/experimental/fs/write?path=x", {}],
		// Going back can change files.
		["POST", `/api/session/${session}/revert/stage`, { messageID: "msg_1", files: false }],
		["DELETE", `/api/session/${session}/revert`],
	]
	for (const [method, path, body] of refused) expect([path, (await ask(method, path, body)).status]).toEqual([path, 403])
	expect(existsSync(join(world.project, "stolen"))).toBe(false)

	// OpenCode would read the file and put what is in it into the conversation, which the phone can read.
	const secret = join(world.home, "secret.txt")
	writeFileSync(secret, "a-secret-of-the-user")
	for (const uri of [`file://${secret}`, `FILE://${secret}`, secret, ` file://${secret}`, "media:1", "https://example.com/", undefined]) {
		for (const call of ["prompt", "command"]) {
			const files = [{ uri: "data:text/plain;base64,aGk=", name: "ok.txt" }, { uri, name: "x.txt" }]
			expect([call, uri, (await ask("POST", `/api/session/${session}/${call}`, { name: "report", text: "Look", files })).status]).toEqual([call, uri, 403])
		}
	}
	expect((await ask("POST", `/api/session/${session}/prompt`, { text: "Look", files: `file://${secret}` })).status).toBe(403)
	const whole64 = [{ uri: `data:text/plain;base64,${btoa("Lit since 1870")}`, name: "lamp.txt" }]
	expect((await ask("POST", `/api/session/${session}/prompt`, { text: "Look", files: whole64 })).status).toBe(200)
	const talk = await until("the message with a file", async () => {
		const { text } = await ask("GET", `/api/session/${session}/message?limit=80&order=desc`)
		return text.includes("lamp.txt") ? text : undefined
	})
	expect(talk).not.toContain(btoa("a-secret-of-the-user"))

	const inside = encodeURIComponent(world.project)
	expect((await ask("GET", `/api/agent?location%5Bdirectory%5D=${inside}`)).status).toBe(200)
	expect((await ask("GET", "/api/agent?location%5Bdirectory%5D=%2Fetc")).status).toBe(403)
	expect((await ask("POST", "/api/session", { location: { directory: "/etc" } })).status).toBe(403)
	expect((await ask("POST", "/api/session", {})).status).toBe(403)
	expect((await ask("POST", "/api/session", { location: { directory: world.project, workspaceID: "x" } })).status).toBe(403)
	// A new worktree is made of a checkout that OpenCode knows, and nothing else in the call names a place.
	for (const body of [{ from: "/etc" }, {}, { from: world.project, directory: "/etc" }]) expect([body, (await ask("POST", "/api/worktree", { projectID: "x", ...body })).status]).toEqual([body, 403])
	// A call for files says which folder it means: OpenCode would take the one that it was started in.
	for (const path of ["/api/fs/list", "/api/fs/find?query=lamp", "/api/fs/read/notes.md", "/api/vcs/diff?mode=working", "/api/vcs"]) expect([path, (await ask("GET", path)).status]).toEqual([path, 403])
	expect((await ask("POST", "/api/rpc/projectile-committing.setups/repository", { input: {} })).status).toBe(403)
	// Without these a folder where nothing changed would show an error.
	for (const path of ["/api/vcs/diff?mode=working&", "/api/vcs?"]) expect([path, (await ask("GET", `${path}location%5Bdirectory%5D=${inside}`)).status]).toEqual([path, 200])
	expect((await ask("POST", `/api/rpc/projectile-committing.setups/repository?location%5Bdirectory%5D=${inside}`, { input: {} })).status).not.toBe(403)
	expect((await ask("POST", "/api/experimental/fs/watch", { path: "notes.md" })).status).toBe(403)
	// Nor does it open a web page or a terminal on the computer.
	const show = (item: unknown) => ask("POST", `/api/rpc/command-center.canvas/show?location%5Bdirectory%5D=${inside}`, { input: { session, item, beside: false } })
	expect((await show({ kind: "file", path: "notes.md" })).status).toBe(200)
	for (const item of [{ kind: "web", address: "https://example.com" }, { kind: "terminal", name: "sh" }]) expect([item, (await show(item)).status]).toEqual([item, 403])

	const config = await ask("GET", `/api/config?location%5Bdirectory%5D=${inside}`)
	// The adapter works out from these what a session may do. One that is missing would give it more rights.
	const rules = (all: any[]) => all.map(({ type, path, info }) => ({ type, path, model: info?.model, all: info?.permissions, agents: Object.entries(info?.agents ?? {}).map(([id, agent]: any) => [id, agent.disabled, agent.permissions]) }))
	const whole = (await (await world.opencode("GET", `/api/config?location%5Bdirectory%5D=${inside}`)).json()) as any[]
	expect(rules(whole).some(({ agents }) => agents.length > 0)).toBe(true)
	expect(rules(JSON.parse(config.text))).toEqual(rules(whole))
	const list = (path: string) => ask("GET", `/api/fs/list?location%5Bdirectory%5D=${inside}&path=${encodeURIComponent(path)}`)
	const settings = whole.filter(({ type }) => type === "directory").map(({ path }) => path as string)
	for (const above of [world.home, "/", ...settings]) expect([above, (await list(above)).status]).toEqual([above, 200])
	for (const other of ["/etc", "/root/.ssh", `${world.home}/.local`, `${world.project}/../../etc`]) expect([other, (await list(other)).status]).toEqual([other, 403])
	expect(config.text).not.toContain("a-key-that-stays-here")
	const provider = await ask("GET", `/api/provider?location%5Bdirectory%5D=${inside}`)
	expect(provider.text).toContain("Stand-in")
	expect(provider.text).not.toContain("a-key-that-stays-here")
})

test("an answer can't run as a page of ours", async () => {
	const { signs } = await paired()
	const answer = await send(world.direct, "GET", "/api/project", { ...signs })
	expect(answer.headers["content-security-policy"]).toContain("sandbox")
	expect(answer.headers["x-content-type-options"]).toBe("nosniff")
	expect(answer.headers["cache-control"]).toBe("no-store")
	const first = await send(world.direct, "GET", "/")
	expect(first.headers["content-security-policy"]).toContain("frame-ancestors 'none'")
})

test("a removed phone is out at once, also from what it still has open", async () => {
	const { signs, name } = await paired("Lost phone")
	const stays = await paired("Kept phone")
	const { hostname, port } = new URL(world.direct)
	const listen = (signs: Record<string, string>) => {
		const heard = { text: "", closed: false }
		const socket = connect(Number(port), hostname)
		socket.write(`GET /api/event HTTP/1.1\r\nhost: ${hostname}:${port}\r\n${Object.entries(signs).map((one) => one.join(": ")).join("\r\n")}\r\nconnection: close\r\n\r\n`)
		socket.on("data", (piece) => (heard.text += piece)).on("close", () => (heard.closed = true)).on("error", () => {})
		return { heard, socket }
	}
	const [lost, kept] = [listen(signs), listen(stays.signs)]
	await until("both streams", () => lost.heard.text.includes("server.connected") && kept.heard.text.includes("server.connected"))
	expect(world.command("phones").text).toContain("Lost phone")
	expect(world.command("remove", name).ok).toBe(true)
	await until("the end of its stream", () => lost.heard.closed, 2_000)
	expect(kept.heard.closed).toBe(false)
	kept.socket.destroy()
	expect((await send(world.direct, "GET", "/api/project", { ...signs })).status).toBe(401)
	expect((await send(world.url, "GET", "/committing/api/project", { ...signs })).status).toBe(401)
	expect((await send(world.direct, "GET", "/api/project", stays.signs)).status).toBe(200)
	expect(world.command("phones").text).not.toContain("Lost phone")
	expect(world.command("remove", name).ok).toBe(false)
})

test("the program listens on this computer only, and its files are the user's", async () => {
	const port = Number(new URL(world.direct).port).toString(16).toUpperCase().padStart(4, "0")
	const sockets = ["/proc/net/tcp", "/proc/net/tcp6"].filter(existsSync).flatMap((file) => readFileSync(file, "utf8").split("\n"))
	// Those in the state 0A listen. 127.0.0.1 stands there backwards.
	const listening = sockets.map((line) => line.trim().split(/\s+/)).filter((line) => line[1]?.endsWith(`:${port}`) && line[3] === "0A")
	expect(listening.map((line) => line[1])).toEqual([`0100007F:${port}`])
	const { cookie, secret } = await paired()
	const data = join(world.home, ".local/share/projectile-committing")
	for (const file of ["phones.json", "phone.sock", "phone-push-key.json"]) expect([file, statSync(join(data, file)).mode & 0o077]).toEqual([file, 0])
	const kept = readFileSync(join(data, "phones.json"), "utf8")
	for (const shown of [cookie.split("=")[1]!, secret]) expect(kept).not.toContain(shown)
})

test("the tracker gets the window's token, nothing of the browser's, and only after it proved who it is", async () => {
	const { signs } = await paired()
	const signed: Request[] = []
	let honest = false
	const tracker = Bun.serve({
		hostname: "127.0.0.1",
		port: 0,
		fetch(request) {
			if (request.headers.has("authorization")) signed.push(request.clone() as Request)
			const url = new URL(request.url)
			if (url.pathname !== "/v1/health") return Response.json({ revision: 0, records: [] })
			return honest ? health(url) : Response.json({ program: "projectile-committing-tracker", format: 1, history: "history_1", proof: "00".repeat(32) })
		},
	})
	const file = join(world.home, ".local/share/projectile-committing/tracker.json")
	const list = () => send(world.direct, "GET", "/v1/records?kind=task", { ...signs, ...page(own()) })
	const none = await list()
	expect([none.status, JSON.parse(none.text).message]).toEqual([502, "The part of the app that keeps tasks isn't running on the computer."])
	writeFileSync(file, JSON.stringify({ url: `http://127.0.0.1:${tracker.port}`, ...ACCESS }))

	const stranger = await list()
	expect(stranger.status).toBe(502)
	expect(JSON.parse(stranger.text).message).toContain("Another program answers in place of the part of the app that keeps tasks.")
	expect(signed).toEqual([])

	honest = true
	expect((await list()).status).toBe(200)
	const [asked] = signed.filter((request) => new URL(request.url).search === "?kind=task")
	const { headers } = asked!
	expect([headers.get("authorization"), headers.get("origin"), headers.get("cookie")]).toEqual([`Bearer ${ACCESS.tokens.window}`, null, null])
	await tracker.stop(true)
	rmSync(file)
})

test("a change is said to be unsure when the tracker goes away in the middle of it, and a stream ends with the phone", async () => {
	const { signs, name } = await paired()
	const stream = "GET /v1/changes?after=0"
	const tracker = createServer((socket) => {
		socket.on("error", () => {})
		socket.on("data", async (data) => {
			const head = data.toString()
			const path = head.split(" ")[1]!
			if (path.startsWith("/v1/health")) {
				const text = await health(new URL(path, `http://127.0.0.1:${port}`)).text()
				return socket.write(`HTTP/1.1 200 OK\r\ncontent-length: ${text.length}\r\n\r\n${text}`)
			}
			if (!head.startsWith(stream)) return socket.destroy()
			socket.write("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n: here\n\n")
		})
	})
	await new Promise<void>((done) => tracker.listen(0, "127.0.0.1", done))
	const { port } = tracker.address() as AddressInfo
	const file = join(world.home, ".local/share/projectile-committing/tracker.json")
	writeFileSync(file, JSON.stringify({ url: `http://127.0.0.1:${port}`, ...ACCESS }))
	const change = await send(world.direct, "PUT", "/v1/records/issue_1", { ...signs, ...page(own()) }, "{}")
	expect([change.status, JSON.parse(change.text).error]).toEqual([502, "unsure"])

	const open = await fetch(`${world.direct}/v1/changes?after=0`, { headers: { ...signs } })
	const reader = open.body!.getReader()
	expect(new TextDecoder().decode((await reader.read()).value)).toContain(": here")
	const start = Date.now()
	expect(world.command("remove", name).ok).toBe(true)
	for (;;) {
		const { done } = await reader.read().catch(() => ({ done: true }))
		if (done) break
	}
	expect(Date.now() - start).toBeLessThan(2000)
	tracker.close()
	rmSync(file)
})

test("a large or a slow request doesn't hold the program up", async () => {
	const big = await send(world.direct, "POST", "/phone/pair", page(own()), JSON.stringify({ code: "x".repeat(20_000), name: "x" }))
	expect(big.status).toBe(413)
	const twice = await send(world.direct, "GET", "/api/project", { host: ["127.0.0.1", "evil.example"] as string[] }).catch(() => ({ status: 400 }))
	expect([400, 421]).toContain(twice.status)
	expect((await send(world.direct, "GET", "/phone/state")).status).toBe(200)
})

test("what was set up is used by a start without options, from any folder", async () => {
	const file = join(world.home, ".local/share/projectile-committing/phone-serve.json")
	await world.unserve()
	expect(world.command("serve").text).toContain("Run `setup` first")
	const wrong = world.command("setup", "--address", world.url, "--page", "/nowhere")
	expect([wrong.ok, existsSync(file)]).toEqual([false, false])
	expect(world.command("setup", ...world.options()).text).toContain(`The phone opens ${world.url}`)
	expect(statSync(file).mode & 0o077).toBe(0)
	await world.serve([])
	const { signs } = await paired()
	expect((await send(world.url, "GET", "/committing/api/project", signs)).status).toBe(200)
	rmSync(file)
	await world.unserve()
	await world.serve()
})

test("killed at any moment, it knows afterwards what it has answered", async () => {
	const signs = async () => {
		const answer = await pair(world.code())
		const { secret } = JSON.parse(answer.text) as { secret: string }
		const { id } = await world.newest()
		const headers = { cookie: String(answer.headers["set-cookie"]).split(";")[0]!, "x-projectile-phone": secret }
		return { id, status: async () => (await send(world.direct, "GET", "/api/project", headers)).status }
	}
	const seen = new Set<string>()
	for (let round = 0; round < 16; round++) {
		const what = round % 2 ? "keep" : "remove"
		const phone = await signs()
		expect(await phone.status()).toBe(403)
		const said = world.delivery.say(what, phone.id).catch(() => undefined)
		await Bun.sleep(Math.floor(round / 2) * 0.5)
		await world.unserve("SIGKILL")
		const answer = await said
		await world.serve()
		const status = await phone.status()
		seen.add(`${what} ${answer ? "answered" : "cut off"} ${status}`)
		// What was answered holds. Without an answer it's done or it isn't, and then saying it again does it.
		const done = what === "keep" ? 200 : 401
		if (answer) expect([what, answer, status]).toEqual([what, what === "keep" ? { kept: true } : { removed: true }, done])
		else expect([403, done]).toContain(status)
		expect(await world.delivery.say(what, phone.id)).toEqual(what === "keep" ? { kept: true } : { removed: status !== 401 })
		expect(await phone.status()).toBe(done)
		if (what === "keep") await world.delivery.say("remove", phone.id)
	}
	// Otherwise it was always killed too early or too late.
	expect([...seen].some((one) => one.includes("answered")) && [...seen].some((one) => one.includes("cut off"))).toBe(true)
}, 120_000)
