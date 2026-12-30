import { afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test"
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { claim } from "./control.ts"

setDefaultTimeout(20_000)

let home: string
const data = () => join(home, ".local/share/projectile-committing")
const file = (path: string) => {
	mkdirSync(dirname(join(home, path)), { recursive: true })
	writeFileSync(join(home, path), "x")
}
const APP = [
	".local/share/projectile-committing/app/bin/projectile-committing",
	".local/share/projectile-committing/app.next/built.json",
	".local/share/projectile-committing/app.old/built.json",
	".local/share/projectile-committing/update/home/.cargo/bin/cargo",
	".local/share/applications/dev.witoldwozniak.projectile-committing.desktop",
	".local/share/icons/hicolor/scalable/apps/dev.witoldwozniak.projectile-committing.svg",
]
const MADE = [".local/share/projectile-committing/tracker.sqlite", ".config/projectile-committing/settings.json", ".cache/projectile-committing/builds/x"]
/** Belongs to somebody else. */
const OTHERS = [".local/share/applications/other.desktop", ".cache/opencode/x", ".config/other/x"]

beforeEach(() => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-uninstall-")))
	for (const path of [...APP, ...MADE, ...OTHERS]) file(path)
})
afterEach(() => rmSync(home, { recursive: true, force: true }))

/** `answers`: what the user types, a line for each question. The first is whether the app goes at all. */
async function uninstall(answers: string, env: Record<string, string> = {}) {
	const child = Bun.spawn([process.execPath, join(import.meta.dir, "uninstall.ts")], { cwd: home, env: { PATH: process.env.PATH, HOME: home, ...env }, stdin: new Blob([answers]), stdout: "pipe", stderr: "pipe" })
	const [out, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
	return { code: await child.exited, out, errors }
}
const left = (paths: string[]) => paths.filter((path) => existsSync(join(home, path)))

test("it says what goes and what stays, and without a yes nothing happens", async () => {
	for (const answers of ["", "n\n", "\n"]) {
		const { code, out, errors } = await uninstall(answers)
		expect([code, errors, left([...APP, ...MADE, ...OTHERS])]).toEqual([1, "Nothing was removed.\n", [...APP, ...MADE, ...OTHERS]])
		const [goes, stays] = [out.indexOf(`This goes:\n`), out.indexOf("This stays, unless")]
		expect(goes >= 0 && stays > goes && stays < out.indexOf("Remove the app?")).toBe(true)
		expect(out).toContain(`  ${join(data(), "app")}\n`)
	}
})

test("the app goes, and what the user made stays unless they say otherwise a second time", async () => {
	// Also when nobody answers any more.
	for (const answers of ["y\n", "y\nn\nn\nn\n"]) {
		for (const path of APP) file(path)
		const { code, out } = await uninstall(answers)
		expect([code, left(APP), left(MADE), left(OTHERS)]).toEqual([0, [], MADE, OTHERS])
		expect(out).toContain("without encryption")
		expect(out).toContain(`These stay:\n  ${data()}\n  ${join(home, ".config/projectile-committing")}\n  ${join(home, ".cache/projectile-committing")}\n`)
	}
})

test("each part is asked for on its own", async () => {
	const { out } = await uninstall("y\nn\ny\nn\n")
	expect(left(MADE)).toEqual([MADE[0]!, MADE[2]!])
	expect(out).toContain(`These stay:\n  ${data()}\n  ${join(home, ".cache/projectile-committing")}\n`)
	// The app is gone already, so the questions are about these two.
	symlinkSync("projectile-committing", join(home, ".local/share/command-center-team"))
	await uninstall("y\ny\n")
	expect([left(MADE), left(OTHERS), readdirSync(join(home, ".local/share")).sort()]).toEqual([[], OTHERS, ["applications", "icons"]])
})

test("the link of the old name goes only when it leads to the app's data, and is named before", async () => {
	const link = join(home, ".local/share/command-center-team")
	// Whether its place is there or not says nothing about whose it is.
	symlinkSync("/nonexistent/elsewhere", link)
	const other = await uninstall("y\ny\nn\nn\n")
	expect([lstatSync(link).isSymbolicLink(), other.out.includes(link)]).toEqual([true, false])
	rmSync(link)
	file(MADE[0]!)
	symlinkSync("projectile-committing", link)
	const { out } = await uninstall("y\nn\nn\n")
	expect(out).toContain(`and ${link}, the link of its old name`)
	expect(out.indexOf(link)).toBeLessThan(out.indexOf("Delete it for good?"))
})

test("no link is followed, whatever the user answers", async () => {
	const disk = join(home, "disk/data")
	const all = "y\n".repeat(6)
	mkdirSync(dirname(disk))
	renameSync(data(), disk)
	symlinkSync(disk, data())
	// A link on the way counts too.
	renameSync(join(home, ".config"), join(home, "disk/config"))
	symlinkSync(join(home, "disk/config"), join(home, ".config"))
	const { code, out } = await uninstall(all)
	expect([code, readdirSync(disk).sort(), existsSync(join(home, "disk/config/projectile-committing/settings.json"))]).toEqual([0, ["app", "app.next", "app.old", "tracker.sqlite", "update"], true])
	expect(out).toContain(`This command leaves the app itself alone, because ${data()} is a link to another place. Remove it yourself if it is yours:\n  ${join(data(), "app")}\n`)
	expect(out).toContain(`${join(home, ".config/projectile-committing")} stays, because ${join(home, ".config")} is a link to another place.`)
})

test("a folder in which nothing shows that it is the app's stays", async () => {
	for (const path of [data(), join(home, ".config/projectile-committing")]) rmSync(path, { recursive: true })
	const others = [".local/share/projectile-committing/thesis.txt", ".config/projectile-committing/notes.txt"]
	others.forEach(file)
	const { out } = await uninstall("y\n".repeat(6))
	expect(left(others)).toEqual(others)
	expect(out).toContain("nothing in it shows that it belongs to the app")
})

test("without a folder of the user's own nothing is looked for", async () => {
	// One that is missing has been made by Bun before.
	for (const HOME of ["", "/", "//", "relative", `${home}/../..`]) {
		const { code, errors } = await uninstall("y\n".repeat(6), { HOME })
		expect([HOME, code, errors.includes("Nothing was removed."), left([...APP, ...MADE])]).toEqual([HOME, 1, true, [...APP, ...MADE]])
	}
	// A folder for settings that is somewhere else stays, although it looks like ours.
	const { out } = await uninstall("y\nn\ny\ny\n", { XDG_CONFIG_HOME: tmpdir() })
	expect([out.includes("settings.json"), left([MADE[1]!])]).toEqual([false, [MADE[1]!]])
})

test("an app that is open ends only when the user wants that", async () => {
	const requests: string[] = []
	const team = (await claim(join(data(), "control.sock"), { kind: "open", fresh: false }, ({ kind }) => {
		requests.push(kind)
		if (kind !== "stop") return
		team.close()
		team.release()
	}, async () => "works"))!
	const refused = await uninstall("n\n")
	expect([refused.code, refused.out.includes("Agents are at work"), left(APP), requests]).toEqual([1, true, APP, []])
	const done = await uninstall("y\n")
	expect([done.code, left(APP), requests]).toEqual([0, [], ["stop"]])
})
