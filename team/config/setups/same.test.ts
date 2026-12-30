// Several agents that start the same command at the same moment, on a real server.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { Server, until } from "./stand-ins.ts"

let server: Server
beforeAll(async () => {
	server = await Server.start()
}, 60_000)
afterAll(() => server?.stop())

test("each gets its own shell with the secrets", async () => {
	const project = server.project("same")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const sessions = await Promise.all(Array.from({ length: 6 }, () => server.session(project)))
	for (let round = 0; round < 5; round++) {
		const go = join(project, `go-${round}`)
		// Some of them end while others are only about to start.
		const command = `until [ -e ${go} ]; do sleep 0.05; done; echo "size \${#LAMP_TOKEN}"`
		const said = sessions.map((session) => server.shell(session, command))
		await Bun.sleep(round * 40)
		writeFileSync(go, "")
		for (const { output } of await Promise.all(said)) expect(output).toMatch(/size [1-9]/)
	}
	await until("the last one", () => existsSync(join(project, "go-4")))
}, 100_000)
