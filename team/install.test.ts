import { afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { hold, teamName } from "./control.ts"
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

test("while a team runs its files stay, and the new version waits for the next start", async () => {
	repository.version("one")
	await repository.install()
	const team = (await hold(teamName(join(home, ".local/share/projectile-committing/control.sock"))))!
	try {
		repository.version("two")
		const { code, out } = await repository.install()
		expect(code).toBe(0)
		expect(out).toContain("is used the next time you open the app. The one that is open now goes on as it is.")
		expect([says(where().app), says(where().next)]).toEqual(["one", "two"])
		// A version from before knows nothing of one that waits.
		rmSync(where().next, { recursive: true })
		rmSync(join(where().app, "team/versions.ts"))
		const old = await repository.install()
		expect(old.code).toBe(1)
		expect(old.errors).toContain("Close it, then run this again.")
		expect(old.errors).toContain("still there, unchanged")
		expect([says(where().app), existsSync(where().next), existsSync(`${where().app}.new`)]).toEqual(["one", false, false])
	} finally {
		team.close()
	}
	expect((await repository.install()).code).toBe(0)
	expect(says(where().app)).toBe("two")
})

test("a second installation at the same time says that another one runs", async () => {
	repository.version("one")
	const other = (await hold(`${teamName(join(home, ".local/share/projectile-committing/control.sock"))}-install`))!
	const { code, errors } = await repository.install()
	other.close()
	expect(code).toBe(1)
	expect(errors).toContain("Another installation of the app runs.")
	expect(existsSync(where().app)).toBe(false)
})

test("whatever goes wrong while the app is put together is said, and what there was so far is removed", async () => {
	repository.version("one")
	await repository.install()
	repository.version("two")
	// A program that the build didn't leave.
	repository.tool("cargo", `case "$1" in +*) echo "toolchain isn't installed" >&2;; esac`)
	rmSync(join(repository.folder, "target"), { recursive: true })
	const { code, errors } = await repository.install()
	expect(code).toBe(1)
	expect(errors).toContain("Something went wrong that this command didn't expect: ENOENT")
	expect(errors).toContain("still there, unchanged")
	expect(errors).not.toContain("install.ts:")
	expect([says(where().app), existsSync(`${where().app}.new`)]).toEqual(["one", false])
})

test("an app menu that can't be changed doesn't undo the installation, and says how the app starts", async () => {
	repository.version("one")
	mkdirSync(join(home, ".local/share"), { recursive: true })
	writeFileSync(join(home, ".local/share/applications"), "")
	const { code, errors } = await repository.install()
	expect(code).toBe(0)
	expect(errors).toContain("can't be put into the app menu")
	expect(errors).toContain(`This starts it: ${join(where().app, "projectile-committing")}`)
	rmSync(join(home, ".local/share/applications"))
	// A folder that isn't a full path counts for nothing.
	repository.env.XDG_DATA_HOME = "data"
	expect((await repository.install()).code).toBe(0)
	expect(existsSync(join(home, ".local/share/applications/dev.witoldwozniak.projectile-committing.desktop"))).toBe(true)
	expect(existsSync(join(repository.folder, "team/data"))).toBe(false)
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
