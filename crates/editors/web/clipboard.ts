// The clipboard of a page that is drawn in the window. The browser there can't be used for it: on Wayland its clipboard isn't
// the user's, it knows only text, and it asks for a permission that pages don't get. So the window reads and writes the
// clipboard (`copy` and `paste` in ../src/server.rs), and here it looks to an editor as in any browser: `navigator.clipboard`
// works, and Ctrl+C, X and V make the events that they always make.

/** As the window has it. The image is PNG in Base64. */
interface Clip {
  text: string
  html?: string
  image?: string
}

const TEXT = "text/plain"
const HTML = "text/html"
const PNG = "image/png"

/** `where` gives the address at the window for `copy` and `paste`. */
export function useWindowsClipboard(where: (what: string) => string) {
  /** The page stands still until the window has answered, which takes a frame. Otherwise what is typed right behind a paste
   * would land before it, and a second paste could overtake the first. */
  const ask = (what: string, body = "") => {
    const asked = new XMLHttpRequest()
    asked.open("POST", where(what), false)
    asked.send(body)
    return asked
  }
  const write = (clip: Clip) => {
    if (ask("copy", JSON.stringify(clip)).status !== 204) throw new DOMException("The window didn't take it.", "NotAllowedError")
  }
  const read = (): Clip => {
    const answer = ask("paste")
    return answer.status === 200 ? JSON.parse(answer.responseText) : { text: "" }
  }

  const clipboard = {
    writeText: async (text: string) => write({ text }),
    readText: async () => read().text,
    async write(items: ClipboardItem[]) {
      const clip: Clip = { text: "" }
      for (const item of items) {
        const part = async (type: string) => (item.types.includes(type) ? item.getType(type) : undefined)
        clip.text += (await (await part(TEXT))?.text()) ?? ""
        clip.html ??= await (await part(HTML))?.text()
        const image = await part(PNG)
        if (image) clip.image ??= await base64(image)
      }
      write(clip)
    },
    async read() {
      const { text, html, image } = read()
      const parts: Record<string, Blob> = {}
      if (text) parts[TEXT] = new Blob([text], { type: TEXT })
      if (html) parts[HTML] = new Blob([html], { type: HTML })
      if (image) parts[PNG] = blob(image)
      return Object.keys(parts).length ? [new ClipboardItem(parts)] : []
    },
  }
  Object.defineProperty(navigator, "clipboard", { value: clipboard, configurable: true })

  // The editor hears the key first, as in any browser. What the browser would do then is done here, before the page hears
  // of anything else.
  let next: (() => void) | undefined
  const now = () => {
    const act = next
    next = undefined
    try {
      act?.()
    } catch (why) {
      console.warn(why)
    }
  }
  for (const event of ["keydown", "beforeinput", "compositionstart", "pointerdown"]) window.addEventListener(event, now, true)
  window.addEventListener(
    "keydown",
    (event) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey) return
      const key = event.key.toLowerCase()
      if (!["c", "x", "v"].includes(key) || (event.shiftKey && key !== "v")) return
      event.preventDefault()
      // An editor that prevents it has done all there is to do.
      let done = false
      event.preventDefault = () => void (done = true)
      next = () => {
        if (done) return
        if (key === "v") paste(event.shiftKey)
        else copy(key === "x")
      }
      setTimeout(now)
    },
    true,
  )

  const target = () => document.activeElement ?? document.body

  function copy(cut: boolean) {
    const data = new DataTransfer()
    const event = new ClipboardEvent(cut ? "cut" : "copy", { clipboardData: data, bubbles: true, cancelable: true })
    const at = target()
    if (!at.dispatchEvent(event)) {
      // An editor that writes by itself has left this empty.
      const text = data.getData(TEXT)
      const html = data.getData(HTML)
      if (text || html) write({ text, ...(html && { html }) })
      return
    }
    const text = picked(at)
    if (!text) return
    write({ text })
    if (cut) document.execCommand("delete")
  }

  function paste(plain: boolean) {
    const clip = read()
    const data = new DataTransfer()
    if (clip.text) data.setData(TEXT, clip.text)
    if (clip.html && !plain) data.setData(HTML, clip.html)
    if (clip.image && !clip.text) data.items.add(new File([blob(clip.image)], "image.png", { type: PNG }))
    if (!data.types.length) return
    const event = new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true })
    const at = target()
    if (at.dispatchEvent(event) && clip.text && isWritten(at)) document.execCommand("insertText", false, clip.text)
  }
}

const isField = (at: Element): at is HTMLInputElement | HTMLTextAreaElement =>
  at instanceof HTMLTextAreaElement || (at instanceof HTMLInputElement && at.selectionStart !== null)

const isWritten = (at: Element) => isField(at) || (at as HTMLElement).isContentEditable

/** The text that is selected. */
function picked(at: Element) {
  if (!isField(at)) return String(getSelection() ?? "")
  // Nobody copies a password.
  return at.type === "password" ? "" : at.value.slice(at.selectionStart ?? 0, at.selectionEnd ?? 0)
}

function blob(png: string) {
  return new Blob([Uint8Array.from(atob(png), (letter) => letter.charCodeAt(0))], { type: PNG })
}

async function base64(image: Blob) {
  const address = await new Promise<string>((done, fail) => {
    const reader = new FileReader()
    reader.onload = () => done(reader.result as string)
    reader.onerror = () => fail(reader.error)
    reader.readAsDataURL(image)
  })
  return address.slice(address.indexOf(",") + 1)
}
