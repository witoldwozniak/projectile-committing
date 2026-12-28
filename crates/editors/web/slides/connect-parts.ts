// Connects a page of Data or 3D Builds, whose files aren't read whole. The page asks for what it shows.

import { connect } from "../frame"
import { type Port, port } from "./connect"

export interface Asks {
  /** The file has changed: ask again. */
  changed(): void | Promise<void>
}

export function parts(make: (root: HTMLElement, port: Port) => Asks, name: string, kept: unknown) {
  const root = document.getElementById("root")!
  root.className = name
  let types = false
  let shown: Asks | undefined
  connect({
    text: () => "",
    busy: () => types,
    show() {
      if (shown) return shown.changed()
      shown = make(root, { ...port(kept), save: () => {}, typing: (on) => (types = on) })
    },
  })
}
