// Connects a page of Slides or Design to its file. Both show one text, and hand back all of it.

import { ask, connect, tell } from "../frame"

/** What an editor asks of the window around it. */
export interface Port {
  /** `from` is the text that `text` was made from. */
  save(text: string, from: string): void
  /** Goes into the text box. `lines` are those of the file, the first and the last. */
  comment(comment: { lines?: [number, number]; about: string; text: string }): void
  /** Somebody wants to follow a link. The window decides whether it is opened. */
  link(address: string): void
  say(words: string): void
  /** Something small to have again the next time, as [kept]. */
  keep(value: unknown): void
  kept?: any
  typing(on: boolean): void
  ask(what: object): Promise<any>
  /** Prints `html`, a page of paper for each slide. Returns what to say about it. */
  pdf(html: string): Promise<string>
}

/** The port, but for the file. */
export function port(kept: unknown): Omit<Port, "save" | "typing"> {
  return {
    comment: (comment) => void tell({ comment }),
    link: (link) => void tell({ link }),
    say: (say) => void (say && tell({ say })),
    keep: (keep) => void tell({ keep }),
    kept: kept ?? undefined,
    ask,
    pdf: print,
  }
}

export interface Shown {
  show(text: string): void | Promise<void>
  finish(): void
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
    typing: (on) => (types = on),
  })
  // Leaving the page keeps what was typed.
  addEventListener("pagehide", () => shown.finish())
  changed = connect({
    text: () => source,
    busy: () => types,
    async show(text) {
      source = text
      await shown.show(text)
    },
  })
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
