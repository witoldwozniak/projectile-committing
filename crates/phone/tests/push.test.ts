// Notifications, sent to a stand-in for the push service and decrypted as a phone's browser does it (RFC 8291).

import { afterAll, afterEach, beforeAll, expect, setDefaultTimeout, test } from "bun:test"
import { createPublicKey, verify } from "node:crypto"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { World, until } from "./world.ts"

setDefaultTimeout(60_000)

let world: World
beforeAll(async () => {
	world = await World.start({ rules: [], otherwise: "words", title: "Lamps" })
})
afterAll(() => world?.stop())
// A phone that a failed test left behind would take what the next one is about.
const listening: { leave(): Promise<unknown> }[] = []
afterEach(() => Promise.all(listening.splice(0).map((phone) => phone.leave())))

const base64 = (bytes: ArrayBuffer | Uint8Array) => Buffer.from(bytes as Uint8Array).toString("base64url")
const letters = (text: string) => new TextEncoder().encode(text)

/** The keys that a browser makes for its subscription. */
async function browserKeys() {
	const pair = (await crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, ["deriveBits"])) as CryptoKeyPair
	return { pair, open: new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey)), auth: crypto.getRandomValues(new Uint8Array(16)) }
}

async function derive(salt: Uint8Array<ArrayBuffer>, secret: ArrayBuffer, info: Uint8Array<ArrayBuffer>, length: number) {
	const key = await crypto.subtle.importKey("raw", secret, "HKDF", false, ["deriveBits"])
	return crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt, info }, key, length * 8)
}

async function decrypted(keys: Awaited<ReturnType<typeof browserKeys>>, body: Uint8Array<ArrayBuffer>) {
	const [salt, theirs, sealed] = [body.slice(0, 16), body.slice(21, 21 + body[20]!), body.slice(21 + body[20]!)]
	const other = await crypto.subtle.importKey("raw", theirs, { name: "ECDH", namedCurve: "P-256" }, false, [])
	const shared = await crypto.subtle.deriveBits({ name: "ECDH", public: other }, keys.pair.privateKey, 256)
	const secret = await derive(keys.auth, shared, new Uint8Array([...letters("WebPush: info\0"), ...keys.open, ...theirs]), 32)
	const key = await crypto.subtle.importKey("raw", await derive(salt, secret, letters("Content-Encoding: aes128gcm\0"), 16), "AES-GCM", false, ["decrypt"])
	const iv = await derive(salt, secret, letters("Content-Encoding: nonce\0"), 12)
	const plain = new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv }, key, sealed))
	expect(plain.at(-1)).toBe(2)
	return JSON.parse(new TextDecoder().decode(plain.slice(0, -1)))
}

const page = () => ({ origin: new URL(world.direct).origin, "content-type": "application/json" })

async function phone(name: string) {
	const answer = await fetch(new URL("phone/pair", world.direct), { method: "POST", headers: page(), body: JSON.stringify({ code: world.code(), name }) })
	await world.keep()
	const signs = { cookie: answer.headers.get("set-cookie")!.split(";")[0]!, "x-projectile-phone": ((await answer.json()) as { secret: string }).secret }
	const keys = await browserKeys()
	const call = (method: string, body?: unknown) => fetch(new URL("phone/push", world.direct), { method, headers: { ...page(), ...signs }, body: JSON.stringify(body) })
	const made = { keys, signs, subscribe: (endpoint = `${world.push.url}/${name}`) => call("PUT", { endpoint, p256dh: base64(keys.open), auth: base64(keys.auth) }), leave: () => call("DELETE") }
	listening.push(made)
	return made
}

const waiting = async (session: string) => {
	const answer = (await (await world.opencode("GET", `/api/session/${session}/permission`)).json()) as { data: { id: string }[] }
	return answer.data[0]
}
const allow = (session: string, request: string) => world.opencode("POST", `/api/session/${session}/permission/${request}/reply`, { decision: "once" })
const to = (name: string) => world.push.got.filter((message) => message.path === `/${name}`)

test("a request that waits is told once, and one that was answered isn't", async () => {
	const first = await phone("first")
	expect((await first.subscribe()).status).toBe(200)

	const answered = await world.say("run")
	const soon = await until("the first request", () => waiting(answered))
	expect((await allow(answered, soon.id)).ok).toBe(true)
	// The program is stopped below while the service has the message and hasn't said so.
	world.push.late = 2_000
	const session = await world.say("run")
	const request = await until("the second request", () => waiting(session))

	const message = await until("the notification", () => to("first")[0])
	await world.unserve()
	world.push.late = 0
	const note = await decrypted(first.keys, message.body)
	expect(note).toEqual({
		about: `request/${request.id}`,
		title: "lighthouse: needs you",
		text: expect.stringContaining("Wants to run: "),
		opens: `request/${request.id}`,
	})
	expect(message.headers.get("content-encoding")).toBe("aes128gcm")
	expect(Buffer.from(message.body).toString("latin1")).not.toContain("lighthouse")

	// Neither time nor a restart sends it again, nor the one that was answered.
	await world.serve()
	await Bun.sleep(6_000)
	const told = to("first").map(async ({ body }) => (await decrypted(first.keys, body)).about)
	expect({ told: await Promise.all(told), answered: soon.id }).toEqual({ told: [`request/${request.id}`], answered: soon.id })
	await allow(session, request.id)
	await first.leave()
})

test("agents that write a lot are told of once, and whether a new phone is the user's isn't asked", async () => {
	const asked = await phone("asked")
	await asked.subscribe()
	const talk = { key: "talk between ses_a ses_b", kind: "question", title: "Agents write to each other a lot", text: "They set each other to work 20 times.", opens: { session: "ses_a" }, choices: [{ id: "go_on", label: "Let them continue" }, { id: "stop", label: "Stop" }] }
	world.delivery.ask({ ...talk, key: "phone 0123", title: "Is this device yours?" })
	// One that is answered at the computer within four seconds isn't told.
	world.delivery.ask({ ...talk, key: "talk from ses_c" })
	await Bun.sleep(1_000)
	world.delivery.settle("talk from ses_c")
	world.delivery.ask(talk)
	await until("the notification", () => to("asked").length > 0)
	await Bun.sleep(5_000)
	const told = await Promise.all(to("asked").map(({ body }) => decrypted(asked.keys, body)))
	expect(told).toEqual([{ about: expect.stringMatching(/^talk\/[0-9a-f]{32}$/), title: talk.title, text: talk.text, opens: "home" }])
	world.delivery.settle(talk.key)
	world.delivery.settle("phone 0123")
	await asked.leave()
})

test("the push service can check who sends", async () => {
	const signed = await phone("signed")
	await signed.subscribe()
	const session = await world.say("run")
	const request = await until("the request", () => waiting(session))
	const { headers } = await until("the notification", () => to("signed")[0])
	const [, token, key] = /^vapid t=(.+), k=(.+)$/.exec(headers.get("authorization")!)!
	const [head, claims, signature] = token!.split(".")
	const open = Buffer.from(key!, "base64url")
	const jwk = { kty: "EC", crv: "P-256", x: base64(open.subarray(1, 33)), y: base64(open.subarray(33)) }
	const checks = verify("sha256", Buffer.from(`${head}.${claims}`), { key: createPublicKey({ key: jwk, format: "jwk" }), dsaEncoding: "ieee-p1363" }, Buffer.from(signature!, "base64url"))
	expect(checks).toBe(true)
	const said = JSON.parse(Buffer.from(claims!, "base64url").toString())
	expect(said.aud).toBe(world.push.url)
	// The services refuse one that counts for more than a day.
	expect(said.exp - Date.now() / 1000).toBeWithin(60, 24 * 60 * 60)
	await allow(session, request.id)
	await signed.leave()
})

test("a phone that doesn't take notifications any more gets none, and a service that isn't known is never called", async () => {
	const gone = await phone("gone")
	// Two that are due at the same moment, and the service says it to the first.
	const sessions = [await world.say("run"), await world.say("run")]
	const requests = await Promise.all(sessions.map((session) => until("the request", () => waiting(session))))
	await gone.subscribe()
	world.push.answers.push(410)
	await until("the end of its subscription", () => world.log("phone").includes("gone doesn't take notifications any more"))
	expect(world.command("phones").text).toMatch(/^gone \(paired 0 days ago\)$/m)
	expect(to("gone").length).toBe(0)
	for (const [at, session] of sessions.entries()) await allow(session, requests[at]!.id)

	const other = await phone("other")
	for (const endpoint of ["https://example.com/x", `http://127.0.0.1:${new URL(world.direct).port}/phone/leave`, "file:///etc/passwd"]) {
		expect([endpoint, (await other.subscribe(endpoint)).status]).toEqual([endpoint, 400])
	}
})

test("a new phone is told to the one before it, which can remove it, and never the other way around", async () => {
	const before = await phone("before")
	await before.subscribe()
	const stranger = await phone("stranger")
	await stranger.subscribe()
	const note = await decrypted(before.keys, (await until("the notification", () => to("before")[0])).body)
	expect(note).toEqual({ about: expect.stringMatching(/^paired\/[0-9a-f]{32}$/), title: "stranger was paired", text: expect.stringContaining("remove it"), opens: "home" })
	const say = async (who: typeof before, id: string) => ((await (await fetch(new URL("phone/newer", world.direct), { method: "POST", headers: { ...page(), ...who.signs }, body: JSON.stringify({ id, stays: false }) })).json()) as { known: boolean }).known
	const state = async (who: typeof before) => (await fetch(new URL("phone/state", world.direct), { headers: who.signs })).json() as Promise<{ phone: string | null; newer: { id: string; name: string }[] }>
	const { newer } = await state(before)
	expect(newer.map(({ name }) => name)).toEqual(["stranger"])
	const file = JSON.parse(readFileSync(join(world.home, ".local/share/projectile-committing/phones.json"), "utf8")) as { id: string; name: string }[]
	const own = file.find(({ name }) => name === "before")!.id
	expect([(await state(stranger)).newer, await say(stranger, own)]).toEqual([[], false])
	expect((await state(before)).phone).toBe("before")
	expect(await say(before, newer[0]!.id)).toBe(true)
	expect([(await state(stranger)).phone, (await state(before)).newer]).toEqual([null, []])
	expect(to("stranger")).toEqual([])
})
