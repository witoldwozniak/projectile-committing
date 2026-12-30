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

/** Two sums of a text: FNV-1a with different factors, mixed once more so that every bit of them counts. */
function sums(text: string): [number, number] {
  let [one, other] = [2166136261, 2166136261]
  for (let at = 0; at < text.length; at++) {
    one = Math.imul(one ^ text.charCodeAt(at), 16777619)
    other = Math.imul(other ^ text.charCodeAt(at), 1000003)
  }
  const mixed = (sum: number) => {
    sum = Math.imul(sum ^ (sum >>> 16), 0x45d9f3b)
    return sum ^ (sum >>> 16)
  }
  return [mixed(one), mixed(other)]
}
/** The same short text for the same long one. */
const short = (text: string) => (text.length < 40 ? text : `${text.length} ${sums(text).join(" ")}`)

/** Counts the row of a cell in, so that the same values further down in an area make another sum. */
const FACTOR = 1664525
/** What takes it out again: their product is 1 in 32 bits. */
const BACK = (() => {
  let back = 1
  for (let turn = 0; turn < 5; turn++) back = Math.imul(back, 2 - Math.imul(FACTOR, back))
  return back
})()
const powers = [[1], [1]] as [number[], number[]]
/** `FACTOR` or `BACK` as often as `times` says. */
function power(which: 0 | 1, times: number) {
  const all = powers[which]
  while (all.length <= times) all.push(Math.imul(all.at(-1)!, which ? BACK : FACTOR))
  return all[times]!
}

/** The rows of a column added up, in the order in which they are put in, so that any part of it is the difference of two sums.
 * Running totals name ten thousand parts of the same column. */
class Column {
  private readonly one = [0]
  private readonly other = [0]
  private readonly count = [0]
  private readonly unknown = [0]
  adds = false

  get length() {
    return this.count.length - 1
  }

  put(value: unknown, row: number) {
    const last = this.length
    const has = value !== undefined && value !== null
    const [one, other] = has ? sums(JSON.stringify(value)) : [0, 0]
    this.one.push((this.one[last]! + Math.imul(one, power(0, row))) | 0)
    this.other.push((this.other[last]! + Math.imul(other, power(0, row))) | 0)
    this.count.push(this.count[last]! + Number(has))
    this.unknown.push(this.unknown[last]! + Number(value === undefined))
  }

  /** Those from number `from` up to `to` that were put in, whose first row is `row`. */
  part(from: number, to: number, row: number) {
    if (this.unknown[to]! > this.unknown[from]!) return undefined
    const between = (sum: number[]) => Math.imul((sum[to]! - sum[from]!) | 0, power(1, row))
    return [this.count[to]! - this.count[from]!, between(this.one), between(this.other)]
  }
}

interface Place {
  sheet: string
  row: number
  column: number
}
const nameOf = ({ sheet, row, column }: Place) => `${sheet} ${row} ${column}`
/** One formula needs the next, and so on, further than functions can call each other. This cell has to be worked out first. */
class Deep extends Error {
  /** `path` leads there. */
  constructor(
    readonly place: Place,
    readonly path: string[],
  ) {
    super("too deep")
  }
}
const DEEPEST = 100

/** Reads one version of the file. */
class Reader {
  private readonly byName: Map<string, string>
  private readonly shared = new Map<string, { f: string; row: number; column: number }>()
  private readonly open = new Set<string>()
  /** What waits for another cell to be worked out first. */
  private readonly waiting = new Set<string>()
  /** The results in place of lost values. `undefined`: nobody knows it. */
  private readonly results = new Map<string, unknown>()
  private readonly columns = new Map<string, Column>()
  /** How many rows a sheet has, and in which columns something is. */
  private readonly sizes = new Map<string, { rows: number; columns: number[] }>()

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
    const waits: Deep[] = []
    for (;;) {
      const first = waits.at(-1)
      try {
        if (!first) return this.keyOf(sheet, row, column, cell)
        this.result(first.place)
        waits.pop()!.path.forEach((name) => this.waiting.delete(name))
      } catch (deep) {
        if (!(deep instanceof Deep)) throw deep
        waits.push(deep)
        deep.path.forEach((name) => this.waiting.add(name))
      }
    }
  }

  private keyOf(sheet: string, row: number, column: number, cell: Cell): string | undefined {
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

  /** What the cells of an area have. `undefined`: one of them is an error that can't be told apart. */
  private values(sheet: string, [y1, x1, y2, x2]: [number, number, number, number]): string | undefined {
    const [top, bottom, left, right] = [Math.min(y1, y2), Math.max(y1, y2), Math.min(x1, x2), Math.max(x1, x2)]
    if (top === bottom && left === right) {
      const value = this.value(sheet, top, left)
      return value === undefined ? undefined : short(JSON.stringify(value))
    }
    const { rows, columns } = this.size(sheet)
    const to = Math.min(bottom + 1, rows)
    const all: unknown[] = []
    for (const column of columns) {
      if (column < left || column > right || top >= to) continue
      const part = this.part(sheet, column, top, to)
      if (!part) return undefined
      if (part[0]) all.push([column - left, ...part])
    }
    // Some functions count empty cells too.
    return short(JSON.stringify([bottom - top, right - left, all]))
  }

  private size(sheet: string) {
    if (!this.sizes.has(sheet)) {
      const [columns, rows] = [new Set<number>(), Object.entries(this.book.sheets[sheet]!.cellData ?? {})]
      for (const [, cells] of rows) for (const column in cells) columns.add(Number(column))
      const last = rows.reduce((last, [row]) => Math.max(last, Number(row)), -1)
      this.sizes.set(sheet, { rows: last + 1, columns: [...columns].sort((a, b) => a - b) })
    }
    return this.sizes.get(sheet)!
  }

  /** The rows from `from` up to `to` of a column. */
  private part(sheet: string, column: number, from: number, to: number) {
    const { rows } = this.size(sheet)
    // From the top, or from the bottom when a cell above is being worked out from these.
    const down = this.added(sheet, column, "down", to, (at) => at, from, to)
    if (down) return down.part(from, to, from)
    const up = this.added(sheet, column, "up", rows - from, (at) => rows - 1 - at, from, to)
    if (up) return up.part(rows - to, rows - from, from)
    const alone = new Column()
    for (let row = from; row < to; row++) {
      const value = this.value(sheet, row, column)
      if (value === undefined) return undefined
      alone.put(value, row)
    }
    return alone.part(0, to - from, from)
  }

  /** The sums of a column with the first `count` of its rows, in the order of `rowOf`, for those from `from` up to `to`.
   * `undefined`: one of them isn't worked out yet, and can't be now. */
  private added(sheet: string, at: number, way: string, count: number, rowOf: (at: number) => number, from: number, to: number) {
    const name = `${sheet} ${at} ${way}`
    let column = this.columns.get(name)
    if (!column) this.columns.set(name, (column = new Column()))
    if (column.length < count && !column.adds) {
      column.adds = true
      try {
        while (column.length < count) {
          const row = rowOf(column.length)
          const cell = `${sheet} ${row} ${at}`
          const [has, isOpen] = [this.cellAt(sheet, row, at), this.open.has(cell) || this.waiting.has(cell)]
          // One that isn't asked for may need the very cell that this is for.
          if (isFormula(has) && isLost(has!.v) && !this.results.has(cell) && (isOpen || row < from || row >= to)) break
          column.put(this.value(sheet, row, at), row)
        }
      } finally {
        column.adds = false
      }
    }
    return column.length >= count ? column : undefined
  }

  private cellAt(sheet: string, row: number, column: number) {
    return this.book.sheets[sheet]!.cellData?.[row]?.[column]
  }

  /** `null` for an empty cell, `undefined` for a result that nobody knows. */
  private value(sheet: string, row: number, column: number): unknown {
    const cell = this.cellAt(sheet, row, column)
    if (!isFormula(cell)) return cell?.p?.body?.dataStream?.trimEnd() ?? cell?.v ?? null
    return isLost(cell!.v) ? this.result({ sheet, row, column }) : cell!.v
  }

  /** What belongs in a cell with a lost value. */
  private result(place: Place): unknown {
    const name = nameOf(place)
    if (this.results.has(name)) return this.results.get(name)
    // It is calculated from itself.
    if (this.open.has(name) || this.waiting.has(name)) return undefined
    if (this.open.size > DEEPEST) throw new Deep(place, [...this.open])
    const { sheet, row, column } = place
    const key = this.keyOf(sheet, row, column, this.cellAt(sheet, row, column)!)
    const result = key === undefined ? undefined : this.instead(key, name)?.v
    this.results.set(name, result)
    return result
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
