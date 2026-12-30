// Data with the real reader behind the page.
import { type Page, expect, test } from "@playwright/test"
import { chmodSync, readdirSync, readFileSync, rmSync } from "node:fs"
import { dirname } from "node:path"
import { open, sleep, stop, until } from "../test"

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

/** The table is drawn anew after every save. Each round is another moment for a key to fall into that. */
test("many cells typed quickly are all there, each in its own place", async () => {
  const rows = 30
  const it = await open("a.csv", `a,b\n${"1,2\n".repeat(rows)}`)
  await cell(it.page, 0, 0).click()
  for (let row = 0; row < rows; row++) {
    await it.page.keyboard.type(`x${row}`)
    await it.page.keyboard.press("Enter")
    if (row % 3 === 0) await sleep(row)
  }
  const wanted = `a,b\n${Array.from({ length: rows }, (_, row) => `x${row},2\n`).join("")}`
  await expect.poll(() => it.text()).toBe(wanted)
  expect([it.heard, it.problems]).toEqual([[], []])
  await it.close()
})

test("a column of numbers typed into rows that aren't here yet is in the file, each at its own place", async () => {
  const rows = Array.from({ length: 5000 }, (_, row) => `n${row},0`)
  const it = await open("a.csv", `a,b\n${rows.join("\n")}\n`)
  // The answer with the rows comes late, as from a large file on a busy computer.
  let late = 0
  await it.page.route("**/ask?*", async (route) => {
    if (route.request().postData()?.includes('"rows"')) {
      late++
      await sleep(400)
    }
    await route.continue()
  })
  await cell(it.page, 0, 1).click()
  await it.page.keyboard.press("Control+ArrowDown")
  await it.page.keyboard.press("Control+End")
  for (let up = 0; up < 12; up++) await it.page.keyboard.press("ArrowUp")
  for (let row = 4987; row < 4999; row++) {
    await it.page.keyboard.type(String(row * 3))
    await it.page.keyboard.press("Enter")
    rows[row] = `n${row},${row * 3}`
  }
  await expect.poll(() => it.text(), { timeout: 20_000 }).toBe(`a,b\n${rows.join("\n")}\n`)
  expect(late).toBeGreaterThan(0)
  expect([it.heard, it.problems]).toEqual([[], []])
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

test("a file that somebody else is still writing isn't called broken", async () => {
  const it = await open("a.json", '[{"a": 1}]')
  await cell(it.page, 0, 0).filter({ hasText: "1" }).waitFor()
  // In pieces, as a program does that is slow. Each is there long enough to be read.
  for (const piece of ["", '[{"a"', '[{"a": 2}, {"a"', '[{"a": 2}, {"a": 3}]']) {
    it.write(piece)
    await sleep(400)
  }
  await cell(it.page, 1, 0).filter({ hasText: "3" }).waitFor()
  expect([it.heard, it.problems]).toEqual([[], []])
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

for (const [what, theirs] of Object.entries({
  "there are two rows like it": "Name,Value\nBob,2\nAnn,1\nBob,2\n",
  "somebody took it away": "Name,Value\nNew,0\nAnn,1\n",
  "somebody else changed its value": "Name,Value\nAnn,1\nBob,5\n",
  "its column has another name": "Name,Size\nAnn,1\nBob,2\n",
  "its column was moved": "Value,Name\n1,Ann\n2,Bob\n",
})) {
  test(`a refused value is said and written nowhere when ${what}`, async () => {
    const it = await open("a.csv", "Name,Value\nAnn,1\nBob,2\n")
    await cell(it.page, 1, 1).dblclick()
    await it.page.keyboard.type("22")
    it.write(theirs)
    await it.page.keyboard.press("Enter")
    await until(() => it.heard.some((one) => one.said?.includes("22")), "what was typed is said")
    await it.page.keyboard.press("Enter")
    await sleep(300)
    expect(it.text()).toBe(theirs)
    await it.close()
  })
}

test("Delete on a number leaves nothing, and not a text", async () => {
  const it = await open("a.jsonl", '{"n": 5, "s": "x"}\n')
  await cell(it.page, 0, 0).click()
  await it.page.keyboard.press("Delete")
  await until(() => it.text() === '{"n": null, "s": "x"}\n', "it is null")
  await it.close()
})

test("what is typed into a file that was deleted stays on the screen, and is said when it closes", async () => {
  const it = await open("a.csv", "Name,Value\nAnn,1\nBob,2\n")
  await cell(it.page, 1, 1).dblclick()
  await it.page.keyboard.type("22")
  rmSync(it.path)
  await it.page.keyboard.press("Enter")
  await expect.poll(() => it.heard.length).toBeGreaterThan(0)
  await expect(cell(it.page, 1, 1).locator("textarea")).toHaveValue("22")
  it.say("close a.csv")
  await expect.poll(() => it.heard.some((one) => one.said?.includes("You wrote: 22"))).toBe(true)
  await it.close()
})

for (const where of ["the window", "a browser"]) {
  test(`cells are pasted from the picked one on, cut, and undone as one, in ${where}`, async () => {
    const copied = "North\t7\r\nSouth\t8\r\n"
    const text = "name,size\nFern,3\n"
    const it = await open("a.csv", text, where === "the window" ? copied : undefined)
    if (where === "a browser") await it.page.evaluate((copied) => navigator.clipboard.writeText(copied), copied)
    const cell = (row: number, column: number) => it.page.locator(`[data-row="${row}"][data-column="${column}"]`)
    await cell(0, 0).click()
    await it.page.keyboard.press("Control+v")
    await until(() => it.text() === "name,size\nNorth,7\nSouth,8\n", "both rows are there")
    await it.page.keyboard.press("Control+z")
    await until(() => it.text() === text, "all of it is taken back")
    // It doesn't fit, and nothing is lost by that.
    await cell(0, 1).click()
    await it.page.keyboard.press("Control+v")
    await until(() => it.said().some((said) => said.includes("only 1 fit")), "it is said")
    expect(it.text()).toBe(text)
    await cell(0, 0).click()
    await it.page.keyboard.press("Control+x")
    await until(() => it.text() === "name,size\n,3\n", "the cell is cut")
    await cell(0, 1).click()
    await it.page.keyboard.press("Control+v")
    await until(() => it.text() === "name,size\n,Fern\n", "it is pasted")
    await it.page.keyboard.press("Control+a")
    expect(await it.page.evaluate(() => String(getSelection()))).toBe("")
    await it.close()
  })
}

test("a cell with a line break and a tab is copied and cut as one", async () => {
  for (const key of ["Control+c", "Control+x"]) {
    const it = await open("a.csv", 'a,b\n"one\ntwo\tthree",x\n1,2\n3,4\n')
    const cell = (row: number, column: number) => it.page.locator(`[data-row="${row}"][data-column="${column}"]`)
    await cell(0, 0).click()
    await it.page.keyboard.press(key)
    if (key === "Control+x") await until(() => it.text().includes("\n,x\n"), "the cell is cut")
    await cell(1, 1).click()
    await it.page.keyboard.press("Control+v")
    const first = key === "Control+x" ? "" : '"one\ntwo\tthree"'
    await until(() => it.text() === `a,b\n${first},x\n1,"one\ntwo\tthree"\n3,4\n`, "only that cell has it")
    await it.close()
  }
})
