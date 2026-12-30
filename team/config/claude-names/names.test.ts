import { expect, test } from "bun:test"
import { versioned } from "./names.ts"

test("a name gets the version of the model that it stands for", () => {
	for (const [name, model, full] of [
		["Claude Lamp", "claude-lamp-5-1", "Claude Lamp 5.1"],
		["Lamp", "claude-lamp-5-1", "Lamp 5.1"],
		["Claude Lamp", "claude-lamp-6", "Claude Lamp 6"],
		["Claude Lamp", "claude-lamp-5-10-20270101", "Claude Lamp 5.10"],
		["Claude Lamp", "claude-lamp-5-20270101", "Claude Lamp 5"],
		["Claude Lamp (1M context)", "claude-lamp-5-1[1m]", "Claude Lamp 5.1 (1M context)"],
		["Claude Lamp", "us.anthropic.claude-lamp-5-1-v1", "Claude Lamp 5.1"],
		["Claude Lamp", "claude-lamp-5-1@default", "Claude Lamp 5.1"],
	] as const) expect([name, versioned(name, model)]).toEqual([name, full])
})

test("whatever isn't clear stays as it is", () => {
	for (const [name, model] of [
		["Claude Lamp 5.1", "claude-lamp-5-2"],
		["Claude Lamp", undefined],
		["Claude Lamp", "claude-horn-5-1"],
		["Claude Lamp", "something else"],
		["Claude Lamp", "claude-lamp"],
		["My own", "claude-lamp-5-1"],
		["us.anthropic.claude-lamp-5-1", "claude-lamp-5-1"],
		["", "claude-lamp-5-1"],
	] as const) expect(versioned(name, model)).toBe(name)
})
