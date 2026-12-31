// Opening a sheet changes nothing in its file, and a value that can't be calculated here stays.
import { expect, type Page, test } from "@playwright/test"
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

const place = (row: number, column: number) => [46 + 88 * column + 44, 124 + 24 * row + 12] as const

test("a kept value outlasts formatting, and being typed over or emptied and brought back", async () => {
  const it = await opened()
  const now = () => it.json().sheets.main.cellData
  const { page } = it
  await page.mouse.click(...place(0, 0))
  await sleep(300)
  await page.keyboard.press("Control+b")
  await until(() => now()[0][0].s, "it is bold")
  expect(now()[0][0]).toMatchObject(cells[0][0])
  await page.keyboard.press("Delete")
  await until(() => !now()[0][0]?.f, "it is empty")
  expect(now()[0][3].v).toBe(0)
  await page.keyboard.press("Control+z")
  await until(() => now()[0][0]?.f && now()[0][3].v === 25, "it is back")
  expect(now()[0][0]).toMatchObject(cells[0][0])
  await type(page, 0, 0, "4")
  await until(() => now()[0][3].v === 8, "the number is there")
  await page.keyboard.press("Control+z")
  await until(() => now()[0][0].f && now()[0][3].v === 25, "the formula is back")
  expect(now()[0][0]).toMatchObject(cells[0][0])
  expect(it.text()).not.toContain('"custom"')
  await it.close()
})

test("typing before the first calculation is done loses no value", async () => {
  const it = await open("costs.sheet.json", text)
  await turned(it.page, 1)
  await it.page.locator("html[data-ready]").waitFor()
  await it.page.mouse.click(...place(3, 0))
  await it.page.keyboard.type("1")
  await it.page.keyboard.press("Enter")
  const now = () => it.json().sheets.main.cellData
  await until(() => now()[3]?.[0]?.v === 1, "it is saved")
  await sleep(3000)
  expect(now()[0]).toMatchObject({ 0: cells[0][0], 2: cells[0][2], 3: cells[0][3] })
  await it.close()
})

test("a click before the cells are drawn picks the cell, and the next key doesn't replace another", async () => {
  const it = await open("early.sheet.json", text)
  await it.page.reload({ waitUntil: "commit" })
  const at = place(3, 0)
  await it.page.waitForFunction(([x, y]) => !!document.elementFromPoint(x!, y!)?.closest("[aria-busy=true]"), at, { polling: 1 })
  await it.page.mouse.click(...at)
  await it.page.locator("html[data-ready]").waitFor()
  await sleep(200)
  await it.page.keyboard.type("1")
  await it.page.keyboard.press("Enter")
  const now = () => it.json().sheets.main.cellData
  await until(() => now()[3]?.[0]?.v === 1, "it is saved")
  expect(now()[0][0]).toMatchObject(cells[0][0])
  await it.close()
})

/** A sheet that is loading, a click on A4 while its cells are covered, and `press` right after it. */
async function early(press: (page: Page) => Promise<void>, button: "left" | "right" = "left") {
  const old = Object.fromEntries([0, 1, 2, 3, 4, 5].map((row) => [row, { 0: { v: `old ${row + 1}` } }]))
  const it = await open("early.sheet.json", JSON.stringify({ ...JSON.parse(text), sheets: { main: { ...sheet, cellData: old } } }))
  await it.page.reload({ waitUntil: "commit" })
  const at = place(3, 0)
  await it.page.waitForFunction(([x, y]) => !!document.elementFromPoint(x!, y!)?.closest("[aria-busy=true]"), at, { polling: 1 })
  await it.page.mouse.click(...at, { button })
  await press(it.page)
  const now = () => [0, 1, 2, 3, 4, 5].map((row) => it.json().sheets.main.cellData[row]?.[0]?.v)
  const is = async (...changes: [number, string | undefined][]) => {
    const all = [0, 1, 2, 3, 4, 5].map((row) => `old ${row + 1}`) as (string | undefined)[]
    for (const [row, value] of changes) all[row] = value
    await until(() => JSON.stringify(now()) === JSON.stringify(all), `the cells are ${JSON.stringify(all)}`)
    await it.close()
  }
  return is
}

for (const wait of [0, 300, 600])
  for (const key of ["Delete", "Backspace"])
    test(`${key} ${wait} ms after a click on a loading sheet empties the clicked cell`, async () => {
      const is = await early(async (page) => {
        await sleep(wait)
        await page.keyboard.press(key)
        // Backspace opens the cell with nothing in it, as in other programs.
        if (key === "Backspace") await page.keyboard.press("Enter")
      })
      await is([3, undefined])
    })

test("keys that are pressed while a sheet loads all count, in their order", async () => {
  const is = await early(async (page) => {
    await page.keyboard.press("ArrowDown")
    await page.keyboard.type("abcdefghijklmnopqrstuvwxyz", { delay: 60 })
    await page.keyboard.press("Enter")
    await page.keyboard.press("Delete")
  })
  await is([4, "abcdefghijklmnopqrstuvwxyz"], [5, undefined])
})

test("what is typed between two clicks on a loading sheet stays in the first cell", async () => {
  const is = await early(async (page) => {
    await page.keyboard.type("one")
    await page.mouse.click(...place(1, 0))
    await page.keyboard.type("two")
    await page.keyboard.press("Enter")
  })
  await is([3, "one"], [1, "two"])
})

test("a click with Shift on a loading sheet picks the cells between", async () => {
  const is = await early(async (page) => {
    await page.keyboard.down("Shift")
    await page.mouse.click(...place(1, 0))
    await page.keyboard.up("Shift")
    await page.keyboard.press("Delete")
  })
  await is([1, undefined], [2, undefined], [3, undefined])
})

test("what is typed for a loading sheet that nobody gave the keyboard replaces nothing, and the window says so", async () => {
  const it = await open("early.sheet.json", text)
  await it.page.reload({ waitUntil: "commit" })
  await it.page.locator("[aria-busy=true]").first().waitFor()
  // As after a click that came before the page.
  await it.page.keyboard.type("two words")
  await it.page.keyboard.press("Enter")
  await until(() => it.heard.some((one) => one.said), "the window says it")
  expect(it.heard).toEqual([{ said: "What you typed is lost, because the sheet wasn't there yet: two words" }])
  await sleep(1500)
  expect(it.text()).toBe(text)
  await it.close()
})

test("a right click on a loading sheet picks its cell too", async () => {
  const is = await early(async (page) => {
    await page.keyboard.type("new")
    await page.keyboard.press("Enter")
  }, "right")
  await is([3, "new"])
})

/** B1 is the count, and the price in A1 is only known to another program. */
const bought = (count: number) => {
  const all = { 0: { 0: { f: '=SHOPPRICE("X",B1)', v: 12.5, t: 2 }, 1: { v: count, t: 2 }, 2: { f: "=A1*B1", v: 37.5, t: 2 } } }
  return JSON.stringify({ ...JSON.parse(text), sheets: { main: { ...sheet, cellData: all } } })
}

test("a value whose inputs have changed isn't kept", async () => {
  const it = await open("bought.sheet.json", bought(3))
  await turned(it.page, 1)
  await sleep(2500)
  const now = () => it.json().sheets.main.cellData[0]
  await type(it.page, 0, 1, "10")
  await until(() => now()[1].v === 10 && now()[2].v === "#NAME?", "nobody knows it")
  expect(now()[0].v).toBe("#NAME?")
  // With the old number the old result holds again.
  await it.page.keyboard.press("Control+z")
  await until(() => now()[1].v === 3 && now()[2].v === 37.5, "it is known again")
  expect(now()[0].v).toBe(12.5)
  await it.close()
})

test("a value that an agent left as it was, with other inputs, isn't kept either", async () => {
  const it = await open("bought.sheet.json", bought(3))
  await turned(it.page, 1)
  await sleep(2500)
  it.write(bought(4))
  await turned(it.page, 2)
  await sleep(2500)
  // Looking still writes nothing.
  expect(it.text()).toBe(bought(4))
  await type(it.page, 4, 0, "1")
  const now = () => it.json().sheets.main.cellData
  await until(() => now()[4]?.[0]?.v === 1, "it is saved")
  await until(() => now()[0][2].v === "#NAME?", "nobody knows it")
  expect(now()[0][0].v).toBe("#NAME?")
  await it.close()
})

test("the note about an error lets clicks through to the cells under it", async () => {
  const it = await opened()
  await it.page.mouse.move(...place(0, 0))
  const note = it.page.getByText("Invalid name error")
  await note.waitFor()
  const at = (await note.boundingBox())!
  expect(at.x).toBeGreaterThan(46 + 88)
  await it.page.mouse.click(...place(0, 1), { delay: 30 })
  await it.page.keyboard.type("8")
  await it.page.keyboard.press("Enter")
  await until(() => it.json().sheets.main.cellData[0][1].v === 8, "it is typed in B1")
  await it.close()
})

test("cells with the same formula each keep their own value, wherever they go", async () => {
  const cellData = {
    0: { 0: { f: '=IMPORTXML("u","//p")', v: "first", t: 1 }, 2: { p: { id: "p", documentStyle: {}, body: { dataStream: "words\r\n" } } } },
    1: { 0: { f: '=IMPORTXML("u","//p")', v: "second", t: 1 }, 2: { f: "=NOTHING(C1)", v: 7, t: 2 } },
  }
  const it = await open("twins.sheet.json", JSON.stringify({ ...JSON.parse(text), sheets: { main: { ...sheet, cellData } } }))
  const { page } = it
  await turned(page, 1)
  await sleep(2500)
  const now = (row: number, column = 0) => it.json().sheets.main.cellData[row]?.[column]?.v
  await type(page, 5, 1, "1")
  await until(() => now(5, 1) === 1, "it is typed")
  expect([now(0), now(1), now(1, 2)]).toEqual(["first", "second", 7])
  // A row above them.
  await page.mouse.click(20, 124 + 12, { button: "right" })
  await page.getByText("rows above").click({ position: { x: 8, y: 8 } })
  await until(() => now(2) !== undefined, "they are further down")
  expect([now(1), now(2)]).toEqual(["first", "second"])
  // The first is cut and put below the second.
  await page.mouse.click(...place(1, 0))
  await sleep(300)
  await page.keyboard.press("Control+x")
  await page.mouse.click(...place(4, 0))
  await sleep(300)
  await page.keyboard.press("Control+v")
  await until(() => now(4) !== undefined, "it is there")
  expect([now(1), now(2), now(4)]).toEqual([undefined, "second", "first"])
  await page.keyboard.press("Control+z")
  await until(() => now(1) !== undefined, "it is back")
  expect([now(1), now(2), now(4)]).toEqual(["first", "second", undefined])
  await it.close()
})
