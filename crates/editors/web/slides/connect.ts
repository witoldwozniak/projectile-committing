// Connects a page of Slides or Design to its file. Both show one text, and hand back all of it.

import { ask, connect, tell } from "../frame"

/** What an editor asks of the window around it. */
export interface Port {
  /** `from` is the text that `text` was made from. */
  save(text: string, from: string): void
  /** Goes into the text box. `lines` are those of the file, the first and the last. Returns whether it got there. */
  comment(comment: { lines?: [number, number]; about: string; text: string }): Promise<boolean>
  /** Somebody wants to follow a link. The window decides whether it is opened. */
  link(address: string): void
  say(words: string): void
  /** Something small to have again the next time, as [kept]. */
  keep(value: unknown): void
  kept?: any
  typing(on: boolean): void
  /** Something is being saved until `done`. Until then the file isn't let go. */
  saving?(done: Promise<unknown>): void
  ask(what: object): Promise<any>
  /** Prints `html`, a page of paper for each slide. Returns what to say about it. */
  pdf(html: string): Promise<string>
  /** Has the page fill the screen, or no more. */
  present(on: boolean): void
  /** Has the browser save `file`. In the window, the display asks where. */
  download(file: Blob, name: string): void
}

let telling: Promise<unknown> = Promise.resolve()
const tells = (what: object) => {
  const did = tell(what)
  telling = Promise.all([telling, did])
  return did
}
/** Until the window has all that it was told. */
export const told = () => telling

/** The port, but for the file. */
export function port(kept: unknown): Omit<Port, "save" | "typing"> {
  return {
    comment: (comment) => tells({ comment }),
    link: (link) => void tells({ link }),
    say: (say) => void (say && tells({ say })),
    keep: (keep) => void tells({ keep }),
    kept: kept ?? undefined,
    ask,
    pdf: print,
    download,
    present,
  }
}

export interface Shown {
  show(text: string): void | Promise<void>
  /** Takes in what is still open: a text that somebody types, and a comment that they haven't sent. */
  finish(): void
  /** Is ready for the keyboard, with the title open when the file is a fresh one. */
  begin(fresh: boolean): Promise<void>
}

export function text(make: (root: HTMLElement, port: Port) => Shown, name: string, kept: unknown) {
  const root = document.getElementById("root")!
  root.className = name
  let source = ""
  let types = false
  let changed = () => {}
  const shown = make(root, {
    ...port(kept),
    save(text) {
      source = text
      changed()
    },
    typing(on) {
      types = on
      changed()
    },
  })
  changed = connect({
    text: () => source,
    busy: () => types,
    begin: (fresh) => shown.begin(fresh),
    async finish() {
      shown.finish()
      await told()
    },
    show(text) {
      source = text
      shown.show(text)
    },
  })
}

async function present(on: boolean) {
  // The window does it for its own browser. Any other can by itself.
  if (await tells({ present: on })) return
  if (on) await document.documentElement.requestFullscreen?.().catch(() => {})
  else if (document.fullscreenElement) await document.exitFullscreen()
}

function download(file: Blob, name: string) {
  const link = Object.assign(document.createElement("a"), { href: URL.createObjectURL(file), download: name })
  link.click()
  // The browser reads it after this.
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000)
}

/** Prints with the browser that shows this. Its dialog saves a PDF too. */
async function print(html: string) {
  const frame = document.createElement("iframe")
  // Scripts stay out here as well. Printing opens a dialog, which is a modal one.
  frame.setAttribute("sandbox", "allow-same-origin allow-modals")
  frame.style.cssText = "position:fixed;width:0;height:0;border:0"
  const loaded = new Promise((done) => frame.addEventListener("load", done, { once: true }))
  frame.srcdoc = html
  document.body.append(frame)
  await loaded
  frame.contentWindow!.addEventListener("afterprint", () => frame.remove(), { once: true })
  frame.contentWindow!.print()
  return ""
}
