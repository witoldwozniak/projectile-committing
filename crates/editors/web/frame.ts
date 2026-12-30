// What every editor in a browser has in common: how it gets its file and hands back what the user changed. The other side
// is ../src/server.rs, which says what is asked and answered.
import { useWindowsClipboard } from "./clipboard"
import { type Words, fields } from "./words"

export interface Editor {
  /** Shows the text of the file, in place of what is shown. `first` is the first time. Whatever the editor makes of the
   * text at once is no change by the user. Throws when it can't. */
  show(text: string, first: boolean): void
  /** The whole file as the editor writes it now. */
  text(): string
  /** Whether the user is in the middle of something, such as a line that is being drawn. Nothing new is shown then. */
  busy(): boolean
  /** What counts in `text`, when the editor also changes it by itself later, such as by calculating. As long as that stays
   * the same after a turn was shown, nothing is sent. */
  counts?(text: string): string
  /** Whether the user has changed anything since the last `show`, for an editor that also changes its text by itself then.
   * Until they have, nothing is sent. */
  changed?(): boolean
  /** The file is about to be closed: take in what is still open, such as a cell that somebody types in. What `text` says
   * after that is sent. */
  finish?(): void | Promise<void>
  /** The user made this file or came to it, and it gets the keyboard now: whatever they would write in first is ready for the
   * next key. `fresh`: the file is as a new one is, so its title can be typed over. */
  begin?(fresh: boolean): void | Promise<void>
  /** What somebody types and `text` doesn't have yet, for an editor whose fields of the page don't have it. */
  open?(): Words[]
}

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms))

// The number that the window gave this page, once it did.
let opened = (_: number) => {}
let refused = (_: Error) => {}
const viewing = new Promise<number>((done, fail) => ([opened, refused] = [done, fail]))
viewing.catch(() => {})
const closed = "This file was closed, or it is open in another place."

/** This page is being left: its tab is closed, or it is loaded again. */
let leaving = false
globalThis.window?.addEventListener("pagehide", () => (leaving = true), true)
/** It may be about to be left. The person can still stay. */
let begins = false
globalThis.window?.addEventListener("beforeunload", () => (begins = true), true)
globalThis.window?.addEventListener("pageshow", () => (leaving = false), true)
/** What browsers still send for a page that is left, all together, is 64 KB. */
const SMALL = 60_000

const post = (path: string, body: string) =>
  fetch(path, { method: "POST", body, keepalive: leaving && new Blob([body]).size < SMALL })

/** Has the window do something: see `Told` in ../src/lib.rs. Returns whether it did. If not, the user has been told. */
export async function tell(what: object): Promise<boolean> {
  const answer = await post(`tell?viewer=${await viewing}`, JSON.stringify(what)).catch(() => {})
  if (answer?.status !== 204 && answer?.status !== 200) say("The window didn't take this. Please try again.")
  return answer?.status === 204
}

/** Asks the `Answers` of a file that isn't read whole. Throws what they say went wrong. */
export async function ask(what: object) {
  const viewer = await viewing
  let answer: Response
  let said: { ok?: any; error?: string } = {}
  try {
    answer = await post(`ask?viewer=${viewer}`, JSON.stringify(what))
    // A long answer, such as a picture, can also be cut off after its beginning.
    if (answer.ok) said = await answer.json()
  } catch {
    // Leaving the page cuts off what is on its way, and then there is nobody to tell. That comes a little before the page
    // hears that it is left.
    await wait(begins ? 3000 : 100)
    if (leaving) return new Promise<never>(() => {})
    throw new Error("The window doesn't answer.")
  }
  if (answer.status === 410) throw new Error(closed)
  if (answer.status === 400) throw new Error("This is too long.")
  if (!answer.ok) throw new Error(`The window said ${answer.status}.`)
  if (said.error !== undefined) throw new Error(said.error)
  return said.ok
}

/** What this page last had the window keep for this file, or `null`. */
export async function kept(): Promise<any> {
  const answer = await fetch("kept").catch(() => {})
  return answer?.ok ? answer.json() : null
}

/** Redoing has two keys, and people know one of them. An editor that hears only `heard` gets it for the other one too. */
export function redoWithBoth(heard: "y" | "shift+z") {
  window.addEventListener(
    "keydown",
    (event) => {
      const { ctrlKey, metaKey, altKey, shiftKey } = event
      const pressed = (shiftKey ? "shift+" : "") + event.key.toLowerCase()
      const other = heard === "y" ? "shift+z" : "y"
      if (!(ctrlKey || metaKey) || altKey || pressed !== other) return
      event.preventDefault()
      event.stopImmediatePropagation()
      const y = heard === "y"
      const [key, code, keyCode] = y ? ["y", "KeyY", 89] : ["Z", "KeyZ", 90]
      const says = { key, code, keyCode, which: keyCode, ctrlKey, metaKey, shiftKey: !y, bubbles: true, cancelable: true }
      event.target?.dispatchEvent(new KeyboardEvent("keydown", says as KeyboardEventInit))
    },
    true,
  )
}

/** Keeps an editor from outside from leading anywhere, such as to its makers' pages. A link that the user put into the
 * file goes through `tell`. */
export function stay() {
  const outside = (event: Event) => {
    const link = (event.target as Element | null)?.closest?.("a[href]") as HTMLAnchorElement | null
    if (link && link.origin !== location.origin) event.preventDefault()
  }
  for (const kind of ["click", "auxclick"]) document.addEventListener(kind, outside, true)
  document.addEventListener("submit", (event) => event.preventDefault(), true)
  window.open = () => null
}

/** Runs `editor`. Call what it returns whenever something may have changed, or a cell or the like opens or ends. */
export function connect(editor: Editor): () => void {
  // 0 until the window knows this page.
  let viewer = 0
  let turn = -1
  // What the editor made of the text of this turn by itself, and what was last sent.
  let before = ""
  // Unknown while something is on its way, and after its answer was lost.
  let sent: string | undefined = ""
  // The user has changed something since this turn was shown.
  let worked = false
  let touched = false
  let shows = false
  let sending: Promise<void> | undefined
  let over = false
  let told = false
  // The words about that which are still on their way.
  let telling: Promise<unknown> = Promise.resolve()
  // The window has asked this page to finish, so it waits by itself and may end it.
  let finishing = false
  let closing = false
  // What is open, as the window last heard it.
  let heard = "[]"

  /** Whether nobody but the editor has made `after` out of what was shown. */
  function isByItself(after: string) {
    if (worked) return false
    return editor.changed?.() === false || (!!editor.counts && editor.counts(after) === editor.counts(before))
  }

  /** Sends what the user changed since the last time, until there is nothing more. */
  async function send() {
    while (touched && !over && turn >= 0) {
      // An editor reports several changes in one step. Those behind the first would find this at its end already.
      await wait(0)
      touched = false
      const after = editor.text()
      if (after === sent || isByItself(after)) continue
      worked = true
      sent = undefined
      try {
        // With what is still open, so that the window never has words in both or in neither.
        const open = editor.open?.() ?? fields()
        await answered(post(`change?viewer=${viewer}`, JSON.stringify({ turn, before, after, open })))
        heard = JSON.stringify(open)
        // The file is gone, and that has just been said.
        if (over) return
        sent = after
        say("")
      } catch (why) {
        // It is sent again, so it isn't lost as long as the page is there.
        touched = true
        say(`Your changes haven't been saved: ${reason(why)}. Trying again…`)
        await wait(1000)
      }
      await wait(50)
    }
  }

  /** Tells the window whether the user is in the middle of something. */
  function tellBusy() {
    // What the user was in the middle of is known only here until it has been sent.
    // While the file closes, that is so for every change: an editor can end a cell before its text has it, and then nobody
    // counts it as open any more.
    const busy = editor.busy() || ((told || finishing) && (touched || !!sending))
    if (busy === told || !viewer || over) return
    told = busy
    // One after the other: each has a connection of its own, and the window believes the last one that arrives.
    telling = telling
      .then(() => post(`busy?viewer=${viewer}&now=${Number(busy)}`, ""))
      .catch(() => {
        // Told anew with the next change.
        if (told === busy) told = !busy
      })
  }

  /** Tells the window what is open, so that the words outlive this page. */
  async function tellOpen() {
    if (!viewer || over) return
    const open = JSON.stringify(editor.open?.() ?? fields())
    if (open === heard) return
    // What was open a moment ago is on its way into the file. Until it is there, the window keeps the words.
    if (open === "[]" && (touched || sending || editor.busy())) return
    const before = heard
    heard = open
    const answer = await post(`words?viewer=${viewer}`, open).catch(() => {})
    // It is told again the next time.
    if (answer?.status !== 204 && heard === open) heard = before
  }

  function changed() {
    // Nothing that comes before the file is the user's, and the file waits until nothing is left to be sent.
    if (shows || turn < 0) return
    // The file was opened again, and somebody goes on.
    if (!finishing) closing = false
    touched = true
    tellBusy()
    sending ??= send().finally(() => {
      sending = undefined
      tellBusy()
      if (touched && !over && turn >= 0) changed()
    })
  }

  function end() {
    over = true
    refused(new Error(closed))
    say(closed, { "Use it here": () => location.reload() })
  }

  async function listen() {
    if (!viewer) {
      const open = await answered(post("open", ""))
      viewer = open.viewer
      if (open.clipboard) useWindowsClipboard((what) => `${what}?viewer=${viewer}`)
    }
    opened(viewer)
    while (!over) {
      const next: { turn: number; text: string; mixed: boolean } | undefined = await answered(
        fetch(`next?viewer=${viewer}&after=${turn}`),
      )
      if (!next) continue
      // What the user did meanwhile goes out first. The window brings it together with this, which makes another turn.
      if (editor.busy() || touched || sending) {
        while (editor.busy() || touched || sending) await wait(50)
        continue
      }
      shows = true
      try {
        editor.show(next.text, turn < 0)
      } finally {
        shows = false
      }
      turn = next.turn
      before = sent = editor.text()
      worked = next.mixed
      touched = false
      document.documentElement.dataset.turn = String(turn)
      say("")
    }
  }

  /** Gets the editor ready for the keyboard. The window keeps the keys that come before that. */
  async function begins(fresh: boolean) {
    while (turn < 0 && !over) await wait(10)
    try {
      if (!over && !editor.busy()) await editor.begin?.(fresh)
    } finally {
      await post(`begun?viewer=${viewer}`, "").catch(() => {})
    }
  }

  /** Waits until the file is about to be closed, and sends everything then. The window says here too that the page gets the
   * keyboard. */
  async function last() {
    while (!viewer) await wait(50)
    while (!over) {
      const asked = await fetch(`finish?viewer=${viewer}`).catch(() => undefined)
      if (asked?.status === 410) return
      if (asked?.status !== 200) {
        if (asked?.status !== 204) await wait(1000)
        continue
      }
      const { begin } = await asked.json()
      if (begin) {
        // Not waited for: the file can be closed before it has come.
        void begins(begin.fresh)
        continue
      }
      finishing = closing = true
      // Before the first turn the editor may not be there, and the user can't have done anything.
      if (turn >= 0) {
        await editor.finish?.()
        changed()
        while ((touched || sending) && !over) await wait(10)
      }
      await tellOpen()
      await telling
      finishing = false
      await post(`finished?viewer=${viewer}`, "").catch(() => undefined)
    }
  }

  /** The page is left without the window asking first. There is no time to wait, so what is open is taken in and sent at
   * once. */
  function left() {
    if (over || turn < 0) return
    editor.finish?.()
    tellOpen()
    const after = editor.text()
    if (after === sent || isByItself(after)) return
    // What the editor still holds on to isn't in this, and the window has to know.
    const last = Number(!editor.busy())
    post(`change?viewer=${viewer}&last=${last}`, JSON.stringify({ turn, before, after })).catch(() => {})
    if (last) told = false
  }
  // A test of this file alone has no window.
  globalThis.window?.addEventListener("pagehide", left)
  globalThis.window?.addEventListener("beforeunload", (event) => {
    // Too much to be sent on the way out, so the browser asks the person to stay.
    const waits = editor.busy() || touched || sending
    if (!over && !closing && waits && editor.text().length * 2 > SMALL) event.preventDefault()
  })

  /** `undefined` when there is nothing to say. */
  async function answered(asked: Promise<Response>) {
    const answer = await asked
    if (answer.status === 410) end()
    else if (answer.status === 200) return answer.json()
    else if (answer.status !== 204) throw new Error(`The window said ${answer.status}`)
  }

  async function run() {
    while (!over) {
      await listen().catch(async (why) => {
        say(`${reason(why)}. Trying again…`)
        await wait(1000)
      })
    }
  }
  run()
  last()
  // A test of this file alone has no page.
  if (globalThis.document) setInterval(tellOpen, 500)
  return changed
}

const reason = (why: unknown) => (why instanceof TypeError ? "The window doesn't answer" : String((why as Error).message ?? why))

/** Says something above the editor, or nothing. */
function say(words: string, buttons: Record<string, () => void> = {}) {
  document.getElementById("says")?.remove()
  if (!words) return
  const bar = document.createElement("div")
  bar.id = "says"
  bar.setAttribute("role", "alert")
  bar.style.cssText =
    "position:fixed;inset:0 0 auto;z-index:9999;display:flex;gap:12px;align-items:center;padding:8px 16px;" +
    "background:#222327;color:#dfe0e3;border-bottom:1px solid #28282d;font:15px/20px system-ui,sans-serif"
  const text = document.createElement("span")
  text.textContent = words
  text.style.flex = "1"
  bar.append(text)
  for (const [label, act] of Object.entries(buttons)) {
    const button = document.createElement("button")
    button.textContent = label
    button.style.cssText = "background:#2c2c30;color:inherit;border:0;border-radius:4px;padding:5px 12px;font:inherit"
    button.onclick = act
    bar.append(button)
  }
  document.body.append(bar)
}
