import { UniverSheetsCorePreset } from "@univerjs/preset-sheets-core"
import "@univerjs/preset-sheets-core/lib/index.css"
import english from "@univerjs/preset-sheets-core/locales/en-US"
import { CommandType, LocaleType, createUniver } from "@univerjs/presets"
import type { ICellData, IWorkbookData } from "@univerjs/presets"
import { connect, redoWithBoth, stay, tell } from "../frame"
import { type Book, type Move, Stored } from "./stored"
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

/** What the file has for formulas that Univer can't calculate. */
let stored: Stored | undefined

/** The whole file as it is saved. */
const saved = () => stored!.fill(book().save() as Book) as IWorkbookData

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
    stored = new Stored(structuredClone(data) as Book, stored)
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
  stored?.moved(id, params as Move)
  if (!options?.fromFormula && !options?.onlyLocal && !NOT_THE_USER.test(id)) changedByUser = true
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
    if (target.closest(`canvas, ${COVER}`) && field?.isContentEditable) event.preventDefault()
  },
  true,
)

/** A click on that gray picture is meant for the cell below it. Without it, what is typed next would replace another cell. */
let early: MouseEvent | undefined
const COVER = "[aria-busy=true]"

/** Gives the click to the cells, if they are there. */
function passOn() {
  if (!early || !document.documentElement.dataset.ready) return
  const { clientX, clientY } = early
  // The cells are there before the gray picture over them is gone.
  const cells = document.elementsFromPoint(clientX, clientY).find((one) => one.matches("canvas"))
  if (!cells && !document.querySelector("canvas")) return
  early = undefined
  if (!cells) return
  const at = { clientX, clientY, bubbles: true, cancelable: true, pointerId: 1, pointerType: "mouse", isPrimary: true }
  cells.dispatchEvent(new PointerEvent("pointerdown", { ...at, buttons: 1 }))
  cells.dispatchEvent(new PointerEvent("pointerup", at))
}

function waitForCells() {
  passOn()
  if (early) requestAnimationFrame(waitForCells)
}

window.addEventListener(
  "mousedown",
  (event) => {
    const waits = !!early
    early = event.button === 0 && (event.target as Element).closest(COVER) ? event : undefined
    if (early && !waits) requestAnimationFrame(waitForCells)
  },
  true,
)
for (const kind of ["keydown", "beforeinput"])
  window.addEventListener(
    kind,
    (event) => {
      passOn()
      // The cells aren't there yet, and the key would go into another one.
      if (!early) return
      event.preventDefault()
      event.stopImmediatePropagation()
    },
    true,
  )

// The tests wait for this: nothing hears a key before it.
api.addEvent(api.Event.LifeCycleChanged, ({ stage }) => {
  if (stage === api.Enum.LifecycleStages.Rendered) document.documentElement.dataset.ready = "yes"
})
