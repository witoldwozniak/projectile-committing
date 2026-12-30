import { afterEach, beforeEach, expect, test } from "bun:test"
import { chmodSync, existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { Starting } from "./starting.ts"

let folder: string
/** Writes down that it was opened, and stays until the start ends it. */
beforeEach(() => {
	folder = mkdtempSync(join(tmpdir(), "projectile-committing-starting-"))
	writeFileSync(join(folder, "projectile-committing"), `#!/bin/sh\ntouch "${folder}/shown"\ncat >/dev/null; exit 14\n`)
	chmodSync(join(folder, "projectile-committing"), 0o755)
})
afterEach(() => rmSync(folder, { recursive: true }))
const shown = () => existsSync(join(folder, "shown"))
const begin = () => new Starting(() => {}, (says) => { throw new Error(says) }, [join(folder, "projectile-committing")])

test("a normal start shows nothing, also when it asked for something outside", async () => {
	const start = begin()
	start.step("Outside.", true)
	await Bun.sleep(900)
	start.step("The app's own work.", false)
	await Bun.sleep(1700)
	start.end()
	await Bun.sleep(700)
	expect(shown()).toBe(false)
})

test("a wait for something outside is said within two seconds, and one that begins late doesn't flash up", async () => {
	const start = begin()
	start.step("Outside.", true)
	await Bun.sleep(1500)
	expect(shown()).toBe(true)
	start.end()

	rmSync(join(folder, "shown"))
	const late = begin()
	await Bun.sleep(1400)
	late.step("Outside.", true)
	await Bun.sleep(300)
	late.step("The app's own work.", false)
	await Bun.sleep(500)
	expect(shown()).toBe(false)
	late.end()
})

test("whatever else takes long is said after three seconds", async () => {
	const start = begin()
	await Bun.sleep(1500)
	start.step("The app's own work.", false)
	await Bun.sleep(1200)
	expect(shown()).toBe(false)
	await Bun.sleep(700)
	expect(shown()).toBe(true)
	start.end()
})
