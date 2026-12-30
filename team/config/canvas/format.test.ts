// The examples in format/display, tried in their order on OpenCode itself. The window's tests read the same files.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, writeFileSync } from "node:fs"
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
	for (const name of ["read", "show", "show-tab", "show-beside", "resize", "open", "typing", "typing-tab", "beside", "close", "show-terminal", "terminal", "move", "keep", "trash", "told", "back", "refused"]) {
		const { request, response } = await Bun.file(join(import.meta.dir, `../../../format/display/${name}.json`)).json()
		const path = request.path.replace(/^\/api\//, "").replace(encodeURIComponent("/work/lighthouse"), encodeURIComponent(server.home))
		const answer = await server.call(request.method, path, request.body)
		const text = (await answer.text()).replaceAll(server.home, "/work/lighthouse")
		expect({ name, status: answer.status, body: JSON.parse(text) }).toMatchObject({ name, ...response })
	}
})
