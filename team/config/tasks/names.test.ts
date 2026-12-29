import { expect, test } from "bun:test"
import { hide } from "./names.ts"
import samples from "./names.json"

test("the names of models are hidden, however they are written, and ordinary words stay", () => {
	for (const [text, hidden] of samples.texts) expect(hide(text!, samples.names)).toBe(hidden!)
	expect(hide("Nothing to hide", [])).toBe("Nothing to hide")
})
