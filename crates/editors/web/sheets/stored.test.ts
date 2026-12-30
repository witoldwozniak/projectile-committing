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

test("ten thousand of them take a moment", () => {
  const many = (value: (at: number) => unknown): Book => {
    const rows = Array.from({ length: 10_000 }, (_, at) => [at, { 0: { v: at }, 1: { f: `=FX(A${at + 1})`, v: value(at) }, 2: { f: "=FX(A:A)", v: value(-1) } }])
    return { sheets: { m: { name: "M", cellData: Object.fromEntries(rows) } } }
  }
  const [stored, began] = [new Stored(many((at) => at + 1)), performance.now()]
  expect(value(stored.fill(many(() => N)), "m", 9_999, 1)).toBe(10_000)
  expect(performance.now() - began).toBeLessThan(5_000)
})
