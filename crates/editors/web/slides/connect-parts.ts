// Connects a page of Data or 3D Builds, whose files aren't read whole. The page asks for what it shows.

import { connect } from "../frame"
import { type Port, port, told } from "./connect"

export interface Asks {
  /** The file has changed: ask again. */
  changed(): void | Promise<void>
  /** Takes in what is still open, and saves it. */
  finish(): Promise<unknown>
  /** Is ready for the keyboard. */
  begin?(): Promise<void>
}

export function parts(make: (root: HTMLElement, port: Port) => Asks, name: string, kept: unknown) {
  const root = document.getElementById("root")!
  root.className = name
  let types = false
  let saves = 0
  let shown: Asks | undefined
  const changed = connect({
    text: () => "",
    busy: () => types || saves > 0,
    begin: () => shown?.begin?.(),
    async finish() {
      await shown?.finish()
      await told()
    },
    show() {
      if (shown) shown.changed()
      else shown = make(root, { ...port(kept), save: () => {}, typing(on) {
          types = on
          changed()
        },
        saving(done) {
          saves++
          changed()
          done.finally(() => {
            saves--
            changed()
          })
        },
      })
    },
  })
}
