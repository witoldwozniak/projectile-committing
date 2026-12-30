import { afterEach, beforeEach, expect, test } from "bun:test"
import { appendFileSync, linkSync, mkdirSync, mkdtempSync, renameSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { watchRules } from "./rules.ts"

let home: string
beforeEach(() => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-rules-"))
	mkdirSync(join(home, "app/team/config/plugins/deep"), { recursive: true })
	for (const file of ["app/team/config/rules.json", "app/team/config/plugins/deep/one.ts", "app/program"]) writeFileSync(join(home, file), "it")
	utimesSync(join(home, "app/program"), 1, 1)
})
afterEach(() => rmSync(home, { recursive: true, force: true }))

const at = (path: string) => join(home, path)

/** How long after `does` the change was noticed, or nothing within a second. */
async function noticed(does: () => void, every: number) {
	const said = Promise.withResolvers<string>()
	let times = 0
	const rules = watchRules([at("app/team/config")], [at("app/program")], (path) => {
		times++
		said.resolve(path)
	}, every, 5)
	await Bun.sleep(30)
	const began = Date.now()
	expect(rules.changed()).toBeUndefined()
	does()
	// Whoever asks doesn't have to wait until it is told.
	const now = rules.changed()
	const path = await Promise.race([said.promise, Bun.sleep(1000)])
	const took = Date.now() - began
	await Bun.sleep(30)
	rules.end()
	expect(times).toBe(path ? 1 : 0)
	expect(now).toBe(path || undefined)
	expect(rules.changed()).toBe(now)
	return path ? { path, took } : undefined
}

const ATTACKS: [string, () => void][] = [
	["a file changes in place", () => appendFileSync(at("app/team/config/rules.json"), "x")],
	["a file changes and gets its old time", () => {
		writeFileSync(at("app/team/config/rules.json"), "at")
		utimesSync(at("app/team/config/rules.json"), 1, 1)
	}],
	["a file is removed", () => rmSync(at("app/team/config/plugins/deep/one.ts"))],
	["a file is added", () => writeFileSync(at("app/team/config/plugins/two.ts"), "")],
	["the folder is moved", () => renameSync(at("app/team/config"), at("other"))],
	["the folder above is moved", () => renameSync(at("app/team"), at("other"))],
	["the folder is replaced by a link to it", () => {
		renameSync(at("app/team/config"), at("other"))
		symlinkSync(at("other"), at("app/team/config"))
	}],
	["the program changes in place and gets its old time", () => {
		writeFileSync(at("app/program"), "at")
		utimesSync(at("app/program"), 1, 1)
	}],
	["the program is replaced", () => {
		writeFileSync(at("new"), "it")
		renameSync(at("new"), at("app/program"))
	}],
]

for (const [every, how] of [[60_000, "the system tells of it"], [100, "it is looked at"]] as const)
	test.each(ATTACKS)(`%s, and ${how}`, async (_, does) => {
		const found = await noticed(does, every)
		expect(found).toBeDefined()
		expect(found!.took).toBeLessThan(500)
	})

test("what changes nothing ends nothing", async () => {
	const does = () => {
		// As when Bun installs the same version somewhere else.
		linkSync(at("app/program"), at("second name"))
		writeFileSync(at("app/another"), "")
		utimesSync(at("app/team"), 1, 1)
	}
	expect(await noticed(does, 100)).toBeUndefined()
})
