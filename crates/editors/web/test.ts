// For the tests of the editors: the real page in Chromium, the real program behind it (../examples/open.rs), and files on
// a disk that the test changes as an agent does.
import { spawn } from "node:child_process"
import { once } from "node:events"
import { setTimeout as sleep } from "node:timers/promises"
import { existsSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Browser, type Page, chromium } from "@playwright/test"

export interface Stands {
  stands: "reads" | "shut" | "saved" | "open" | "unsaved" | "torn" | "closed"
  why?: string
}

const program = join(import.meta.dirname, "../../../target/debug/examples/open")
/** What is open, for the words of a failure. */
const files = new Set<() => string>()
let browser: Promise<Browser> | undefined

/** Opens the file `name` with `text`, or a new one, and its page. `clipboard`: it is drawn in the window, whose clipboard
 * holds that. Otherwise it is in a browser of its own. */
export async function open(name: string, text?: string, clipboard?: string) {
  const folder = mkdtempSync(join(tmpdir(), "editors-"))
  const path = join(folder, name)
  if (text !== undefined) writeFileSync(path, text)
  // What it keeps for itself goes with the folder.
  const kept = { RUNE_DIRS_ROOT: join(folder, "kept") }
  const env = { ...process.env, ...kept, ...(clipboard !== undefined && { CLIPBOARD: clipboard }) }
  const child = spawn(program, [folder, name], { stdio: ["pipe", "pipe", "inherit"], env })
  let file: Stands = { stands: "reads" }
  let address: string | undefined
  let typed: { path: string; where: string; text: string }[] = []
  const heard: any[] = []
  const said: string[] = []
  let ended: string | undefined
  child.on("exit", (code, signal) => (ended = `the program ended: ${signal ?? code}`))
  let rest = ""
  child.stdout.setEncoding("utf8").on("data", (chunk: string) => {
    const lines = (rest + chunk).split("\n")
    rest = lines.pop()!
    for (const line of lines.map((line) => JSON.parse(line))) {
      if (line.file) ({ file, address } = line)
      else if (line.open) typed = line.open
      else heard.push(line)
      if (line.said) said.push(line.said)
    }
  })
  browser ??= chromium.launch({ executablePath: process.env.CHROMIUM })
  const context = await (await browser).newContext({ viewport: { width: 960, height: 700 } })
  // The display's browser gives nobody a permission.
  if (clipboard === undefined) await context.grantPermissions(["clipboard-read", "clipboard-write"])
  const problems: string[] = []
  // Also what no test looks for: `close` says it.
  const thrown: string[] = []
  const outside: string[] = []
  // When the page sent what, as cut out of the end of it.
  const log: string[] = []
  const view = async () => {
    const page = await context.newPage()
    page.on("pageerror", (odd) => {
      problems.push(String(odd))
      thrown.push(String(odd))
    })
    page.on("console", (said) => {
      // Chromium refuses pages the event "unload", which Excalidraw still asks for. It uses others too.
      if (said.type() === "error" && !said.text().includes("unload is not allowed")) problems.push(said.text())
    })
    page.on("request", (request) => {
      const url = request.url()
      if (url.includes("change?")) log.push(`${Math.round(performance.now())} sent ${request.postData()?.length}`)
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
    /** What the window knows of what is typed and in no change yet. */
    typed: () => typed.map(({ where, text }) => `${where}: ${text}`),
    /** What was said to the user. */
    said: () => said,
    address: () => address,
    text: () => readFileSync(path, "utf8"),
    json: () => JSON.parse(readFileSync(path, "utf8")),
    /** Somebody else writes the file. */
    write(text: string) {
      // In one step, so that nobody reads half of it.
      writeFileSync(`${path}.half`, text)
      renameSync(`${path}.half`, path)
    },
    say(line: string) {
      child.stdin.write(`${line}\n`)
    },
    async close() {
      files.delete(about)
      await context.close()
      const gone = once(child, "exit")
      child.kill()
      // It has to have lived until here.
      if (ended) throw new Error(ended)
      await gone
      rmSync(folder, { recursive: true })
      if (thrown.length) throw new Error(`The page failed: ${thrown.join("; ")}`)
    },
  }
  const about = () => {
    const text = existsSync(path) ? it.text() : "There is no file."
    const seen = [`${name}: ${JSON.stringify(file)}`, `typed: ${JSON.stringify(typed)}`, ended ?? "the program runs", ...said, text, ...log, ...problems]
    return seen.join("\n")
  }
  files.add(about)
  if (address) it.page = await view()
  return it
}

/** For the end of each file of tests. The next one starts a browser of its own. */
export async function stop() {
  const last = browser
  browser = undefined
  await (await last)?.close()
}

export { sleep }

export async function until(holds: () => unknown, what: string, ms = 10_000) {
  const end = Date.now() + ms
  while (!holds()) {
    if (Date.now() > end) {
      const seen = [...files].map((about) => about())
      throw new Error([`It never came to be that ${what}.`, ...seen].join("\n\n"))
    }
    await sleep(25)
  }
}

/** Waits for the page to show turn `turn` or a later one. */
export const turned = (page: Page, turn: number) =>
  page.waitForFunction((turn) => Number(document.documentElement.dataset.turn ?? -1) >= turn, turn, { timeout: 10_000 })
