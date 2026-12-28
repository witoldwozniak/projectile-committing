import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { inside } from "./files.ts"
import { type Canvas, close, describe as words, EMPTY, panes, type Part, type Place, PLACES, Refusal, resize, show } from "./layout.ts"
import { Store } from "./store.ts"

const LIMIT = 4
const files = (canvas: Canvas) => panes(canvas.root).map((pane) => pane.file)
/** Shows files one after the other: `["b", "right"]` or `["b", "below", "1"]`. */
const after = (...steps: [file: string, place?: Place, pane?: string][]) =>
	steps.reduce((canvas, [file, place, pane]) => show(canvas, { file }, place, pane, LIMIT), EMPTY)

describe("layout", () => {
	test("a file without a place fills the canvas", () => {
		expect(files(after(["a"], ["b", "right"], ["c"]))).toEqual(["c"])
	})

	test("the places put a file on the named side", () => {
		expect(words(after(["a"], ["b", "right"], ["c", "below", "2"]))).toBe(
			'On your canvas: from left to right (pane 1 "a", from top to bottom (pane 2 "b", pane 4 "c")).',
		)
		expect(files(after(["a"], ["b", "left"]))).toEqual(["b", "a"])
		expect(files(after(["a"], ["b", "above"]))).toEqual(["b", "a"])
	})

	test("panes in a line share the room evenly", () => {
		const shares = (part: Part, room = 1): number[] =>
			part.kind === "pane" ? [room] : [...shares(part.first, room * part.ratio), ...shares(part.second, room * (1 - part.ratio))]
		const canvas = after(["a"], ["b", "right"], ["c", "left"], ["d", "right"])
		for (const share of shares(canvas.root!)) expect(share).toBeCloseTo(0.25)
	})

	test("a file that is already there stays and only its lines change", () => {
		const canvas = show(after(["a"], ["b", "right"]), { file: "a", lines: [3, 5] }, undefined, undefined, LIMIT)
		expect(panes(canvas.root)).toEqual([
			{ kind: "pane", id: "1", shown: 3, file: "a", lines: [3, 5] },
			{ kind: "pane", id: "2", shown: 2, file: "b" },
		])
	})

	test("a file that is already there moves to a place that was asked for", () => {
		const canvas = after(["a"], ["b", "right"], ["c", "right"], ["a", "below", "4"])
		expect(words(canvas)).toBe('On your canvas: from left to right (pane 2 "b", from top to bottom (pane 4 "c", pane 1 "a")).')
	})

	test("replacing needs a pane when there are several", () => {
		expect(files(after(["a"], ["b", "instead"]))).toEqual(["b"])
		expect(files(after(["a"], ["b", "right"], ["c", undefined, "1"]))).toEqual(["c", "b"])
		expect(files(after(["a"], ["b", "right"], ["b", "instead", "1"]))).toEqual(["b"])
		expect(() => after(["a"], ["b", "right"], ["c", "instead"])).toThrow(Refusal)
	})

	test("the neighbor of a closed pane gets its room", () => {
		const canvas = close(after(["a"], ["b", "right"], ["c", "below", "2"]), "2")
		expect(files(canvas)).toEqual(["a", "c"])
		expect(close(canvas, undefined).root).toBeNull()
	})

	test("what isn't there is refused, with what is", () => {
		expect(() => close(after(["a"]), "7")).toThrow("There is no pane 7, only 1.")
		expect(() => close(EMPTY, "1")).toThrow("the canvas is empty")
		expect(() => resize(after(["a"]), "1", 0.5)).toThrow(Refusal)
		expect(() => after(["a"], ["b", "right"], ["c", "right"], ["d", "right"], ["e", "right"])).toThrow("4 panes at most")
	})

	/** Any order of changes, from agents and the person alike. */
	test("whatever happens, each file and number is there once and the canvas isn't overfull", () => {
		let seed = 7
		const pick = <T>(from: readonly T[]) => from[(seed = (seed * 48271) % 2147483647) % from.length]!
		let canvas: Canvas = EMPTY
		let refused = 0
		for (let step = 0; step < 5000; step++) {
			const before = canvas
			const ids = ["99", ...panes(canvas.root).map((pane) => pane.id)]
			try {
				if (pick([0, 1, 2, 3]) === 0) canvas = close(canvas, pick(ids))
				else canvas = show(canvas, { file: pick(["a", "b", "c", "d", "e", "f"]) }, pick([undefined, ...PLACES]), pick([undefined, ...ids]), LIMIT)
			} catch (problem) {
				if (!(problem instanceof Refusal)) throw problem
				refused++
				continue
			}
			expect(canvas.revision).toBe(before.revision + 1)
			expect(canvas.next).toBeGreaterThanOrEqual(before.next)
			const all: string[] = []
			const walk = (part: Part) => {
				all.push(part.id)
				if (part.kind === "split") {
					expect(part.ratio > 0 && part.ratio < 1).toBe(true)
					walk(part.first)
					walk(part.second)
				}
			}
			if (canvas.root) walk(canvas.root)
			expect(new Set(all).size).toBe(all.length)
			expect(all.every((id) => Number(id) < canvas.next)).toBe(true)
			expect(new Set(files(canvas)).size).toBe(files(canvas).length)
			expect(files(canvas).length).toBeLessThanOrEqual(LIMIT)
		}
		expect(refused).toBeGreaterThan(100)
		expect(refused).toBeLessThan(4000)
	})
})

describe("files", () => {
	let base: string
	let project: string
	beforeAll(() => {
		base = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-canvas-")))
		project = join(base, "project")
		mkdirSync(join(project, "docs"), { recursive: true })
		writeFileSync(join(project, "docs/plan.md"), "plan")
		writeFileSync(join(project, "..notes.md"), "notes")
		writeFileSync(join(base, "secret"), "secret")
		symlinkSync(join(base, "secret"), join(project, "way-out"))
		symlinkSync(join(project, "docs/plan.md"), join(project, "way-in"))
		symlinkSync(project, join(base, "link"))
	})
	afterAll(() => rmSync(base, { recursive: true, force: true }))

	test("a file of the project goes by its path in there", async () => {
		expect(await inside(project, "docs/plan.md")).toBe("docs/plan.md")
		expect(await inside(project, join(project, "docs/../docs/plan.md"))).toBe("docs/plan.md")
		expect(await inside(project, "..notes.md")).toBe("..notes.md")
		expect(await inside(project, "way-in")).toBe("way-in")
		expect(await inside(project, join(base, "link/docs/plan.md"))).toBe("docs/plan.md")
		expect(await inside(join(base, "link"), join(project, "docs/plan.md"))).toBe("docs/plan.md")
	})

	test("anything else is refused", async () => {
		for (const [file, why] of [
			["docs/none.md", "There is no file"],
			["docs/plan.md/more", "There is no file"],
			["docs", "is not a file"],
			[".", "outside the project"],
			["../secret", "outside the project"],
			["way-out", "outside the project"],
			[join(base, "secret"), "outside the project"],
		] as const)
			await expect(inside(project, file)).rejects.toThrow(why)
	})
})

describe("store", () => {
	const slow = () => {
		const kept = new Map<string, unknown>()
		const nap = () => Bun.sleep(1)
		return {
			kept,
			get: async (key: string) => (await nap(), kept.get(key)),
			set: async (key: string, value: unknown) => (await nap(), void kept.set(key, value)),
			remove: async (key: string) => void kept.delete(key),
			// One at a time, to see that all pages are read.
			scan: async ({ prefix, after = "" }: { prefix: string; after?: string }) => {
				const [key, more] = [...kept.keys()].sort().filter((key) => key.startsWith(prefix) && key > after)
				return { entries: key === undefined ? [] : [{ key }], ...(more !== undefined && { next: key }) }
			},
		}
	}

	test("changes asked for at once are all made, each announced in order", async () => {
		const heard: [string, number][] = []
		const store = new Store(slow(), async (session, canvas) => void heard.push([session, canvas.revision]))
		await Promise.all(["a", "b", "c"].map((file) => store.change("ses_1", (canvas) => show(canvas, { file }, "right", undefined, LIMIT))))
		expect(files(await store.read("ses_1"))).toEqual(["a", "b", "c"])
		expect(heard).toEqual([["ses_1", 1], ["ses_1", 2], ["ses_1", 3]])
		expect(await store.read("ses_2")).toEqual(EMPTY)
	})

	test("a refused change is told to the one who asked and stops nobody else", async () => {
		const store = new Store(slow(), async () => {})
		const bad = store.change("ses_1", (canvas) => close(canvas, "9"))
		const good = store.change("ses_1", (canvas) => show(canvas, { file: "a" }, undefined, undefined, LIMIT))
		await expect(bad).rejects.toThrow(Refusal)
		expect(files(await good)).toEqual(["a"])
	})

	test("a deleted conversation leaves nothing behind", async () => {
		const storage = slow()
		const store = new Store(storage, async () => {})
		const change = store.change("ses_1", (canvas) => show(canvas, { file: "a" }, undefined, undefined, LIMIT))
		await Promise.all([change, store.forget("ses_1")])
		expect(storage.kept.size).toBe(0)
	})

	test("conversations deleted while nobody listened are forgotten, and no others", async () => {
		const storage = slow()
		for (const key of ["ses_1", "ses_2", "ses_3", "ses_4"]) storage.kept.set(key, EMPTY)
		const store = new Store(storage, async () => {})
		await store.forgetUnless(async (session) => session === "ses_3")
		expect([...storage.kept.keys()]).toEqual(["ses_3"])
		await expect(store.forgetUnless(() => Promise.reject(new Error("no answer")))).rejects.toThrow("no answer")
		expect(storage.kept.size).toBe(1)
	})
})
