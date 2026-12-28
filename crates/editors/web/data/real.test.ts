// Data with the real reader behind the page.
import { type Page, expect, test } from "@playwright/test"
import { chmodSync, readdirSync, readFileSync } from "node:fs"
import { dirname } from "node:path"
import { open, stop, until } from "../test"

test.afterAll(stop)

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

test("a refused value goes back into its own row, or into none", async () => {
  const it = await open("a.csv", "name,size\nAnn,1\nBob,2\n")
  // An agent puts a row above while the user types into Bob's.
  await cell(it.page, 1, 1).dblclick()
  await it.page.keyboard.type("77")
  it.write("name,size\nEve,5\nAnn,1\nBob,2\n")
  await it.page.keyboard.press("Enter")
  await until(() => it.heard.length === 1, "it is refused")
  await cell(it.page, 2, 1).locator("textarea").waitFor()
  await it.page.keyboard.press("Enter")
  await until(() => it.text() === "name,size\nEve,5\nAnn,1\nBob,77\n", "it is in Bob's row")
  // Now Bob's row is gone, so there is no place for it.
  await cell(it.page, 2, 1).dblclick()
  await it.page.keyboard.type("88")
  it.write("name,size\nEve,5\nAnn,1\nZoe,3\n")
  await it.page.keyboard.press("Enter")
  await until(() => it.heard.length === 3, "it is said")
  expect(it.heard[2].said).toContain("88")
  expect(await it.page.locator(".typed").count()).toBe(0)
  expect(it.text()).toBe("name,size\nEve,5\nAnn,1\nZoe,3\n")
  await it.close()
})
