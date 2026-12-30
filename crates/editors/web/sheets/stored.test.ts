import { expect, test } from "@playwright/test"
import { type Book, type Cell, Stored } from "./stored"

/** A book whose sheets have these cells, by their names. A text that starts with "=" is a formula: `["=A1", 5]`. */
function book(sheets: Record<string, Record<string, unknown>>): Book {
  const all = Object.entries(sheets).map(([name, cells]) => {
    const cellData: Record<string, Record<string, Cell>> = {}
    for (const [place, what] of Object.entries(cells)) {
      const [, column, row] = /^([A-Z])(\d+)$/.exec(place)!
      const cell = Array.isArray(what) ? { f: what[0], v: what[1] } : { v: what }
      ;(cellData[Number(row) - 1] ??= {})[column!.charCodeAt(0) - 65] = cell
    }
    return [name.toLowerCase(), { name, cellData }]
  })
  return { sheets: Object.fromEntries(all) }
}
const value = (book: Book, sheet: string, row: number, column: number) => book.sheets[sheet]!.cellData![row]![column]!.v
const N = "#NAME?"

const file = { Main: { A1: ['=FINANCE("X")', 12.5], B1: 3, C1: ["=A1*B1", 37.5], D1: ["=C1+1", 38.5], A2: ["=Gone!A1", "there"], B2: ["=SUM($A$1:B1)", 15.5] } }

test("a value holds as long as all that it is calculated from is the same", () => {
  const stored = new Stored(book(file))
  const lost = (more: object) =>
    stored.fill(book({ Main: { A1: ['=FINANCE("X")', N], B1: 3, C1: ["=A1*B1", N], D1: ["=C1+1", N], A2: ["=Gone!A1", N], B2: ["=SUM($A$1:B1)", N], ...more } }))
  const all = (book: Book) => [value(book, "main", 0, 0), value(book, "main", 0, 2), value(book, "main", 0, 3), value(book, "main", 1, 0), value(book, "main", 1, 1)]
  expect(all(lost({}))).toEqual([12.5, 37.5, 38.5, "there", 15.5])
  // While it is calculated there is none.
  expect(all(lost({ A1: ['=FINANCE("X")', undefined] }))).toEqual([12.5, 37.5, 38.5, "there", 15.5])
  expect(all(lost({ B1: 10 }))).toEqual([12.5, N, N, "there", N])
  // Another formula, and one that isn't known.
  expect(all(lost({ A1: ['=FINANCE("Y")', N] }))).toEqual([N, N, N, "there", N])
  // The person calculates it by hand.
  expect(all(lost({ A1: 12.5 }))).toEqual([12.5, 37.5, 38.5, "there", 15.5])
})

test("a larger range is another input, also when only empty cells came to it", () => {
  const blanks = (range: string, v: unknown) => book({ Main: { A1: 1, C9: [`=BLANKS(${range})`, v] } })
  const kept = (range: string) => value(new Stored(blanks("A1:B5", 9)).fill(blanks(range, N)), "main", 8, 2)
  expect([kept("A1:B5"), kept("A1:B6"), kept("A1:C5"), kept("B5:A1")]).toEqual([9, N, N, 9])
})

test("a value goes with its cell, and a sheet that comes is another one", () => {
  const stored = new Stored(book(file))
  const moved = stored.fill(book({ Main: { A2: ['=FINANCE("X")', N], B2: 3, C2: ["=A2*B2", N], A3: ["=Gone!A1", N] } }))
  expect([value(moved, "main", 1, 0), value(moved, "main", 1, 2), value(moved, "main", 2, 0)]).toEqual([12.5, 37.5, "there"])
  const there = stored.fill(book({ Main: { A2: ["=Gone!A1", N] }, Gone: { A1: 5 } }))
  expect(value(there, "main", 1, 0)).toBe(N)
})

test("a formula is the same with other spaces and capitals, but not when they are in a text", () => {
  const kept = (formula: string) =>
    value(new Stored(book({ Main: { A1: ['=GET("a B",B1)', 7] } })).fill(book({ Main: { A1: [formula, N] } })), "main", 0, 0)
  expect(kept('=get( "a B", b1 )')).toBe(7)
  expect(kept('=GET("a b",B1)')).toBe(N)
  expect(kept('=GET("aB",B1)')).toBe(N)
})

test("a formula that says less than it needs keeps nothing", () => {
  for (const formula of ["=RATE*2", "=INDIRECT(\"A1\")", "=ROW()*FX(1)", "=Table[Sum]", "=A9"]) {
    const has = { Main: { A9: [formula, 7] as [string, unknown] } }
    const lost = new Stored(book(has)).fill(book({ Main: { A9: [formula, N] } }))
    expect(value(lost, "main", 8, 0), formula).toBe(N)
  }
  for (const formula of ["=FX(TRUE,1.5e3)", '=FX("A1 [b] name")', "=FX(B:B)", "=FX(3:4)", "=FX('Main'!B2)", "=LOG10(FX(1))"]) {
    const has = { Main: { A9: [formula, 7] as [string, unknown], B2: 1 } }
    const lost = new Stored(book(has)).fill(book({ Main: { A9: [formula, N], B2: 1 } }))
    expect(value(lost, "main", 8, 0), formula).toBe(7)
  }
})

test("a formula that was filled in along a column is read from its first cell", () => {
  const filled = (values: unknown[], other = 2): Book => ({
    sheets: { m: { name: "M", cellData: {
      0: { 0: { v: 1 }, 1: { f: "=FX(A1,$A$1)", si: "s", v: values[0] } },
      1: { 0: { v: other }, 1: { si: "s", v: values[1] } },
    } } },
  })
  const both = (book: Book) => [value(book, "m", 0, 1), value(book, "m", 1, 1)]
  expect(both(new Stored(filled([10, 20])).fill(filled([N, N])))).toEqual([10, 20])
  expect(both(new Stored(filled([10, 20])).fill(filled([N, N], 3)))).toEqual([10, N])
})

test("a result that an agent left behind isn't taken for one", () => {
  const agent = { Main: { ...file.Main, B1: 4 } }
  const lost = () => book({ Main: { ...agent.Main, A1: ['=FINANCE("X")', N], C1: ["=A1*B1", N] } })
  expect(value(new Stored(book(agent), new Stored(book(file))).fill(lost()), "main", 0, 2)).toBe(N)
  expect(value(new Stored(book(agent), new Stored(book(file))).fill(lost()), "main", 0, 0)).toBe(12.5)
  // One that they have given another value counts.
  const right = { Main: { ...agent.Main, C1: ["=A1*B1", 50] } }
  expect(value(new Stored(book(right), new Stored(book(file))).fill(lost()), "main", 0, 2)).toBe(50)
  // It is still left behind when they write something else after that, until the old number is back.
  const [first, left] = [new Stored(book(file)), new Stored(book(agent), new Stored(book(file)))]
  const more = { Main: { ...agent.Main, A9: 1 } }
  expect(value(new Stored(book(more), new Stored(book(agent), first)).fill(lost()), "main", 0, 2)).toBe(N)
  const again = book({ Main: { ...file.Main, C1: ["=A1*B1", N] } })
  expect(value(new Stored(book(file), left).fill(again), "main", 0, 2)).toBe(37.5)
})

const twins = (above: number, first: unknown, second: unknown) =>
  book({ Main: { [`A${above + 1}`]: ["=DRAWN()", first], [`A${above + 2}`]: ["=DRAWN()", second], B9: 1 } })

test("of cells with the same formula and different values each keeps its own, where that is known", () => {
  const both = (book: Book, above = 0) => [value(book, "main", above, 0), value(book, "main", above + 1, 0)]
  const stored = new Stored(twins(0, "first", "second"))
  expect(both(stored.fill(twins(0, N, N)))).toEqual(["first", "second"])
  // Two rows more above them, and one of those goes.
  stored.moved("sheet.mutation.insert-row", { subUnitId: "main", range: { startRow: 0, endRow: 1 } })
  stored.moved("sheet.mutation.remove-rows", { subUnitId: "main", range: { startRow: 0, endRow: 0 } })
  expect(both(stored.fill(twins(1, N, N)), 1)).toEqual(["first", "second"])
  // The first one goes with its row, and comes back.
  const row = { subUnitId: "main", range: { startRow: 1, endRow: 1 } }
  stored.moved("sheet.mutation.remove-rows", row)
  expect(value(stored.fill(twins(0, N, N)), "main", 1, 0)).toBe("second")
  stored.moved("sheet.mutation.insert-row", row)
  expect(both(stored.fill(twins(1, N, N)), 1)).toEqual(["first", "second"])
  // The first is cut and put below the second.
  const at = (row: number) => ({ startRow: row, endRow: row, startColumn: 0, endColumn: 0 })
  const cut = { from: { subUnitId: "main" }, to: { subUnitId: "main" }, fromRange: at(1), toRange: at(3) }
  stored.moved("sheet.mutation.move-range", cut)
  expect(both(stored.fill(twins(2, N, N)), 2)).toEqual(["second", "first"])
  // After sorting nobody knows which is which.
  stored.moved("sheet.mutation.reorder-range", { subUnitId: "main" })
  expect(both(stored.fill(twins(2, N, N)), 2)).toEqual([N, N])
  // With the same value it doesn't matter.
  expect(both(new Stored(twins(0, 5, 5)).fill(twins(4, N, N)), 4)).toEqual([5, 5])
})

test("a place that is a part of something else can't be told", () => {
  for (const formula of ["=FX(Q1:Q4!B2)", "=FX('Q1:Q4'!B2)", "=FX(A1:INDEX(B1:B4,3))", "=FX(INDEX(B1:B4,3):A1)", "=FX(A1#)", "=FX(@A:A)"]) {
    const has = { Main: { A9: [formula, 7] as [string, unknown], A1: 1, B2: 1 }, Q4: { B2: 1 } }
    const lost = new Stored(book(has)).fill(book({ Main: { ...has.Main, A9: [formula, N] }, Q4: { B2: 1 } }))
    expect(value(lost, "main", 8, 0), formula).toBe(N)
  }
})

test("a formatted text counts as an input", () => {
  const formatted = (text: string, result: unknown) => {
    const all = book({ Main: { B1: ["=FX(A1)", result] } })
    all.sheets.main!.cellData![0]![0] = { p: { body: { dataStream: `${text}\r\n` } } }
    return all
  }
  const stored = () => new Stored(formatted("old", 7))
  expect(value(stored().fill(formatted("old", N)), "main", 0, 1)).toBe(7)
  expect(value(stored().fill(formatted("new", N)), "main", 0, 1)).toBe(N)
})

test("in any sheet, exactly what depends on a changed number is lost", () => {
  const [rows, columns] = [14, 4]
  for (let seed = 1; seed <= 1500; seed++) {
    let state = seed
    const random = (below: number) => (state = (Math.imul(state, 48271) >>> 0) % 2147483647) % below
    const all = Array.from({ length: rows * columns }, (_, at) => at)
    // A formula needs only cells that come before it in this order, wherever they stand, so there is no ring.
    const order = [...all].sort((a, b) => ((a * 7919 + seed * 104729) % 1009) - ((b * 7919 + seed * 104729) % 1009))
    const place = (at: number) => `${"ABCD"[at % columns]}${Math.floor(at / columns) + 1}`
    const needs = new Map<number, number[]>()
    const formulas = new Map<number, string>()
    order.forEach((cell, turn) => {
      if (turn < 3 || random(5) === 0) return
      const before = new Set(order.slice(0, turn))
      const one = order[random(turn)]!
      // As much of the column around it as comes before.
      const range = [one]
      while (before.has(range.at(-1)! + columns) && random(6)) range.push(range.at(-1)! + columns)
      const other = order[random(turn)]!
      needs.set(cell, [...range, other])
      formulas.set(cell, `=FX(${cell},${place(one)}:${place(range.at(-1)!)},${place(other)})`)
    })
    const book = (changed: number | undefined, isLost: boolean): Book => {
      const cellData: Record<number, Record<number, Cell>> = {}
      for (const cell of all) {
        const f = formulas.get(cell)
        const v = f ? (isLost ? N : cell + 1000) : cell === changed ? -1 : cell
        ;(cellData[Math.floor(cell / columns)] ??= {})[cell % columns] = f ? { f, v } : { v }
      }
      return { sheets: { m: { name: "M", cellData } } }
    }
    const changed = order[0]!
    const depends = new Set([changed])
    for (const cell of order) if (needs.get(cell)?.some((one) => depends.has(one))) depends.add(cell)
    const filled = new Stored(book(undefined, false)).fill(book(changed, true))
    const wrong = [...formulas.keys()].filter(
      (cell) => value(filled, "m", Math.floor(cell / columns), cell % columns) !== (depends.has(cell) ? N : cell + 1000),
    )
    expect(wrong.map(place), `seed ${seed}`).toEqual([])
  }
})

/** 10,000 rows, each with what `cells` says. */
const long = (cells: (row: number) => Record<number, Cell>): Book => ({
  sheets: { m: { name: "M", cellData: Object.fromEntries(Array.from({ length: 10_000 }, (_, at) => [at, cells(at + 1)])) } },
})
for (const [what, cells, wanted] of [
  ["formulas with a number and with a column", (row, v) => ({ 0: { v: row }, 1: { f: `=FX(A${row})`, v: v(row) }, 2: { f: "=FX(A:A)", v: v(-1) } }), 10_000],
  ["running totals", (row, v) => ({ 0: { v: row }, 1: { f: `=FX(A$1:A${row})`, v: v(row) } }), 10_000],
  ["balances, each from the one before", (row, v) => ({ 0: { v: row }, 1: { f: row > 1 ? `=B${row - 1}+A${row}` : "=FX(A1)", v: v(row) } }), 10_000],
  ["balances from the last to the first", (row, v) => ({ 0: { v: row }, 1: { f: row < 10_000 ? `=B${row + 1}+A${row}` : "=FX(A1)", v: v(row) } }), 10_000],
  ["totals of all totals above", (row, v) => ({ 0: { v: row }, 1: { f: row > 1 ? `=FX(B$1:B${row - 1})` : "=FX(A1)", v: v(row) } }), 10_000],
  ["totals of all totals below", (row, v) => ({ 0: { v: row }, 1: { f: row < 10_000 ? `=FX(B${row + 1}:B$10000)` : "=FX(A1)", v: v(row) } }), 10_000],
  ["sums of the two before, from an unknown one", (row, v) => ({ 1: { f: row > 2 ? `=B${row - 1}+B${row - 2}` : "=FX(ROW())", v: v(row) } }), N],
  ["a ring", (row, v) => ({ 1: { f: `=B${(row % 10_000) + 1}+B${((row + 1) % 10_000) + 1}`, v: v(row) } }), N],
] as [string, (row: number, v: (row: number) => unknown) => Record<number, Cell>, unknown][])
  test(`10,000 rows take a moment: ${what}`, () => {
    const file = (v: (row: number) => unknown) => long((row) => cells(row, v))
    const began = performance.now()
    // Nothing is lost, somebody else writes it again, and then all are.
    const stored = new Stored(file((row) => row), new Stored(file((row) => row)))
    stored.fill(file((row) => row))
    const known = performance.now() - began
    expect(value(stored.fill(file(() => N)), "m", 9_999, 1)).toBe(wanted)
    expect([known < 1_000, performance.now() - began < 5_000], `${known} and ${performance.now() - began}`).toEqual([true, true])
  })
