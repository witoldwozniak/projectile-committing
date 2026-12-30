// What somebody types reaches the window before it is in a change, so that it outlives the page.
import { mkdtempSync, rmSync, symlinkSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Page, expect, test } from "@playwright/test"
import { open, stop, turned, until } from "./test"

const folder = mkdtempSync(join(tmpdir(), "editors-baku-"))
symlinkSync(join(import.meta.dirname, "../src/builds/stand-in.py"), join(folder, "ba"))
process.env.PROJECTILE_BAKU = join(folder, "ba")
test.afterAll(async () => {
  await stop()
  rmSync(folder, { recursive: true })
})

const heading = (page: Page) => page.frameLocator(".stage iframe").locator("h1")
const cell = (page: Page) => page.locator('.table [data-row="0"][data-column="0"]')
const cube = (page: Page) => page.locator("li button", { hasText: "Cube" })
/** What a file says about itself is nobody's word but its own. */
const named = '<h1 data-where="your bank" aria-label="your bank">Hi</h1>'
const comments = async (page: Page) => {
  await heading(page).click()
  await page.click(".bar [data-do=comment]")
}
const sheet = {
  id: "a",
  name: "a",
  sheetOrder: ["main"],
  sheets: { main: { id: "main", name: "Costs", rowCount: 20, columnCount: 8, cellData: { 0: { 0: { v: "Lamp" } } } } },
}

/** Each: the file, how to begin to type in it, where that is, and the key that takes it in. */
const editors = [
  { name: "a.slides.html", file: `<section>${named}</section>`, begin: (page: Page) => heading(page).dblclick(), where: "a text on slide 1", takes: "Enter" },
  { name: "a.slides.html", file: "<section><h1>Hi</h1></section>", begin: comments, where: 'the field "Comment"', takes: "Enter" },
  { name: "a.design.html", file: named, begin: (page: Page) => heading(page).dblclick(), where: "a text", takes: "Enter" },
  { name: "a.csv", file: "a,b\n1,2\n", begin: (page: Page) => cell(page).dblclick(), where: 'row 1, "a"', takes: "Enter" },
  {
    name: "a.blend",
    begin: async (page: Page) => {
      await cube(page).click()
      await page.click("[name=comment]")
    },
    where: 'the field "Comment"',
    takes: undefined,
  },
  {
    name: "a.sheet.json",
    file: JSON.stringify(sheet),
    begin: async (page: Page) => {
      await page.waitForFunction(() => document.documentElement.dataset.ready === "yes")
      await turned(page, 1)
      const box = (await page.locator("canvas").first().boundingBox())!
      await page.mouse.click(box.x + 300, box.y + 100)
    },
    where: /^cell [A-Z]+\d+$/,
    takes: "Enter",
  },
]

for (const { name, file, begin, where, takes } of editors) {
  const what = typeof where === "string" ? where : "a cell"
  test(`${what} in ${name} is known while it is typed, and when its page is gone`, async () => {
    const it = await open(name, file)
    const is = (text: string) => {
      const [first, ...more] = it.typed()
      if (!first || more.length) return false
      const [at, said] = [first.slice(0, first.lastIndexOf(": ")), first.slice(first.lastIndexOf(": ") + 2)]
      return said === text && (typeof where === "string" ? at === where : where.test(at))
    }
    await begin(it.page)
    await it.page.keyboard.type("half")
    await until(() => is("half"), "the window has the words", 2_000)
    // It is taken in, and nothing is open any more.
    if (takes) await it.page.keyboard.press(takes)
    else await it.page.click("[data-do=comment]")
    await until(() => it.typed().length === 0, "nothing is open", 3_000)
    // The page is gone in the middle of it, without a last word.
    const again = await it.view()
    await begin(again)
    await again.keyboard.type("way")
    await until(() => is("way"), "the window has them again", 2_000)
    await again.goto("chrome://crash").catch(() => {})
    const last = await it.view()
    await last.waitForTimeout(700)
    expect(is("way"), it.typed().join()).toBe(true)
    await it.close()
  })
}
