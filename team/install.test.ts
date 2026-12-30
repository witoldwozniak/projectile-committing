import { afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test"
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { StandInRepository } from "./stand-in-repository.ts"
import { built, places } from "./versions.ts"

setDefaultTimeout(30_000)

let home: string
let repository: StandInRepository
beforeEach(() => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-install-"))
	repository = new StandInRepository(home)
})
afterEach(() => rmSync(home, { recursive: true, force: true }))

const where = () => places(join(home, ".local/share/projectile-committing"))
const says = (folder: string) => (existsSync(folder) ? Bun.spawnSync([join(folder, "bin/projectile-committing")]).stdout.toString().trim() : undefined)

test("the installer writes down what it built, and whether that is in a commit", async () => {
	const one = repository.version("one")
	const { code, errors } = await repository.install()
	expect([code, errors.includes("error")]).toEqual([0, false])
	expect(says(where().app)).toBe("one")
	expect(built(where().app)).toEqual({ commit: one, changed: false, from: repository.folder })
	const entry = readFileSync(join(home, ".local/share/applications/dev.witoldwozniak.projectile-committing.desktop"), "utf8")
	expect(entry).toContain(join(where().app, "projectile-committing"))
	expect(existsSync(join(home, ".local/share/icons/hicolor/scalable/apps/dev.witoldwozniak.projectile-committing.svg"))).toBe(true)

	repository.write("version", "mine")
	expect((await repository.install()).code).toBe(0)
	expect(built(where().app)).toEqual({ commit: one, changed: true, from: repository.folder })
	expect([says(where().app), says(where().old)]).toEqual(["mine", "one"])
})

test("with --next the app in use stays as it is until its next start, and an installation by hand has the last word", async () => {
	repository.version("one")
	await repository.install("--next")
	// There was none, so there is nothing to wait for.
	expect([says(where().app), says(where().next)]).toEqual(["one", undefined])
	const two = repository.version("two")
	expect((await repository.install("--next")).code).toBe(0)
	expect([says(where().app), says(where().next), built(where().next)?.commit]).toEqual(["one", "two", two])
	repository.version("three")
	writeFileSync(where().returned, "{}")
	expect((await repository.install()).code).toBe(0)
	expect([says(where().app), says(where().next), says(where().old), existsSync(where().returned)]).toEqual(["three", undefined, "one", false])
})

test("a build that fails changes nothing", async () => {
	repository.version("one")
	await repository.install()
	repository.version("two", { broken: "" })
	const { code, errors } = await repository.install("--next")
	expect(code).toBe(1)
	expect(errors).toContain("it is broken")
	expect(errors).toContain("still there, unchanged")
	expect([says(where().app), says(where().next)]).toEqual(["one", undefined])
})
