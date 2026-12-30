// Opening a sheet changes nothing in its file, and a value that can't be calculated here stays.
import { expect, test } from "@playwright/test"
import { open, sleep, stop, turned, until } from "../test"

test.afterAll(stop)

/** As another program left it: with values that Univer can't calculate, and one of the clock. */
const cells = {
  0: {
    0: { f: '=GOOGLEFINANCE("X")', v: 12.5, t: 2 },
    1: { f: "=NOW()", v: 46000, t: 2 },
    2: { f: "=Gone!A1", v: "from elsewhere", t: 1 },
    3: { f: "=A1*2", v: 25, t: 2 },
  },
  1: { 0: { v: 3 }, 1: { f: "=A2*2", v: 1 }, 2: { f: "=NOTHING()" } },
}
const sheet = { id: "main", name: "Main", rowCount: 20, columnCount: 9, cellData: cells }
const text = JSON.stringify({ id: "book", name: "", sheetOrder: ["main"], styles: {}, sheets: { main: sheet } })

async function opened() {
  const it = await open("costs.sheet.json", text)
  await turned(it.page, 1)
  await it.page.locator("html[data-ready]").waitFor()
  // It calculates a moment later.
  await sleep(2500)
  return it
}

/** Types into the cell. The rows are 24 high and the columns 88 wide. */
async function type(page: Awaited<ReturnType<typeof open>>["page"], row: number, column: number, words: string) {
  await page.mouse.click(46 + 88 * column + 44, 124 + 24 * row + 12)
  await sleep(300)
  await page.keyboard.type(words)
  await page.keyboard.press("Enter")
}

test("a sheet that is only looked at isn't written, also not when its page goes", async () => {
  const it = await opened()
  expect(it.text()).toBe(text)
  // Looking around is no change either.
  await it.page.mouse.click(46 + 88 * 4 + 44, 124 + 24 * 5 + 12)
  await sleep(1500)
  await it.page.reload()
  await sleep(3000)
  expect(it.text()).toBe(text)
  it.say("close costs.sheet.json")
  await until(() => it.stands().stands === "closed", "it is closed")
  expect(it.text()).toBe(text)
  await it.close()
})

test("what can't be calculated keeps its value when another cell is changed", async () => {
  const it = await opened()
  await type(it.page, 1, 0, "7")
  const now = () => it.json().sheets.main.cellData
  await until(() => now()[1][1].v === 14, "it calculates")
  expect(now()[0][0]).toEqual(cells[0][0])
  expect(now()[0][2]).toEqual(cells[0][2])
  expect(now()[0][3]).toEqual(cells[0][3])
  // One without a value has nothing to keep.
  expect(now()[1][2].v).toBe("#NAME?")
  // An error that comes from what the user does is one.
  await type(it.page, 1, 0, "words")
  await until(() => now()[1][1].v === "#VALUE!", "the error is saved")
  expect(now()[0]).toMatchObject({ 0: cells[0][0], 2: cells[0][2], 3: cells[0][3] })
  // What the user writes over it counts, also when it can't be calculated.
  await type(it.page, 0, 0, "=NOTHING()")
  await until(() => now()[0][0].v === "#NAME?", "their own formula is saved")
  expect(JSON.stringify(it.json())).not.toContain("storedValue")
  await it.close()
})

test("a kept value moves with its cell", async () => {
  const it = await opened()
  await it.page.mouse.click(20, 124 + 12, { button: "right" })
  // In the middle of it is a field for how many.
  await it.page.getByText("rows above").click({ position: { x: 8, y: 8 } })
  const now = () => it.json().sheets.main.cellData
  await until(() => now()[1]?.[0]?.f === cells[0][0].f, "the row is added")
  expect(now()[1][0].v).toBe(12.5)
  expect(now()[1][3]).toEqual({ f: "=A2*2", v: 25, t: 2 })
  await it.close()
})
