import { afterAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import type { Rule } from "../setups/denied.ts"
import { type Mode, MODES, rules } from "../tasks/modes.ts"
import { pathsOf, reaches, real } from "./links.ts"

const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-links-")))
afterAll(() => rmSync(home, { recursive: true, force: true }))
const at = (...parts: string[]) => join(home, ...parts)

/** The same numbers with every run, so that a failure can be looked at. */
function* numbers(seed: number) {
	for (;;) yield (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648
}

test("the real place is what the system says, in any tangle of links", () => {
	const next = numbers(3)
	const pick = <T>(all: readonly T[]) => all[Math.floor(next.next().value! * all.length)]!
	const names = ["a", "b", "c", "d"]
	let [found, lost] = [0, 0]
	for (let round = 0; round < 60; round++) {
		const root = at("tangle", String(round))
		mkdirSync(root, { recursive: true })
		const all = [root]
		for (let step = 0; step < 25; step++) {
			const path = join(pick(all), pick(names))
			try {
				const what = next.next().value!
				if (what < 0.4) mkdirSync(path)
				else if (what < 0.5) writeFileSync(path, "x")
				else symlinkSync(pick([pick(all), "..", `../${pick(names)}`, pick(names), `./${pick(names)}/../${pick(names)}`]), path)
				all.push(path)
			} catch {}
		}
		for (let look = 0; look < 60; look++) {
			const path = join(pick(all), pick(names), ...(next.next().value! < 0.5 ? [pick(names)] : []))
			let theirs: string | undefined
			try {
				theirs = realpathSync.native(path)
			} catch {}
			if (theirs !== undefined) {
				found++
				expect([path, real(path)]).toEqual([path, theirs])
			} else {
				lost++
				// It isn't there, or a circle. Where it would be made then has no more links in it.
				const mine = real(path)
				if (mine !== undefined) expect([path, real(mine)]).toEqual([path, mine])
			}
		}
	}
	expect(found).toBeGreaterThan(300)
	expect(lost).toBeGreaterThan(300)
})

mkdirSync(at("work/src"), { recursive: true })
mkdirSync(at("work/packages/one"), { recursive: true })
mkdirSync(at("outside/deep"), { recursive: true })
writeFileSync(at("work/.env"), "x")
writeFileSync(at("outside/file"), "x")
for (const [link, to] of Object.entries({ out: at("outside"), near: "../outside", inner: "packages/one", settings: ".env", file: at("outside/file"), missing: at("outside/new"), round: "round", "src/up": "../..", chain: "near/deep" })) symlinkSync(to, at("work", link))
symlinkSync(at("work"), at("desk"))
/** What an agent without rules of its own may do with a path in each mode. */
const says = (mode: Mode, action: string, path: string, folder = at("work"), agents: Rule[] = []) => reaches({ action, paths: [path], folder, project: folder, rules: [...agents, ...rules(mode, agents)] })?.effect

test("a link counts as what it leads to, and everything else as before", () => {
	const plain = ["src/a.ts", "src/new/deep/file", "inner/a.ts", "packages/one/a", ".", "src/../src/a", at("work/src/a"), at("outside/file"), "/etc/hosts"]
	for (const action of ["read", "edit", "glob", "grep"]) {
		for (const path of plain) if (path !== "inner/a.ts") expect([action, path, says("accept_edits", action, path)]).toEqual([action, path, undefined])
		expect([action, says("accept_edits", action, "inner/a.ts")]).toEqual([action, "allow"])
		for (const path of ["out/x", "near/x", "out", "file", "missing", "round", "round/x", "src/up/outside/file", "chain/x", "out/deep/new/x", at("work/out/x")]) {
			expect([action, path, says("accept_edits", action, path)]).toEqual([action, path, "ask"])
			expect([action, path, says("ask_first", action, path)]).toEqual([action, path, "ask"])
			expect([action, path, says("full_access", action, path)]).toEqual([action, path, "allow"])
		}
	}
	expect(says("accept_edits", "read", "settings")).toBe("ask")
	expect(says("accept_edits", "edit", "settings")).toBe("allow")
	// The way back in through a link is inside.
	expect(says("accept_edits", "read", "src/up/work/src/a.ts")).toBe("allow")
	expect(says("accept_edits", "read", "src/up/work/.env")).toBe("ask")
	// The folder itself behind a link is the project all the same.
	expect(says("accept_edits", "edit", "src/a.ts", at("desk"))).toBeUndefined()
	expect(says("accept_edits", "edit", at("desk/src/a.ts"), at("desk"))).toBeUndefined()
	expect(says("accept_edits", "edit", "out/x", at("desk"))).toBe("ask")
})

test("what a role may not do holds behind a link too, and the worst of several paths counts", () => {
	const deny: Rule[] = [{ action: "edit", resource: "packages/*", effect: "deny" }]
	for (const mode of MODES) {
		expect(says(mode, "edit", "inner/a.ts", at("work"), deny)).toBe("deny")
		expect(says(mode, "read", "out/x", at("work"), [{ action: "external_directory", resource: "*", effect: "deny" }])).toBe("deny")
	}
	const step = { action: "edit", folder: at("work"), project: at("work"), rules: rules("accept_edits", []) }
	expect(reaches({ ...step, paths: ["src/a", "out/x", "inner/b"] })).toEqual({ effect: "ask", why: `“out/x” leads through a link to ${at("outside/x")}.` })
	expect(reaches({ ...step, paths: ["round"] })?.why).toContain("can't be told")
	// A place that the settings allow is no question.
	expect(says("accept_edits", "read", "out/x")).toBe("ask")
	expect(reaches({ ...step, action: "read", paths: ["out/x"], rules: [...rules("accept_edits", []), { action: "external_directory", resource: at("outside/*"), effect: "allow" }] })?.effect).toBe("allow")
})

test("only requests about files are looked at", () => {
	expect(pathsOf({ action: "edit", resources: ["a", "b"] })).toEqual(["a", "b"])
	expect(pathsOf({ action: "grep", resources: ["secret"], metadata: { path: "out" } })).toEqual(["out"])
	expect(pathsOf({ action: "glob", resources: ["**"] })).toEqual(["."])
	for (const action of ["shell", "webfetch", "external_directory", "skill"]) expect(pathsOf({ action, resources: ["out/x"] })).toBeUndefined()
})
