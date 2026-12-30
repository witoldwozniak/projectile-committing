import { afterAll, beforeAll, expect, test } from "bun:test"
import known from "./keys.json"
import { tryKey } from "./keys.ts"

const KEY = "sk-lamp-oil-4711"
let server: ReturnType<typeof Bun.serve>
const asked: { path: string; key: string | null; version: string | null }[] = []
beforeAll(() => {
	server = Bun.serve({
		port: 0,
		hostname: "127.0.0.1",
		async fetch(request) {
			const { pathname } = new URL(request.url)
			asked.push({ path: pathname, key: request.headers.get("x-key"), version: request.headers.get("version") })
			if (pathname === "/works") return Response.json({ data: [] })
			if (pathname === "/moved") return new Response(null, { status: 302, headers: { location: "/works" } })
			if (pathname === "/slow") await Bun.sleep(2000)
			const [, status, words] = pathname.split("/")
			return new Response(`${words} ${request.headers.get("x-key")}`, { status: Number(status) || 500 })
		},
	})
})
afterAll(() => server.stop(true))

const asks = (path: string) => [{ service: "lamps", url: `http://127.0.0.1:${server.port}/${path}`, header: "x-key", before: "Key ", more: { version: "1" }, wrong: [{ status: 401 }, { status: 400, says: "unknown-key" }], get: "https://lamps.example" }]

test("a key that the provider takes works, one that it doesn't know is wrong, and all else isn't tried", async () => {
	expect(await tryKey("lamps", KEY, asks("works"))).toEqual({ is: "works" })
	expect(asked.at(-1)).toEqual({ path: "/works", key: `Key ${KEY}`, version: "1" })
	for (const path of ["401/no", "400/unknown-key"]) expect(await tryKey("lamps", KEY, asks(path))).toEqual({ is: "wrong" })
	for (const path of ["400/bad-question", "403/not-yours", "429/later", "500/broken"]) expect(await tryKey("lamps", KEY, asks(path))).toEqual({ is: "not_tried", why: `The provider answered with ${path.slice(0, 3)}.` })
	expect(await tryKey("lamps", KEY, asks("slow"), 50)).toEqual({ is: "not_tried", why: "The provider couldn't be reached." })
	expect(await tryKey("others", KEY, asks("works"))).toMatchObject({ is: "not_tried" })
})

test("a key goes to nobody else, and one that can't be a key to nobody", async () => {
	const before = asked.length
	expect(await tryKey("lamps", KEY, asks("moved"))).toEqual({ is: "not_tried", why: "The provider couldn't be reached." })
	expect(asked.slice(before).map(({ path }) => path)).toEqual(["/moved"])
	for (const key of ["not a key", "käse", "a\nb"]) expect(await tryKey("lamps", key, asks("works"))).toEqual({ is: "wrong" })
	expect(asked.length).toBe(before + 1)
})

test("each provider of the list is asked over a safe line, and says where one gets a key", () => {
	for (const one of known) expect([one.service, one.url, one.get, one.wrong.length > 0]).toEqual([one.service, expect.stringMatching(/^https:/), expect.stringMatching(/^https:/), true])
})
