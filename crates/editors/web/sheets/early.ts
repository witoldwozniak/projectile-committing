// What is clicked and pressed while Univer still loads a sheet. It shows a gray picture until then, which takes clicks and
// does nothing with them.
import { tell } from "../frame"

export const COVER = "[aria-busy=true]"

/**
 * What waits for the cells, in its order: words, a key such as Delete, or a click on the gray picture, which is meant for the
 * cell below it. Without the click, what is typed next would change another cell.
 */
const held: (string | KeyboardEvent | MouseEvent)[] = []
/** It is given to the cells, and what is pressed meanwhile comes after it. */
let givesBack = false

/** Set by `keepsWhatIsEarly`. */
let start: () => void

/**
 * Whether the user came to these cells: the window gave them the keyboard, or they were clicked. A click before there was a
 * page is heard by nobody, and what is typed after it would replace what the first cell has.
 */
let meant = false

export function mayWrite() {
  meant = true
}

const pause = () => new Promise<void>((done) => setTimeout(done))

function hold(what: string | KeyboardEvent | MouseEvent) {
  const last = held.at(-1)
  if (typeof what === "string" && typeof last === "string") held[held.length - 1] = last + what
  else held.push(what)
  void giveBack()
}

function click({ clientX, clientY, shiftKey }: MouseEvent) {
  const mouse = { clientX, clientY, shiftKey, bubbles: true, cancelable: true, pointerId: 1, pointerType: "mouse", isPrimary: true }
  const cells = document.elementsFromPoint(clientX, clientY).find((one) => one.matches("canvas"))
  if (!cells) return
  cells.dispatchEvent(new PointerEvent("pointerdown", { ...mouse, buttons: 1 }))
  cells.dispatchEvent(new PointerEvent("pointerup", mouse))
  mayWrite()
}

function press(what: string | KeyboardEvent) {
  start()
  if (typeof what === "string") return void document.execCommand("insertText", false, what)
  const { key, code, keyCode, ctrlKey, shiftKey, altKey, metaKey } = what
  const same = { key, code, keyCode, ctrlKey, shiftKey, altKey, metaKey, bubbles: true, cancelable: true }
  document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", same))
}

/** Gives the cells what waits, each in an event of its own: Univer isn't done with one before that. */
async function giveBack() {
  if (givesBack) return
  givesBack = true
  // The cells are there before the gray picture over them is gone.
  while (!document.documentElement.dataset.ready || !document.querySelector("canvas")) await new Promise((done) => setTimeout(done, 10))
  let lost: string | undefined
  for (let next = held.shift(); next !== undefined; next = held.shift()) {
    if (next instanceof MouseEvent) click(next)
    else if (meant) press(next)
    else lost = (lost ?? "") + (typeof next === "string" ? next : next.key === "Enter" || next.key === "Tab" ? " " : "")
    await pause()
  }
  if (lost !== undefined) {
    const words = lost.trim() && `: ${lost.trim()}`
    void tell({ say: `What you typed is lost, because the sheet wasn't there yet${words}` })
  }
  givesBack = false
}

const waits = () => givesBack || !document.documentElement.dataset.ready

function stop(event: Event) {
  event.preventDefault()
  event.stopImmediatePropagation()
}

/**
 * Keeps what the user does before the cells are there, and gives it to them then. `begins` picks a cell if none is
 * picked, and gives the keyboard to the field that Univer types in.
 *
 * This has to be called before Univer starts: it listens at the window too, and whoever came first hears a key first.
 */
export function keepsWhatIsEarly(begins: () => void) {
  start = begins
  window.addEventListener(
    "mousedown",
    (event) => {
      if ((event.target as Element).closest(COVER)) hold(event)
    },
    true,
  )

  window.addEventListener(
    "keydown",
    (event) => {
      if (!event.isTrusted || !waits()) return
      const { key, ctrlKey, altKey, metaKey } = event
      // What an input method writes comes without a key of its own, and pasting only comes from the browser.
      if (event.isComposing || ["Process", "Unidentified", "Dead", "Control", "Shift", "Alt", "AltGraph", "Meta"].includes(key)) return
      const isShortcut = (ctrlKey || altKey || metaKey) && !event.getModifierState("AltGraph")
      if (isShortcut && key.toLowerCase() === "v") return
      stop(event)
      hold(key.length === 1 && !isShortcut ? key : event)
    },
    true,
  )
  window.addEventListener(
    "beforeinput",
    (event) => {
      if (!event.isTrusted || !waits() || event.inputType !== "insertText" || !event.data) return
      stop(event)
      hold(event.data)
    },
    true,
  )
  window.addEventListener(
    "paste",
    (event) => {
      if (!event.isTrusted || !waits()) return
      stop(event)
      void tell({ say: "The sheet wasn't there yet, so nothing was pasted." })
    },
    true,
  )
}
