// Values of formulas that the file has and Univer can't calculate, such as one of a function that only another program knows.
//
// Whether such a value still holds follows from this alone: the same formula with the same values in it has the same result.
// So nothing has to be remembered about a cell, and it doesn't matter whether it was formatted, moved, or emptied and brought
// back. Once something that it is calculated from has changed, nobody knows the result, and the error is what is saved.

export interface Cell {
  v?: unknown
  t?: unknown
  f?: string | null
  si?: string | null
  /** A text with formats of its own. */
  p?: { body?: { dataStream?: string } } | null
}
type Cells = Record<string, Record<string, Cell | null> | null>
export interface Book {
  sheets: Record<string, { name?: string; cellData?: Cells }>
}

/** What Univer writes in place of a value that it can't calculate. */
const ERROR = /^#(NAME\?|REF!|VALUE!|DIV\/0!|N\/A|NUM!|NULL!|CALC!|SPILL!|CYCLE!|CONNECT!|ERROR!)$/
/** Without a value, or with an error. While Univer calculates, a cell has none for a moment. */
const isLost = (value: unknown) => value === undefined || value === null || value === "" || (typeof value === "string" && ERROR.test(value))

const isFormula = (cell: Cell | null | undefined) => !!(cell && (cell.f || cell.si))

/** The place of a cell or of several, maybe on another sheet: Sheet!$A$1:B2, A:A or 1:1. */
const PLACE =
  /(?:('(?:[^']|'')+'|[\p{L}_][\p{L}\p{N}_.]*)!)?(?:(\$?)([A-Z]{1,3})(\$?)(\d+)(?::(\$?)([A-Z]{1,3})(\$?)(\d+))?|(\$?)([A-Z]{1,3}):(\$?)([A-Z]{1,3})|(\$?)(\d+):(\$?)(\d+))(?![\p{L}\p{N}_(!.])/giu
/** Their result depends on where they stand, or on cells that the formula doesn't name. */
const ELSEWHERE = /\b(ROWS?|COLUMNS?|CELL|INDIRECT|OFFSET|SHEETS?|FORMULATEXT|ISFORMULA|SUBTOTAL|AGGREGATE)\s*\(/i

const columnOf = (letters: string) => [...letters.toUpperCase()].reduce((sum, letter) => sum * 26 + letter.charCodeAt(0) - 64, 0) - 1

/** The same short text for the same long one: an area can be a whole column. Two FNV-1a sums with different factors. */
function short(text: string) {
  if (text.length < 40) return text
  let [one, other] = [2166136261, 2166136261]
  for (let at = 0; at < text.length; at++) {
    one = Math.imul(one ^ text.charCodeAt(at), 16777619)
    other = Math.imul(other ^ text.charCodeAt(at), 1000003)
  }
  return `${text.length} ${one >>> 0} ${other >>> 0}`
}

/** Reads one version of the file. */
class Reader {
  private readonly byName: Map<string, string>
  private readonly shared = new Map<string, { f: string; row: number; column: number }>()
  private readonly known = new Map<string, string>()
  private readonly open = new Set<string>()
  private readonly rows = new Map<string, number[]>()

  /** `instead` says what a cell with a lost value has instead, if anybody knows. */
  constructor(
    readonly book: Book,
    private readonly instead: (key: string, at: string) => Cell | undefined = () => undefined,
  ) {
    this.byName = new Map(Object.entries(book.sheets).map(([id, sheet]) => [(sheet.name ?? "").toLowerCase(), id]))
    for (const [sheet, row, column, cell] of this.formulas())
      if (cell.f && cell.si) this.shared.set(`${sheet} ${cell.si}`, { f: cell.f, row, column })
  }

  *formulas(): Generator<[sheet: string, row: number, column: number, cell: Cell]> {
    for (const [sheet, { cellData }] of Object.entries(this.book.sheets))
      for (const [row, cells] of Object.entries(cellData ?? {}))
        for (const [column, cell] of Object.entries(cells ?? {})) if (isFormula(cell)) yield [sheet, Number(row), Number(column), cell!]
  }

  /** What stands for the result: the formula, and what is in all cells that it names. `undefined`: that can't be told. */
  key(sheet: string, row: number, column: number, cell: Cell): string | undefined {
    const at = `${sheet} ${row} ${column}`
    // It is calculated from itself.
    if (this.open.has(at)) return undefined
    // A formula that was filled in along a column stands only in the first cell.
    const first = cell.f ? { f: cell.f, row, column } : this.shared.get(`${sheet} ${cell.si}`)
    if (!first || ELSEWHERE.test(first.f)) return undefined
    this.open.add(at)
    try {
      const inputs: string[] = []
      let isClear = true
      const [down, right] = [row - first.row, column - first.column]
      const outside = first.f.split(/("(?:[^"]|"")*")/).map((part, index) => {
        if (index % 2) return part
        const without = part.replace(PLACE, (...found) => {
          const [, on, c1, left, r1, top, c2, end, r2, bottom, wc1, wide1, wc2, wide2, wr1, tall1, wr2, tall2] = found as string[]
          const name = on?.replace(/^'|'$/g, "").replaceAll("''", "'")
          // Two sheets, and all between them.
          if (name?.includes(":")) isClear = false
          const from = name === undefined ? sheet : this.byName.get(name.toLowerCase())
          const y = (fixed: string | undefined, text: string) => Number(text) - 1 + (fixed ? 0 : down)
          const x = (fixed: string | undefined, text: string) => columnOf(text) + (fixed ? 0 : right)
          const all = Infinity
          const area: [number, number, number, number] = left
            ? [y(r1, top!), x(c1, left), end ? y(r2, bottom!) : y(r1, top!), end ? x(c2, end) : x(c1, left)]
            : wide1 ? [0, x(wc1, wide1), all, x(wc2, wide2!)] : [y(wr1, tall1!), 0, y(wr2, tall2!), all]
          const values = from === undefined ? `no sheet ${name}` : this.values(from, area)
          if (values === undefined) isClear = false
          inputs.push(values ?? "")
          return "\u0001"
        })
        // The place is one end of a range, or the first cell of what a formula spills, or means the cell in this row.
        if (/[:@]\s*\u0001|\u0001\s*[:#]/.test(without)) isClear = false
        // Any other word that isn't a function is a name, which can stand for cells.
        if (/[\p{L}_][\p{L}\p{N}_.]*(?!\s*\(|[\p{L}\p{N}_.])/u.test(without.replace(/\b(TRUE|FALSE)\b/gi, "").replace(/\d+(\.\d+)?e[+-]?\d+/gi, "")) || without.includes("["))
          isClear = false
        return without.replace(/\s+/g, "").toUpperCase()
      })
      return isClear ? JSON.stringify([outside.join(""), inputs]) : undefined
    } finally {
      this.open.delete(at)
    }
  }

  /** What the cells of an area have, row by row. `undefined`: one of them is an error that can't be told apart. */
  private values(sheet: string, [y1, x1, y2, x2]: [number, number, number, number]): string | undefined {
    const name = `${sheet} ${y1} ${x1} ${y2} ${x2}`
    const known = this.known.get(name)
    if (known !== undefined) return known
    const data = this.book.sheets[sheet]!.cellData ?? {}
    // A column can have a hundred thousand rows, and most formulas name single cells.
    const sorted = (keys: object | null | undefined) => Object.keys(keys ?? {}).map(Number).sort((a, b) => a - b)
    const inside = (keys: () => number[], from: number, to: number) =>
      from === to ? [from] : keys().filter((at) => at >= Math.min(from, to) && at <= Math.max(from, to))
    const rows = () => {
      if (!this.rows.has(sheet)) this.rows.set(sheet, sorted(data))
      return this.rows.get(sheet)!
    }
    const all: unknown[] = []
    for (const row of inside(rows, y1, y2))
      for (const column of inside(() => sorted(data[row]), x1, x2)) {
        const cell = data[row]?.[column]
        const value = this.value(sheet, row, column, cell)
        if (value === undefined) return undefined
        if (value !== null) all.push([row - Math.min(y1, y2), column - Math.min(x1, x2), value])
      }
    const values = short(JSON.stringify(all))
    this.known.set(name, values)
    return values
  }

  /** `null` for an empty cell, `undefined` for a result that nobody knows. */
  private value(sheet: string, row: number, column: number, cell: Cell | null | undefined): unknown {
    if (!isFormula(cell)) return cell?.p?.body?.dataStream?.trimEnd() ?? cell?.v ?? null
    if (!isLost(cell!.v)) return cell!.v
    const key = this.key(sheet, row, column, cell!)
    return key === undefined ? undefined : this.instead(key, `${sheet} ${row} ${column}`)?.v
  }
}

interface Range {
  startRow: number
  endRow: number
  startColumn: number
  endColumn: number
}
/** What Univer says about a change of where cells are. */
export interface Move {
  subUnitId?: string
  range?: Partial<Range>
  from?: { subUnitId: string }
  to?: { subUnitId: string }
  fromRange?: Range
  toRange?: Range
}

/** A result of the file, in its cell. It goes along when that is moved. */
interface Spot {
  sheet: string
  row: number
  column: number
  key: string
  cell: Cell
}

/** The values of one file as it was opened. */
export class Stored {
  /** `null`: cells with this key have different values, as of a function that draws lots or asks for the weather. */
  private readonly byKey = new Map<string, Cell | null>()
  /** Where those cells are now. */
  private spots: Spot[] = []
  /** What went with its rows or columns, for when the user takes that back. */
  private readonly gone: { where: string; spots: Spot[] }[] = []
  /** The key of each result, and for one that an agent left behind the key that it belongs to. */
  private readonly keys = new Map<string, string>()

  /** `before` is the version that was shown before `book`, when it is the same file. */
  constructor(
    private readonly book: Book,
    before?: Stored,
  ) {
    const now = new Reader(book)
    const all: Spot[] = []
    for (const [sheet, row, column, cell] of now.formulas()) {
      if (isLost(cell.v)) continue
      const key = now.key(sheet, row, column, cell)
      if (key === undefined) continue
      // An agent that changes a number leaves the results as they were.
      const old = before?.book.sheets[sheet]?.cellData?.[row]?.[column]
      const isSame = isFormula(old) && old!.f === cell.f && old!.si === cell.si && old!.v === cell.v
      const at = `${sheet} ${row} ${column}`
      const belongs = (isSame && before!.keys.get(at)) || key
      this.keys.set(at, belongs)
      if (belongs !== key) continue
      const has = this.byKey.get(key)
      if (has === undefined) this.byKey.set(key, { v: cell.v, t: cell.t })
      else if (has && has.v !== cell.v) this.byKey.set(key, null)
      all.push({ sheet, row, column, key, cell: { v: cell.v, t: cell.t } })
    }
    this.spots = all.filter(({ key }) => this.byKey.get(key) === null)
  }

  /** Univer has carried out `id`, which may have moved cells. */
  moved(id: string, { subUnitId, range, from, to, fromRange, toRange }: Move) {
    const what = /^sheet\.mutation\.(?:(insert|remove)-(row|col)s?|(?:move|reorder)-(?:range|rows|columns))$/.exec(id)
    if (!what || !this.spots.length && !this.gone.length) return
    const [, change, line] = what
    if (change) {
      const is = line === "row" ? "row" : "column"
      const [first, last] = line === "row" ? [range!.startRow!, range!.endRow!] : [range!.startColumn!, range!.endColumn!]
      const [count, where] = [last - first + 1, `${subUnitId} ${line} ${first} ${last}`]
      const on = (spot: Spot, from: number) => spot.sheet === subUnitId && spot[is] >= from
      if (change === "insert") {
        for (const spot of this.spots) if (on(spot, first)) spot[is] += count
        if (this.gone.at(-1)?.where === where) this.spots.push(...this.gone.pop()!.spots)
      } else {
        const goes = (spot: Spot) => on(spot, first) && spot[is] <= last
        this.gone.push({ where, spots: this.spots.filter(goes) })
        this.spots = this.spots.filter((spot) => !goes(spot))
        for (const spot of this.spots) if (on(spot, first)) spot[is] -= count
      }
    } else if (id.endsWith("move-range") && from && to && fromRange && toRange) {
      const isIn = (spot: Spot, sheet: string, area: Range) =>
        spot.sheet === sheet && spot.row >= area.startRow && spot.row <= area.endRow && spot.column >= area.startColumn && spot.column <= area.endColumn
      const carried = this.spots.filter((spot) => isIn(spot, from.subUnitId, fromRange))
      this.spots = this.spots.filter((spot) => carried.includes(spot) || !isIn(spot, to.subUnitId, toRange))
      for (const spot of carried) {
        spot.sheet = to.subUnitId
        spot.row += toRange.startRow - fromRange.startRow
        spot.column += toRange.startColumn - fromRange.startColumn
      }
    } else {
      // Which one went where isn't followed, and a wrong value is worse than none.
      this.spots = this.spots.filter((spot) => spot.sheet !== subUnitId)
      this.gone.length = 0
    }
  }

  /** Puts the values that the file had in place of errors in `book`, where they still hold. */
  fill(book: Book) {
    const own = new Map(this.spots.map((spot) => [`${spot.sheet} ${spot.row} ${spot.column}`, spot]))
    const find = (key: string, at: string) => {
      const [has, spot] = [this.byKey.get(key), own.get(at)]
      return has === null ? (spot?.key === key ? spot.cell : undefined) : has
    }
    const now = new Reader(book, find)
    const lost = [...now.formulas()].filter(([, , , cell]) => isLost(cell.v))
    const found = lost.map(([sheet, row, column, cell]) => {
      const key = now.key(sheet, row, column, cell)
      return key === undefined ? undefined : find(key, `${sheet} ${row} ${column}`)
    })
    lost.forEach(([, , , cell], at) => {
      const had = found[at]
      if (!had) return
      cell.v = had.v
      if (had.t === undefined || had.t === null) delete cell.t
      else cell.t = had.t
    })
    return book
  }
}
