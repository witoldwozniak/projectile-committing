import { afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test"
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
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

/** `answers`: what the user types, a line for each question. */
async function uninstall(answers: string) {
	const child = Bun.spawn([process.execPath, join(import.meta.dir, "uninstall.ts")], { cwd: home, env: { PATH: process.env.PATH, HOME: home }, stdin: new Blob([answers]), stdout: "pipe", stderr: "pipe" })
	const [out, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
	return { code: await child.exited, out, errors }
}
const left = (paths: string[]) => paths.filter((path) => existsSync(join(home, path)))

test("the app goes, and what the user made stays unless they say otherwise", async () => {
	// Also when nobody answers.
	for (const answers of ["", "n\n\n\n"]) {
		for (const path of APP) file(path)
		const { code, out } = await uninstall(answers)
		expect([code, left(APP), left(MADE), left(OTHERS)]).toEqual([0, [], MADE, OTHERS])
		expect(out).toContain("without encryption")
		expect(out).toContain(`These stay:\n  ${data()}\n  ${join(home, ".config/projectile-committing")}\n  ${join(home, ".cache/projectile-committing")}\n`)
	}
})

test("each part is asked for on its own", async () => {
	const { out } = await uninstall("n\ny\nn\n")
	expect(left(MADE)).toEqual([MADE[0]!, MADE[2]!])
	expect(out).toContain(`These stay:\n  ${data()}\n  ${join(home, ".cache/projectile-committing")}\n`)
	await uninstall("y\ny\n")
	expect([left(MADE), left(OTHERS)]).toEqual([[], OTHERS])
})

test("data on another disk goes from there, with the links to it", async () => {
	const disk = join(home, "disk/data")
	rmSync(data(), { recursive: true })
	mkdirSync(disk, { recursive: true })
	writeFileSync(join(disk, "tracker.sqlite"), "x")
	symlinkSync(disk, data())
	symlinkSync("projectile-committing", join(home, ".local/share/command-center-team"))
	const { out } = await uninstall("y\n")
	expect(out).toContain(`This is in ${disk}`)
	expect([readdirSync(join(home, "disk")), readdirSync(join(home, ".local/share")).sort()]).toEqual([[], ["applications", "icons"]])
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
