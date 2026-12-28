// For the tests of the editors: the real page in Chromium, the real program behind it (../examples/open.rs), and files on
// a disk that the test changes as an agent does.
import { setDefaultTimeout } from "bun:test"
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Browser, type Page, chromium } from "playwright-core"

export interface Stands {
  stands: "reads" | "shut" | "saved" | "open" | "unsaved" | "torn" | "closed"
  why?: string
}

setDefaultTimeout(60_000)
const program = join(import.meta.dir, "../../../target/debug/examples/open")
let browser: Promise<Browser> | undefined

/** Opens the file `name` with `text`, or a new one, and its page. */
export async function open(name: string, text?: string) {
  const folder = mkdtempSync(join(tmpdir(), "editors-"))
  const path = join(folder, name)
  if (text !== undefined) writeFileSync(path, text)
  const child = Bun.spawn([program, folder, name], { stdin: "pipe", stdout: "pipe", stderr: "inherit", env: { ...process.env } })
  let file: Stands = { stands: "reads" }
  let address: string | undefined
  const heard: any[] = []
  const listening = (async () => {
    let rest = ""
    const decoder = new TextDecoder()
    for await (const chunk of child.stdout) {
      const lines = (rest + decoder.decode(chunk, { stream: true })).split("\n")
      rest = lines.pop()!
      for (const line of lines.map((line) => JSON.parse(line))) {
        if (process.env.LOUD) console.log(line)
        if (line.file) ({ file, address } = line)
        else heard.push(line)
      }
    }
  })()
  browser ??= chromium.launch({ executablePath: process.env.CHROMIUM })
  const context = await (await browser).newContext({ viewport: { width: 960, height: 700 } })
  await context.grantPermissions(["clipboard-read", "clipboard-write"])
  const problems: string[] = []
  const outside: string[] = []
  const view = async () => {
    const page = await context.newPage()
    page.on("pageerror", (odd) => problems.push(String(odd)))
    page.on("console", (said) => {
      // Chromium refuses pages the event "unload", which Excalidraw still asks for. It uses others too.
      if (said.type() === "error" && !said.text().includes("unload is not allowed")) problems.push(said.text())
    })
    page.on("request", (request) => {
      const url = request.url()
      if (/^https?:/.test(url) && !url.startsWith(address!)) outside.push(url)
    })
    await page.goto(address!)
    return page
  }
  await until(() => file.stands !== "reads", "the file is read")
  const it = {
    path,
    problems,
    /** What the page asked of anything but the window. */
    outside,
    /** What was said to the user, put into the text box, or followed. */
    heard,
    page: undefined as unknown as Page,
    view,
    stands: () => file,
    address: () => address,
    text: () => readFileSync(path, "utf8"),
    json: () => JSON.parse(readFileSync(path, "utf8")),
    /** Somebody else writes the file. */
    write: (text: string) => writeFileSync(path, text),
    say(line: string) {
      child.stdin.write(`${line}\n`)
      child.stdin.flush()
    },
    async close() {
      await context.close()
      child.kill()
      await listening
      rmSync(folder, { recursive: true })
    },
  }
  if (address) it.page = await view()
  return it
}

export async function stop() {
  const last = browser
  // The next file of tests starts its own.
  browser = undefined
  await (await last)?.close()
}

export async function until(holds: () => unknown, what: string, ms = 10_000) {
  const end = Date.now() + ms
  while (!holds()) {
    if (Date.now() > end) throw new Error(`It never came to be that ${what}.`)
    await Bun.sleep(25)
  }
}

/** Waits for the page to show turn `turn` or a later one. */
export const turned = (page: Page, turn: number) =>
  page.waitForFunction((turn) => Number(document.documentElement.dataset.turn ?? -1) >= turn, turn, { timeout: 10_000 })
