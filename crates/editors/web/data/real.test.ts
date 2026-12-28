// Data with the real reader behind the page.
import { afterAll, expect, test } from "bun:test"
import { chmodSync, readdirSync, readFileSync } from "node:fs"
import { dirname } from "node:path"
import { type Page } from "playwright-core"
import { open, stop, until } from "../test"

afterAll(stop)

const cell = (page: Page, row: number, column: number) =>
  page.locator(`.table [data-row="${row}"][data-column="${column}"]`)

test("a new table is made, changed by both, and opens again as it was", async () => {
  const it = await open("new.csv")
  await cell(it.page, 0, 1).dblclick()
  await it.page.keyboard.type("7")
  await it.page.keyboard.press("Enter")
  await until(() => it.text() === "Name,Value\nFirst,7\n", "the change is on disk")
  it.write(`${it.text()}Second,8\n`)
  await cell(it.page, 1, 0).filter({ hasText: "Second" }).waitFor()
  await it.page.click("[data-do=chart]")
  await it.page.locator("svg .bar").nth(1).waitFor()
  await it.page.close()
  const again = await it.view()
  await cell(again, 1, 1).filter({ hasText: "8" }).waitFor()
  // The chart is kept as well.
  await again.locator("svg .bar").nth(1).waitFor()
  expect(it.text()).toBe("Name,Value\nFirst,7\nSecond,8\n")
  expect([it.problems, it.outside, readdirSync(dirname(it.path))]).toEqual([[], [], ["new.csv"]])
  await it.close()
})

test("many cells typed quickly are all there", async () => {
  const it = await open("a.csv", "a,b\n1,2\n3,4\n5,6\n")
  await cell(it.page, 0, 0).click()
  for (const words of ["x", "y", "z"]) {
    await it.page.keyboard.type(words)
    await it.page.keyboard.press("Enter")
  }
  await until(() => it.text() === "a,b\nx,2\ny,4\nz,6\n", "all three are on disk")
  expect(it.heard).toEqual([])
  await it.close()
})

test("what can't be saved is said, and stays on the screen", async () => {
  const it = await open("a.csv", "a,b\n1,2\n")
  chmodSync(it.path, 0o444)
  await cell(it.page, 0, 0).dblclick()
  await it.page.keyboard.type("mine")
  await it.page.keyboard.press("Enter")
  await until(() => it.heard.length === 1, "it is said")
  expect(it.heard[0].said).toContain("can only be read")
  expect(await it.page.inputValue(".typed textarea")).toBe("mine")
  chmodSync(it.path, 0o644)
  await it.page.press(".typed textarea", "Enter")
  await until(() => it.text() === "a,b\nmine,2\n", "the change is on disk")
  await it.close()
})

test("a broken file says so, and is shown once it is whole", async () => {
  const it = await open("a.json", '[{"a": 1}')
  await until(() => it.heard.length > 0, "it is said")
  expect(it.heard[0].said).toContain("ends in the middle")
  it.write('[{"a": 1}]')
  await cell(it.page, 0, 0).filter({ hasText: "1" }).waitFor()
  expect(readFileSync(it.path, "utf8")).toBe('[{"a": 1}]')
  await it.close()
})
