import { expect, test } from "bun:test"
import { join } from "node:path"
import { partOf, PARTS, tests } from "./parts.ts"

const names = PARTS.map(([name]) => name)
const listed = (part: string) => {
	const { exitCode, stdout, stderr } = Bun.spawnSync(["bun", join(import.meta.dir, "parts.ts"), part])
	return { exitCode, files: stdout.toString().split("\n").filter(Boolean), says: stderr.toString() }
}

test("every test file runs in exactly one part, and no part is empty", () => {
	const all = tests()
	expect(all).toContain("parts.test.ts")
	const ran = names.map((name) => listed(name))
	for (const [at, { exitCode, files }] of ran.entries()) expect([names[at], exitCode, files.length > 0]).toEqual([names[at], 0, true])
	// As often as it is listed, and not as the list says that divides them.
	const times = new Map(all.map((file) => [`./${file}`, 0]))
	for (const file of ran.flatMap(({ files }) => files)) times.set(file, (times.get(file) ?? NaN) + 1)
	expect([...times].filter(([, count]) => count !== 1)).toEqual([])
	// With the patterns alone, too: each file is taken by its part, and by none before it.
	for (const file of all) expect([file, PARTS.filter(([, takes]) => takes.test(file))[0]![0]]).toEqual([file, partOf(file)])
})

test("a new file lands in a part, wherever it is", () => {
	for (const [file, part] of [
		["new.test.ts", "rest"],
		["new/folder/of/its/own.test.ts", "rest"],
		["starting.test.ts", "rest"],
		["config/start.test.ts", "rest"],
		["config/setups/new.test.ts", "setups"],
		["config/tasks/new.test.ts", "tasks"],
		["config/tasks/kills-new.test.ts", "kills"],
		// Neither the sweeps' parts nor `tasks` took one like this before.
		["config/tasks/duel-kills-new.test.ts", "kills"],
		["config/tasks/duels-more.test.ts", "tasks"],
	] as const)
		expect([file, partOf(file)]).toEqual([file, part])
	expect(new Set(names).size).toBe(names.length)
	expect(PARTS.at(-1)![1].test("anything at all")).toBe(true)
})

test("a part that doesn't exist fails, so that not all tests run in its place", () => {
	for (const part of ["", "nowhere", "REST"]) {
		const { exitCode, files, says } = listed(part)
		expect([part, exitCode, files]).toEqual([part, 1, []])
		expect(says).toContain("The parts are: ")
	}
})

test("GitHub runs these parts, and no others", async () => {
	const workflow = await Bun.file(join(import.meta.dir, "../.github/workflows/check.yml")).text()
	const [, team] = /\n  team:\n([\s\S]*?)\n  \w[\w-]*:\n/.exec(workflow)!
	const [, matrix] = /\n        part: \[(.*)\]\n/.exec(team!)!
	expect(matrix!.split(", ").toSorted()).toEqual(names.toSorted())
	expect(team).toContain('files=$(bun parts.ts "$PART")\n          bun test $files\n')
	// What a part does besides is said of one that exists.
	for (const [, named] of team!.matchAll(/matrix\.part == '([^']*)'/g)) expect(names).toContain(named!)
})
