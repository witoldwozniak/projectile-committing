import { readdirSync } from "node:fs"
import { join } from "node:path"
import type { Setup } from "../build"

const fonts = "node_modules/@excalidraw/excalidraw/dist/prod/fonts"
// Text in these gets a font of the computer. Xiaolai, the handwriting for Chinese, is 13 MB. Liberation is version 1.05,
// from before it got the Open Font License. The licenses of the others are in fonts.txt.
const left = ["Xiaolai", "Liberation"]
const families = readdirSync(join(import.meta.dir, "..", fonts)).filter((family) => !left.includes(family))
const files = families.flatMap((family) =>
  readdirSync(join(import.meta.dir, "..", fonts, family)).map((file) => `${family}/${file}`),
)

export default {
  files: Object.fromEntries(files.map((file) => [`fonts/${file}`, `${fonts}/${file}`])),
  // A third of the page would be for turning Mermaid diagrams into shapes.
  without: { "@excalidraw/mermaid-to-excalidraw": "no-mermaid.ts" },
  // Where it would look for a font that isn't beside the page. It stands in a template, and the address has to be whole.
  instead: { "`https://esm.sh/": "`${location.href}" },
} satisfies Setup
