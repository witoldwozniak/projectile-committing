import { UniverSheetsCorePreset } from "@univerjs/preset-sheets-core"
import "@univerjs/preset-sheets-core/lib/index.css"
import english from "@univerjs/preset-sheets-core/locales/en-US"
import { CommandType, LocaleType, createUniver } from "@univerjs/presets"
import type { ICellData, IWorkbookData } from "@univerjs/presets"
import { connect, redoWithBoth, stay, tell } from "../frame"
import "./style.css"

stay()
redoWithBoth("y")

const { univerAPI: api } = createUniver({
  locale: LocaleType.EN_US,
  locales: { [LocaleType.EN_US]: english },
  darkMode: true,
  presets: [
    UniverSheetsCorePreset({
      container: "root",
      // An agent writes formulas without their values, or changes a number and not the total.
      formula: { initialFormulaComputing: 0 },
    }),
  ],
})

const book = () => api.getActiveWorkbook()!

/** The user has changed something since the file was shown. */
let changedByUser = false

/** What Univer writes in place of a value that it can't calculate. */
const ERROR = /^#(NAME\?|REF!|VALUE!|DIV\/0!|N\/A|NUM!|NULL!|CALC!|SPILL!|CYCLE!|CONNECT!|ERROR!)$/
const isError = (value: unknown) => typeof value === "string" && ERROR.test(value)
/** Stands in a cell whose value can't be calculated here, such as one from another program, with the value that the file
 * has. It moves along with its cell. */
const STORED = "storedValue"

/** The cells as the file has them, until the user changes something. */
let known: Record<string, Cells | undefined> = {}

/** Univer has calculated `cells`. When a value is lost by that though the user hasn't done anything, the file keeps it. */
function keepValues(id: string, cells: Cells) {
  for (const [row, columns] of Object.entries(cells))
    for (const [column, { v } = {} as ICellData] of Object.entries(columns ?? {}) as [string, ICellData | undefined][]) {
      const had = known[id]?.[row]?.[column]
      if (!isError(v) || had?.v === undefined || had.v === null || isError(had.v)) continue
      const cell = book().getSheetBySheetId(id)?.getSheet().getCellRaw(Number(row), Number(column))
      if (cell) cell.custom = { ...cell.custom, [STORED]: { v: had.v, t: had.t } }
    }
}

/** The user has written into `cells`, so what they wrote counts. */
function letGo(id: string, cells: Cells) {
  for (const [row, columns] of Object.entries(cells))
    for (const [column, wrote] of Object.entries(columns ?? {})) {
      // When rows come or go, Univer writes the formulas of the others anew, and nothing but them.
      if (wrote && Object.keys(wrote).every((name) => name === "f" || name === "si")) continue
      const cell = book().getSheetBySheetId(id)?.getSheet().getCellRaw(Number(row), Number(column))
      if (cell?.custom) delete cell.custom[STORED]
    }
}

/** The whole file, with the values that are kept in place of errors. */
function saved() {
  const data = book().save()
  for (const sheet of Object.values(data.sheets))
    for (const columns of Object.values((sheet.cellData ?? {}) as Cells))
      for (const [column, cell] of Object.entries(columns ?? {})) {
        const stored = cell?.custom?.[STORED]
        if (!cell || !stored) continue
        const { [STORED]: _, ...custom } = cell.custom!
        const { custom: __, ...rest } = cell
        const plain: ICellData = Object.keys(custom).length ? { ...rest, custom } : rest
        // It has none for a moment while it is calculated.
        if ((cell.f || cell.si) && (isError(cell.v) || cell.v === undefined || cell.v === null)) {
          plain.v = stored.v
          if (stored.t === undefined) delete plain.t
          else plain.t = stored.t
        }
        columns![column] = plain
      }
  return data
}

type Cells = Record<string, Record<string, ICellData | null> | undefined>

/** Agents and other programs write `null` for what isn't there. Univer only takes that where nothing is written. */
function without(all: object) {
  return Object.fromEntries(Object.entries(all).filter(([, value]) => value !== null))
}

const changed = connect({
  text: () => JSON.stringify(saved()),
  changed: () => changedByUser,
  show(file, first) {
    const data: Partial<IWorkbookData> = without(JSON.parse(file))
    data.sheets = Object.fromEntries(Object.entries(data.sheets!).map(([id, sheet]) => [id, without(sheet)]))
    let at: { sheet: string; range?: string; row: number; column: number } | undefined
    if (!first) {
      const sheet = book().getActiveSheet()
      const { sheetViewStartRow: row, sheetViewStartColumn: column } = sheet.getScrollState()
      at = { sheet: sheet.getSheetId(), range: sheet.getActiveRange()?.getA1Notation(), row, column }
      api.disposeUnit(book().getId())
    }
    known = Object.fromEntries(Object.entries(data.sheets).map(([id, sheet]) => [id, structuredClone(sheet!.cellData) as Cells]))
    changedByUser = false
    api.createWorkbook({ locale: LocaleType.EN_US, ...data })
    // Where the user was.
    const sheet = at && book().getSheetBySheetId(at.sheet)
    if (at && sheet) {
      book().setActiveSheet(sheet)
      if (at.range) sheet.getRange(at.range).activate()
      sheet.scrollToCell(at.row, at.column, 0)
    }
  },
  busy: () => !!api.getActiveWorkbook()?.isCellEditing(),
  async begin() {
    // Nothing hears a key before the cells are drawn.
    while (!document.documentElement.dataset.ready) await new Promise((done) => setTimeout(done, 10))
    const sheet = book().getActiveSheet()
    if (!sheet.getActiveRange()) sheet.getRange("A1").activate()
    document.querySelector<HTMLElement>("[contenteditable=true]")?.focus()
  },
  async finish() {
    await api.getActiveWorkbook()?.endEditingAsync(true)
  },
  open: () => (typed && api.getActiveWorkbook()?.isCellEditing() ? [typed] : []),
  // It calculates all formulas once more after it has opened a file.
  counts(text) {
    const data: IWorkbookData = JSON.parse(text)
    for (const sheet of Object.values(data.sheets))
      for (const row of Object.values((sheet.cellData ?? {}) as Cells))
        for (const cell of Object.values(row ?? {}))
          if (cell?.f || cell?.si) {
            delete cell.v
            delete cell.t
          }
    return JSON.stringify(data)
  },
})

api.addEvent(api.Event.CommandExecuted, ({ type, id, params, options }) => {
  if (type !== CommandType.MUTATION) return
  const { subUnitId, cellValue } = (params ?? {}) as { subUnitId?: string; cellValue?: Cells }
  const cells = id === "sheet.mutation.set-range-values" && subUnitId !== undefined ? cellValue : undefined
  if (options?.fromFormula) {
    if (cells && !changedByUser) keepValues(subUnitId!, cells)
  } else if (!options?.onlyLocal && !NOT_THE_USER.test(id)) {
    changedByUser = true
    if (cells) letGo(subUnitId!, cells)
  }
  changed()
})

/** What is typed in an open cell isn't in the sheet yet, and Univer finds out by itself how high a row has to be. */
const NOT_THE_USER = /^doc\.|auto-height/

/** What is typed in the cell that is open. Univer draws it, so no field of the page has it. */
let typed: { where: string; text: string } | undefined
api.addEvent(api.Event.SheetEditStarted, () => void (typed = undefined))
api.addEvent(api.Event.SheetEditChanging, ({ worksheet, row, column, value }) => {
  typed = { where: `cell ${worksheet.getRange(row, column).getA1Notation()}`, text: value.toPlainText().replace(/\r?\n$/, "") }
})

// A cell opens and ends without a change of the file. Whether it is open can only be asked a moment later.
for (const event of [api.Event.SheetEditStarted, api.Event.SheetEditEnded]) api.addEvent(event, () => void setTimeout(changed))

// Univer has no pictures here, and would leave one out without a word.
window.addEventListener(
  "paste",
  (event) => {
    const { clipboardData, target } = event
    const [text, html] = ["text/plain", "text/html"].map((kind) => clipboardData?.getData(kind) ?? "")
    if (html && !/<table/i.test(html) && /\n./.test(text)) {
      // Univer puts paragraphs of other programs into one cell, one right behind the other. As lines, each gets its own.
      event.preventDefault()
      event.stopImmediatePropagation()
      const lines = new DataTransfer()
      lines.setData("text/plain", text)
      target?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: lines, bubbles: true, cancelable: true }))
      return
    }
    const isPicture = [...(clipboardData?.files ?? [])].some(({ type }) => type.startsWith("image/"))
    if (isPicture && !text) void tell({ say: "A sheet can't hold pictures here, so nothing was pasted." })
  },
  true,
)

// A click on the cells, or on the gray picture that Univer shows until they are drawn, takes the keyboard from the hidden
// field that Univer types in. After the cells it comes back a moment later, after the gray picture never. A key that is
// pressed without it would be lost.
window.addEventListener(
  "mousedown",
  (event) => {
    const field = document.activeElement as HTMLElement | null
    const target = event.target as Element
    if (target.closest("canvas, [aria-busy=true]") && field?.isContentEditable) event.preventDefault()
  },
  true,
)

// The tests wait for this: nothing hears a key before it.
api.addEvent(api.Event.LifeCycleChanged, ({ stage }) => {
  if (stage === api.Enum.LifecycleStages.Rendered) document.documentElement.dataset.ready = "yes"
})
