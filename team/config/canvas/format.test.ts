// The examples in format/display, tried in their order on OpenCode itself. The window's tests read the same files.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, mkdirSync, readFileSync, utimesSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { TestServer } from "../test-server.ts"

let server: TestServer

beforeAll(async () => {
	server = await TestServer.start()
	mkdirSync(join(server.home, "docs"))
	for (const file of ["guide", "rooms"]) writeFileSync(join(server.home, `docs/${file}.md`), `# ${file}`)
	writeFileSync(join(server.home, "docs/map.svg"), "<svg/>")
	mkdirSync(join(server.home, ".projectile/new"), { recursive: true })
	writeFileSync(join(server.home, ".projectile/new/Document.md"), "# Lamps")
	writeFileSync(join(server.home, ".projectile/new/Lamps 2.md"), "# Lamps")
	const thrown = join(server.home, ".projectile/trash/2099-12-31-0a1b2c3d4e5f")
	mkdirSync(thrown, { recursive: true })
	writeFileSync(join(thrown, "file"), "# Lamps")
	const made = { directory: server.home, home: server.home, path: ".projectile/new/Lamps.md", session: "ses_gone" }
	writeFileSync(join(thrown, "about.json"), JSON.stringify({ ...made, at: 1_800_000_000_000 }))
}, 40_000)
afterAll(() => server?.stop())

test("the plugin answers as the format says", async () => {
	for (const name of ["read", "show", "show-tab", "show-beside", "resize", "open", "typing", "typing-tab", "beside", "close", "show-terminal", "terminal", "share", "share-keep", "share-stop", "move", "keep", "trash", "told", "back", "refused"]) {
		const { request, response } = await Bun.file(join(import.meta.dir, `../../../format/display/${name}.json`)).json()
		const path = request.path.replace(/^\/api\//, "").replace(encodeURIComponent("/work/lighthouse"), encodeURIComponent(server.home))
		const answer = await server.call(request.method, path, request.body)
		const text = (await answer.text()).replaceAll(server.home, "/work/lighthouse")
		expect({ name, status: answer.status, body: JSON.parse(text) }).toMatchObject({ name, ...response })
	}
})

test("what was made can be opened again, as the format says", async () => {
	const { request, response } = await Bun.file(join(import.meta.dir, "../../../format/display/recent.json")).json()
	const folder = join(server.home, "harbor")
	for (const { path, changed } of response.body.output.files) {
		mkdirSync(join(folder, path, ".."), { recursive: true })
		writeFileSync(join(folder, path), "{}")
		utimesSync(join(folder, path), changed / 1000, changed / 1000)
	}
	writeFileSync(join(folder, "README.md"), "# Harbor")
	const path = request.path.replace(/^\/api\//, "").replace(encodeURIComponent("/work/lighthouse"), encodeURIComponent(folder))
	for (let tries = 0; ; tries++) {
		const answer = await server.call(request.method, path, request.body)
		const got = { status: answer.status, body: (await answer.json()) as any }
		// The plugin of another folder comes a moment later, and the search can take longer than an answer.
		if (tries < 50 && (got.status !== 200 || got.body.output.looking)) await Bun.sleep(100)
		else return expect(got).toEqual(response)
	}
})

test("a folder is made, a file in it gets another name with its tab, and both go to the trash and back", async () => {
	const call = async (name: string) => {
		const { request, response } = await Bun.file(join(import.meta.dir, `../../../format/display/${name}.json`)).json()
		const answer = await server.call("POST", request.path.replace(/^\/api\//, "").replace(encodeURIComponent("/work/lighthouse"), encodeURIComponent(server.home)), request.body)
		return { answer: { status: answer.status, body: await answer.json() }, response }
	}
	const canvas = async (method: string, input: object) => (await server.call("POST", `rpc/command-center.canvas/${method}?location%5Bdirectory%5D=${encodeURIComponent(server.home)}`, { input })).json()
	const made = await call("folder")
	expect(made.answer).toEqual(made.response)
	writeFileSync(join(server.home, "docs/bells/ring.md"), "Ding")
	await canvas("show", { session: "ses_lighthouse", item: { kind: "file", path: "docs/bells/ring.md" }, beside: false })
	const renamed = await call("rename")
	expect(renamed.answer).toEqual(renamed.response)
	expect(JSON.stringify(await canvas("read", { session: "ses_lighthouse" }))).toContain('"docs/bells/ding.md"')
	const { answer } = await call("delete")
	expect(existsSync(join(server.home, "docs/bells"))).toBe(false)
	const { id } = answer.body.output
	expect(await canvas("back", { session: "ses_lighthouse", id })).toEqual({ output: { path: "docs/bells" } })
	expect(readFileSync(join(server.home, "docs/bells/ding.md"), "utf8")).toBe("Ding")
})

test("what is taken back is in the trash under the name that comes back", async () => {
	const { request, response } = await Bun.file(join(import.meta.dir, "../../../format/display/discard.json")).json()
	const git = (...words: string[]) => expect(Bun.spawnSync(["git", "-c", "user.name=A", "-c", "user.email=a@example.com", ...words], { cwd: server.home }).exitCode).toBe(0)
	const lamp = join(server.home, "src/lamp.rs")
	mkdirSync(join(server.home, "src"))
	writeFileSync(lamp, "one\n")
	git("init", "-q")
	git("add", "src")
	git("commit", "-qm", "Begin")
	writeFileSync(lamp, "two\n")
	const call = async (name: string, input: object) => {
		const path = request.path.replace(/^\/api\//, "").replace(encodeURIComponent("/work/lighthouse"), encodeURIComponent(server.home)).replace("/discard?", `/${name}?`)
		const answer = await server.call("POST", path, { input })
		return { status: answer.status, body: await answer.json() }
	}
	const { status, body } = await call("discard", request.body.input)
	expect({ status, body }).toEqual({ ...response, body: { output: { id: expect.stringMatching(/^\d{4}-\d\d-\d\d-[0-9a-f]{12}$/) as any } } })
	expect(readFileSync(lamp, "utf8")).toBe("one\n")
	expect(await call("back", { session: "ses_lighthouse", id: body.output.id })).toEqual({ status: 200, body: { output: { path: "src/lamp.rs" } } })
	expect(readFileSync(lamp, "utf8")).toBe("two\n")
})
