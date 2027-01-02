import { afterEach, expect, test } from "bun:test"
import { mkdtempSync, rmSync } from "node:fs"
import { createServer } from "node:net"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { clicked, Window } from "./window.ts"

const folder = mkdtempSync(join(tmpdir(), "projectile-committing-window-"))
afterEach(() => rmSync(folder, { recursive: true, force: true }))

test("a question to a window that is gone already is refused, and doesn't wait forever", async () => {
	const path = join(folder, "window.sock")
	const closes = Promise.withResolvers<void>()
	const server = createServer((socket) => {
		socket.on("close", () => closes.resolve())
		socket.destroy()
	})
	await new Promise<void>((resolve) => server.listen(path, resolve))
	const window = await Window.at(path, ":0")
	await closes.promise
	await Bun.sleep(50)
	const said = await Promise.race([window.all({ key: "x" }).catch((problem: Error) => problem.message), Bun.sleep(1000).then(() => "nothing")])
	server.close()
	expect(said).toBe("The window is gone.")
})

test("the line of a click has the time first, as the lines of the window's trace have it", () => {
	expect(clicked(1798877998458, { key: "to-tasks" }, [93, 66, 760, 34])).toBe('click 1798877998458 {"key":"to-tasks"} at [93,66,760,34]')
})
