// The file of the window, read as the window reads it: crates/types/src/setup.rs.

import { expect, test } from "bun:test"
import { mkdtempSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { AGENTS_TOKEN, SetupFile } from "./setup.ts"

const file = (text: string) => {
	const path = join(mkdtempSync(join(tmpdir(), "setups-")), "setups.json")
	writeFileSync(path, text)
	return new SetupFile(path)
}

test("the example of the format is understood", () => {
	const example = new SetupFile(join(import.meta.dir, "../../../format/setups.json"))
	expect(example.setups().agents_token).toBe("pass://agents/lighthouse/token")
	expect(file("{}").setups().agents_token).toBe(AGENTS_TOKEN)
	const { all } = example.of("/work/lighthouse")
	expect(all.tools).toEqual({ gh: "look_only", just: "freely", protonvpn: "never" })
	expect(all.variables).toEqual({ EDITOR: "true", LAMPS: "2" })
	expect(all.secrets).toEqual({ MAP_TOKEN: "pass://agents/maps/token" })
	expect(Object.keys(all.commands)).toEqual(["light"])
	expect([all.worktree_made, all.worktree_removed, all.servers, all.skills]).toEqual([["bun install"], [], { browser: true }, { drawing: true }])
	expect(example.of("/elsewhere").all.variables).toEqual({ EDITOR: "true", PAGER: "cat" })
})

test("one variable has one source, the nearest", () => {
	const setups = file(JSON.stringify({ general: { variables: { A: "1" }, secrets: { B: "pass://a/b/c" } }, projects: { "/p": { variables: { B: "2" }, secrets: { A: "pass://d/e/f" } } } }))
	const { all } = setups.of("/p")
	expect([all.variables, all.secrets]).toEqual([{ B: "2" }, { A: "pass://d/e/f" }])
})

test("a mistake is an error that repeats nothing of the file", () => {
	for (const text of ["hunter2", '{"agents_token": "hunter2"}', '{"general": {"secrets": {"A": "hunter2"}}}', '{"general": {"tools": {"gh": "hunter2"}}}', '{"general": {"variables": {"A": ["hunter2"]}}}', '{"projects": ["hunter2"]}', '{"general": {"variables": {"A B": "hunter2"}}}']) {
		let said = ""
		try {
			file(text).setups()
		} catch (problem) {
			said = String(problem)
		}
		expect(said).toContain("has a mistake in it")
		expect(said).not.toContain("hunter2")
	}
	expect(new SetupFile("/nowhere/setups.json").setups().general.tools).toEqual({})
})
