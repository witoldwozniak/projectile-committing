// What somebody types in a page and that is in no change yet. The window has a copy of it, so that it outlives the page and
// the window: see ../src/words.rs.

export interface Words {
  /** What it is typed in, such as "cell B4". */
  where: string
  text: string
}

type Field = HTMLElement & { value?: string }

/** The fields that somebody typed in, until what is in them went somewhere. */
const typed = new Set<Field>()
const heard = new WeakSet<Document>()

/** Listens in `page` and in the pages inside of it that are ours, from the moment they are there. */
function hear(page: Document | null) {
  // Somebody else's page says nothing.
  if (!page || heard.has(page)) return
  heard.add(page)
  page.addEventListener("input", (event) => typed.add(event.composedPath()[0] as Field), true)
  // A line that is left is in a change then. Words of several lines, such as a comment, wait until they are sent.
  page.addEventListener("change", (event) => isLine(event.target as Field) && typed.delete(event.target as Field), true)
  page.addEventListener("load", (event) => hear((event.target as HTMLIFrameElement).contentDocument ?? null), true)
}
// A test of a file alone has no page.
if (globalThis.document) hear(document)

const isLine = (field: Field) => field.tagName === "INPUT"
const text = (field: Field) => field.value ?? (field.isContentEditable ? field.innerText : "")

function where(field: Field) {
  // A slide or a design is somebody's file, and could say anything there. Only fields of ours have a name.
  if (field.ownerDocument !== document) {
    return (field.ownerDocument.defaultView?.frameElement as HTMLElement | null)?.dataset.where ?? "a text"
  }
  const name = field.dataset.where ?? field.getAttribute("aria-label") ?? field.closest("label")?.firstChild?.textContent
  return field.dataset.where ?? (name ? `the field "${name.trim()}"` : "a text")
}

/** What is in the fields of this page that somebody typed in. */
export function fields(): Words[] {
  for (const field of typed) {
    if (!field.isConnected || !field.checkVisibility() || !text(field).trim()) typed.delete(field)
  }
  return [...typed].map((field) => ({ where: where(field), text: text(field) }))
}
