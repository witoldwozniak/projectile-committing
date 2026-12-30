// Many files are open at once, as on a display with many tabs. The other tests have one program for each file, and here one
// has them all.
import { type ChildProcess, spawn } from "node:child_process"
import { once } from "node:events"
import { mkdtempSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createInterface } from "node:readline"
import { expect, test } from "@playwright/test"

const program = join(import.meta.dirname, "../../../target/debug/examples/open")
/** A browser has six connections for one address. Each page keeps some of them, to hear what is new. */
const names = [...Array(7).keys()].map((at) => `talk ${at}.slides.html`)

let folder: string
let child: ChildProcess
test.beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), "editors-"))
  const env = { ...process.env, RUNE_DIRS_ROOT: join(folder, "kept") }
  child = spawn(program, [folder, ...names], { stdio: ["pipe", "pipe", "inherit"], env })
})
test.afterEach(async () => {
  const gone = once(child, "exit")
  child.kill()
  await gone
  rmSync(folder, { recursive: true })
})

test("the seventh file opens and saves as fast as the first", async ({ context }) => {
  const addresses = new Map<string, string>()
  createInterface(child.stdout!).on("line", (line) => {
    const { path, address } = JSON.parse(line)
    if (address) addresses.set(path, address)
  })
  await expect.poll(() => addresses.size).toBe(names.length)
  for (const name of names) {
    const page = await context.newPage()
    await page.goto(addresses.get(name)!)
    // All that waits for something new has 20 seconds, so what waits behind it takes longer than this.
    await expect(page.locator("html[data-turn]"), name).toBeAttached({ timeout: 10_000 })
    const inside = page.frameLocator(".stage iframe")
    await inside.locator("h1").dblclick()
    await page.keyboard.type("Harbor lights")
    await page.keyboard.press("Enter")
    await expect.poll(() => readFileSync(join(folder, name), "utf8"), { message: name, timeout: 10_000 }).toContain("Harbor lights")
  }
})
