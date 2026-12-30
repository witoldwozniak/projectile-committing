import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { inside } from "./files.ts"
import { type Canvas, type Change, close, current, describe as describeCanvas, EMPTY, type Item, move, open, Refusal, resize, show, tabs } from "./layout.ts"
import { Store } from "./store.ts"
import { targets, Typing } from "./typing.ts"

const LIMIT = 4
const user = { by: "user" } as const
const agent = (...typed: string[]) => ({ by: "agent", typed: new Set(typed), limit: LIMIT }) as const
/** The same, when the user asked to see it. */
const asked = (...typed: string[]): Change => ({ ...agent(...typed), front: true })
const file = (path: string): Item => ({ kind: "file", path })
/** What each side shows, the tab in front in capitals. */
const seen = (canvas: Canvas) =>
	canvas.sides.map((side) =>
		side.tabs.map(({ id, item }) => (id === side.open ? (item as { path: string }).path.toUpperCase() : (item as { path: string }).path)).join(" "),
	)
/** Shows files one after the other. One with a `+` goes beside the others. */
const after = (...paths: string[]) => paths.reduce((canvas, path) => show(canvas, file(path.replace("+", "")), path.endsWith("+"), user), EMPTY)

describe("layout", () => {
	test("everything opens as a tab in front, on the side where something was opened last", () => {
		expect(seen(after("a", "b"))).toEqual(["a B"])
		expect(seen(after("a", "b+", "c"))).toEqual(["A", "b C"])
		expect(seen(after("a", "b+", "c+"))).toEqual(["a C", "B"])
	})

	test("what is there already comes forward, and only its lines change", () => {
		const canvas = show(after("a", "b"), { kind: "file", path: "a", lines: [3, 5] }, false, user)
		expect(seen(canvas)).toEqual(["A b"])
		expect(tabs(canvas)[0]).toEqual({ id: "1", by: "user", shown: 3, item: { kind: "file", path: "a", lines: [3, 5] } })
		const pages = ["user", undefined].map((profile) => ({ kind: "web", address: "https://example.org/", ...(profile && { profile }) }) as Item)
		expect(tabs(pages.reduce((canvas, page) => show(canvas, page, false, user), EMPTY)).length).toBe(2)
	})

	test("side by side moves a tab over, and a side without tabs goes", () => {
		expect(seen(show(after("a", "b"), file("b"), true, user))).toEqual(["A", "B"])
		expect(seen(show(after("a", "b+"), file("b"), true, user))).toEqual(["a B"])
		expect(seen(after("a+"))).toEqual(["A"])
	})

	test("the neighbor of a closed tab comes forward", () => {
		expect(seen(close(after("a", "b", "c"), "3", user))).toEqual(["a B"])
		expect(seen(close(open(after("a", "b", "c"), "1"), "1", user))).toEqual(["B c"])
		expect(close(after("a", "b+"), "2", user)).toMatchObject({ front: 0, sides: [{ open: "1" }] })
		expect(close(after("a", "b+"), undefined, user).sides).toEqual([])
	})

	test("the tab that the user is in stays in front, also when an agent closes it", () => {
		const typed = after("a", "b")
		const canvas = show(typed, file("c"), false, asked("2"))
		expect(seen(canvas)).toEqual(["a B c"])
		expect(seen(show(canvas, file("a"), false, asked("2")))).toEqual(["a B c"])
		// A narrow window shows only the side in front.
		const beside = show(typed, file("c"), true, asked("2"))
		expect([seen(beside), beside.front]).toEqual([["a B", "C"], 0])
		const closed = close(canvas, "2", agent("2"))
		expect(seen(closed)).toEqual(["a B c"])
		expect(tabs(closed).map((tab) => tab.closed)).toEqual([undefined, true, undefined])
		expect(describeCanvas(closed)).toContain('tab 2 "b" (closed, but the user was in it, so it stays until they close it) (in front)')
		// Whoever shows it again has it again.
		expect(tabs(show(closed, file("b"), false, agent())).some((tab) => tab.closed)).toBe(false)
		expect(seen(close(canvas, undefined, agent("2")))).toEqual(["B"])
		expect(seen(close(closed, "2", user))).toEqual(["a C"])
		expect(seen(close(canvas, "2", user))).toEqual(["a C"])
		expect(seen(show(typed, file("c"), false, asked()))).toEqual(["a b C"])
	})

	test("the user drags tabs in their row and to the other side", () => {
		const canvas = after("a", "b", "c")
		expect(seen(move(canvas, "3", 0, "1"))).toEqual(["C a b"])
		expect(seen(move(canvas, "1", 0, "3"))).toEqual(["b A c"])
		expect(seen(move(canvas, "1", 0))).toEqual(["b c A"])
		expect(seen(move(canvas, "2", 0, "2"))).toEqual(["a B c"])
		// The second side comes with the first tab there, and goes with the last.
		const split = move(canvas, "1", 1)
		expect([seen(split), split.front]).toEqual([["b C", "A"], 1])
		const both = move(split, "3", 1, "1")
		expect([seen(both), both.front]).toEqual([["B", "C a"], 1])
		const back = move(both, "2", 1)
		expect([seen(back), back.front]).toEqual([["c a B"], 0])
		expect(() => move(after("a"), "1", 1)).toThrow("There is no side 1")
		expect(() => move(canvas, "9", 0)).toThrow("There is no tab 9")
	})

	test("what an agent shows waits behind what the user may look at", () => {
		expect(seen(show(EMPTY, file("a"), false, agent()))).toEqual(["A"])
		const canvas = show(after("a", "b"), file("c"), false, agent())
		expect(seen(canvas)).toEqual(["a B c"])
		// It is there already, behind or in front, and its lines change.
		const lines = { kind: "file", path: "b", lines: [3, 5] } as Item
		expect(seen(show(canvas, file("a"), false, agent()))).toEqual(["a B c"])
		expect(tabs(show(canvas, lines, false, agent()))[1]).toMatchObject({ item: lines, shown: 4 })
		// Beside it is room as long as nothing is there. A narrow window goes on showing the first.
		const beside = show(canvas, file("d"), true, agent())
		expect([seen(beside), beside.front]).toEqual([["a B c", "D"], 0])
		expect(seen(show(beside, file("e"), true, agent()))).toEqual(["a B c", "D e"])
		expect(seen(show(canvas, file("b"), true, agent()))).toEqual(["a B c"])
		// They asked for it.
		expect(seen(show(canvas, file("c"), false, asked()))).toEqual(["a b C"])
		expect([seen(show(beside, file("e"), true, asked())), show(beside, file("e"), true, asked()).front]).toEqual([["a B c", "d E"], 1])
	})

	test("what isn't there is refused, with what is", () => {
		expect(() => close(after("a"), "7", user)).toThrow("There is no tab 7, only 1.")
		expect(() => open(EMPTY, "1")).toThrow("the canvas is empty")
		expect(() => resize(after("a"), 0.5)).toThrow(Refusal)
	})

	test("agents have a limit, and the user doesn't", () => {
		const canvas = ["a", "b", "c", "d"].reduce((canvas, path) => show(canvas, file(path), false, agent()), after("mine"))
		expect(() => show(canvas, file("e"), false, agent())).toThrow("4 tabs open")
		expect(tabs(show(canvas, file("a"), false, agent())).length).toBe(5)
		expect(tabs(show(canvas, file("e"), false, user)).length).toBe(6)
	})

	test("an agent is told what is there", () => {
		const canvas = show(after("a", "b+"), { kind: "terminal", name: "Terminal 1" }, false, user)
		expect(describeCanvas(canvas)).toBe('On your canvas: tab 1 "a" (in front); beside it tab 2 "b", tab 3 the terminal "Terminal 1" (in front).')
	})

	test("the files side by side of an older version become tabs, the last shown one in front", () => {
		const pane = (id: string, file: string, shown: number) => ({ kind: "pane", id, file, shown }) as const
		const root = { kind: "split", first: pane("1", "a", 5), second: { kind: "split", first: pane("2", "b", 2), second: pane("4", "c", 3) } } as const
		const canvas = current({ revision: 5, next: 6, root })
		expect([seen(canvas), canvas.revision, canvas.next]).toEqual([["A b c"], 5, 6])
		expect(seen(show(canvas, file("d"), false, user))).toEqual(["a b c D"])
		expect(current({ revision: 3, next: 2, root: null }).sides).toEqual([])
		expect(current(canvas)).toBe(canvas)
	})

	/** Any order of changes, from agents and the user alike. */
	test("whatever happens, each item and number is there once, a tab is in front and typing stays there", () => {
		let seed = 7
		const pick = <T>(from: readonly T[]) => from[(seed = (seed * 48271) % 2147483647) % from.length]!
		let canvas: Canvas = EMPTY
		let refused = 0
		for (let step = 0; step < 5000; step++) {
			const before = canvas
			const ids = ["99", ...tabs(canvas).map((tab) => tab.id)]
			const typed = canvas.sides[canvas.front]?.open
			const who = pick([user, agent(), agent(...(typed ? [typed] : []))])
			try {
				const what = pick([0, 1, 2, 3, 4, 5, 6])
				if (what === 0) canvas = close(canvas, pick([undefined, ...ids, ...ids]), who)
				else if (what === 1) canvas = open(canvas, pick(ids))
				else if (what === 6) canvas = move(canvas, pick(ids), pick([0, 1]), pick([undefined, ...ids]))
				else canvas = show(canvas, file(pick(["a", "b", "c", "d", "e", "f"])), pick([true, false]), who)
				if (what !== 1 && what !== 6 && who.by === "agent" && who.typed.size > 0) expect(canvas.sides[canvas.front]!.open).toBe(typed!)
			} catch (problem) {
				if (!(problem instanceof Refusal)) throw problem
				refused++
				continue
			}
			expect(canvas.revision).toBe(before.revision + 1)
			expect(canvas.next).toBeGreaterThanOrEqual(before.next)
			expect(canvas.sides.length).toBeLessThanOrEqual(2)
			expect(canvas.front < Math.max(1, canvas.sides.length)).toBe(true)
			for (const side of canvas.sides) expect(side.tabs.map((tab) => tab.id)).toContain(side.open)
			const all = tabs(canvas)
			expect(new Set(all.map((tab) => tab.id)).size).toBe(all.length)
			expect(new Set(all.map((tab) => JSON.stringify(tab.item))).size).toBe(all.length)
			expect(all.every((tab) => Number(tab.id) < canvas.next)).toBe(true)
		}
		expect(refused).toBeGreaterThan(100)
		expect(refused).toBeLessThan(4000)
	})
})

describe("typing", () => {
	const now = 1_000_000
	test("agents wait until the time that the window said, or until it says that it's over", async () => {
		const typing = new Typing()
		await typing.set("/work", "docs/../a.md", now + 1000, now)
		expect(await typing.has("/work", "/work/a.md", now + 999)).toBe(true)
		expect(await typing.has("/work", "a.md", now + 1000)).toBe(false)
		await typing.set("/work", "a.md", now + 1000, now)
		await typing.set("/work", "a.md", 0, now)
		expect(await typing.has("/work", "a.md", now)).toBe(false)
		// A window that went away can't lock a file for good.
		await typing.set("/work", "a.md", now * 1000, now)
		expect(await typing.has("/work", "a.md", now + 11 * 60_000)).toBe(false)
	})

	test("a tab that the user types in is held in its session, until then and no longer", () => {
		const typing = new Typing()
		const now = 1_000_000
		typing.setTab("ses_a", "1", now + 1000, now)
		expect(["1", "2"].map((tab) => typing.hasTab("ses_a", tab, now + 999))).toEqual([true, false])
		expect(typing.hasTab("ses_b", "1", now)).toBe(false)
		expect(typing.hasTab("ses_a", "1", now + 1000)).toBe(false)
		typing.setTab("ses_a", "1", now * 1000, now)
		expect(typing.hasTab("ses_a", "1", now + 11 * 60_000)).toBe(false)
		typing.setTab("ses_a", "1", now + 1000, now)
		typing.setTab("ses_a", "1", 0, now)
		expect(typing.hasTab("ses_a", "1", now)).toBe(false)
	})

	test("each tool that writes files is known by the files it is about to change", () => {
		expect(targets("edit", { path: "a.md", oldString: "a", newString: "b" })).toEqual(["a.md"])
		expect(targets("write", { path: "a.md", content: "" })).toEqual(["a.md"])
		const patchText = "*** Begin Patch\n  *** Update File: a.md\n\t*** Move to: b.md\n@@\n+*** Add File: no\n*** Delete File: c d.md\n*** End Patch"
		expect(targets("patch", { patchText })).toEqual(["a.md", "b.md", "c d.md"])
		expect(targets("read", { path: "a.md" })).toEqual([])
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

	test("a folder of the project goes by its path too, and the project itself by none", async () => {
		expect(await inside(project, "docs", "folder")).toBe("docs")
		expect(await inside(project, ".", "folder")).toBe("")
		expect(await inside(project, "", "folder")).toBe("")
		await expect(inside(project, "docs/plan.md", "folder")).rejects.toThrow("is not a folder")
		await expect(inside(project, "..", "folder")).rejects.toThrow("outside the project")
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
		await Promise.all(["a", "b", "c"].map((path) => store.change("ses_1", (canvas) => show(canvas, file(path), false, user))))
		expect(seen(await store.read("ses_1"))).toEqual(["a b C"])
		expect(heard).toEqual([["ses_1", 1], ["ses_1", 2], ["ses_1", 3]])
		expect(await store.read("ses_2")).toEqual(EMPTY)
	})

	test("a refused change is told to the one who asked and stops nobody else", async () => {
		const store = new Store(slow(), async () => {})
		const bad = store.change("ses_1", (canvas) => close(canvas, "9", user))
		const good = store.change("ses_1", (canvas) => show(canvas, file("a"), false, user))
		await expect(bad).rejects.toThrow(Refusal)
		expect(seen(await good)).toEqual(["A"])
	})

	test("a deleted conversation leaves nothing behind", async () => {
		const storage = slow()
		const store = new Store(storage, async () => {})
		const change = store.change("ses_1", (canvas) => show(canvas, file("a"), false, user))
		await Promise.all([change, store.forget("ses_1")])
		expect(storage.kept.size).toBe(0)
	})

	test("conversations deleted while nobody listened are forgotten after a week, and no others", async () => {
		const storage = slow()
		for (const key of ["ses_1", "ses_2", "ses_3", "ses_4"]) storage.kept.set(key, EMPTY)
		const day = 24 * 60 * 60_000
		/** The server starts on that day, and knows these. */
		const starts = async (at: number, ...known: string[]) => {
			const store = new Store(storage, async () => {})
			await store.forgetUnless(async (session) => known.includes(session), at * day)
			return store
		}
		const left = () => [...storage.kept.keys()].filter((key) => key.startsWith("ses_"))
		// None is sent yet in 1, 2 and 4: their displays stay.
		const store = await starts(1, "ses_3")
		expect(left()).toEqual(["ses_1", "ses_2", "ses_3", "ses_4"])
		// 1 gets a message, and 2 another tab.
		await store.change("ses_2", (canvas) => show(canvas, file("a"), false, user))
		await starts(5, "ses_1", "ses_3")
		await starts(8, "ses_1", "ses_3")
		expect(left()).toEqual(["ses_1", "ses_2", "ses_3"])
		await starts(12, "ses_1", "ses_3")
		expect([...storage.kept.keys()]).toEqual(["ses_1", "ses_3"])
		await expect(new Store(storage, async () => {}).forgetUnless(() => Promise.reject(new Error("no answer")))).rejects.toThrow("no answer")
		expect(storage.kept.size).toBe(2)
	})
})
