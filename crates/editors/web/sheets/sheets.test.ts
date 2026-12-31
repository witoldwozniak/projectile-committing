import { expect, test } from "@playwright/test"
import { existsSync, unlinkSync } from "node:fs"
import { open, sleep, stop, turned, until } from "../test"

test.afterAll(stop)

type Sheet = Awaited<ReturnType<typeof open>>

/** As an agent writes one: without the values of formulas, and with things that Univer doesn't know. */
const written = {
  id: "costs",
  name: "Costs",
  madeBy: { tool: "an agent" },
  sheetOrder: ["main", "other"],
  styles: { strong: { bl: 1 }, unused: { it: 1 } },
  sheets: {
    main: {
      id: "main",
      name: "Costs",
      goal: "keep me",
      cellData: {
        0: { 0: { v: "Lamp", note: "keep me too" }, 1: { v: 2 } },
        1: { 0: { v: "Rope" }, 1: { v: 3.5 } },
        2: { 0: { v: "All", s: "strong" }, 1: { f: "=SUM(B1:B2)" } },
      } as Record<number, Record<number, any>>,
    },
    other: { id: "other", name: "Other", cellData: { 0: { 0: { f: "=Costs!B3*2" } } } },
  },
  resources: [{ name: "SHEET_FROM_ELSEWHERE", data: '{"a":1}' }],
}

/** What is in a cell of the first sheet, or of the one called `name`. */
function cell(sheet: Sheet, row: number, column: number, name?: string) {
  const file = sheet.json()
  return file.sheets[name ?? file.sheetOrder[0]].cellData?.[row]?.[column]
}
/** The sheet shows turn `turn`, is drawn, and hears keys. */
const ready = async (sheet: Sheet, turn: number) => {
  await turned(sheet.page, turn)
  await sheet.page.locator("html[data-ready]").waitFor()
  await sheet.page.locator("[aria-busy=true]").waitFor({ state: "detached" })
}
const saved = (sheet: Sheet) => until(() => sheet.stands().stands === "saved", "it is saved")

/** Clicks a cell. The columns are 88 wide and the rows 24 high, right of the row numbers and below the letters. */
async function click(sheet: Sheet, row: number, column: number) {
  // It is picked once its name stands above the sheet. A busy sheet can miss a click, so it is clicked again.
  const name = `${String.fromCharCode(65 + column)}${row + 1}`
  const isPicked = () =>
    sheet.page.evaluate((name) => [...document.querySelectorAll("input")].some((one) => one.value === name), name)
  // One that is picked already says nothing about whether the sheet hears: right after it is drawn, it doesn't yet.
  if (await isPicked()) await click(sheet, row, column + 1)
  await expect(async () => {
    await sheet.page.mouse.click(46 + 88 * column + 44, 124 + 24 * row + 12)
    await expect.poll(isPicked, { timeout: 1000 }).toBe(true)
  }).toPass()
  await pause()
}

async function press(sheet: Sheet, key: string) {
  await pause()
  await sheet.page.keyboard.press(key)
  await pause()
}

/** Univer needs a moment after each step. No person is faster than this. */
const pause = () => sleep(200)

async function type(sheet: Sheet, row: number, column: number, text: string) {
  await click(sheet, row, column)
  await sheet.page.keyboard.type(text)
  await press(sheet, "Enter")
}

async function done(sheet: Sheet) {
  expect(sheet.problems).toEqual([])
  expect(sheet.outside).toEqual([])
  await sheet.close()
}

test("a new sheet is a file at once, and keeps its formulas when it is opened again", async () => {
  const sheet = await open("new.sheet.json")
  await ready(sheet, 0)
  await type(sheet, 0, 0, "4")
  await type(sheet, 1, 0, "Zażółć")
  await type(sheet, 2, 0, "=A1*A1+1")
  await until(() => cell(sheet, 2, 0)?.v === 17, "the value is in the file")
  expect(cell(sheet, 2, 0).f).toBe("=A1*A1+1")
  expect(cell(sheet, 1, 0).v).toBe("Zażółć")
  await type(sheet, 0, 0, "5")
  await until(() => cell(sheet, 2, 0)?.v === 26, "the new value is in the file")
  await saved(sheet)
  const text = sheet.text()
  await done(sheet)

  const again = await open("again.sheet.json", text)
  await ready(again, 1)
  await sleep(2500)
  expect(again.text()).toBe(text)
  await type(again, 0, 0, "6")
  await until(() => cell(again, 2, 0)?.v === 37, "it still calculates")
  await done(again)
})

test("only what the user changed changes in a file that an agent made", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await sleep(2500)
  expect(sheet.text()).toBe(JSON.stringify(written))
  await type(sheet, 0, 1, "10")
  await until(() => cell(sheet, 0, 0, "other")?.v === 27, "both sheets are calculated")
  await saved(sheet)
  const wanted = structuredClone(written) as any
  wanted.sheets.main.cellData[0][1] = { v: 10, t: 2 }
  wanted.sheets.main.cellData[2][1] = { f: "=SUM(B1:B2)", v: 13.5, t: 2 }
  wanted.sheets.other.cellData[0][0] = { f: "=Costs!B3*2", v: 27, t: 2 }
  expect(sheet.json()).toEqual(wanted)
  await done(sheet)
})

test("the user and an agent change it at the same time", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  // The user is in the middle of a cell when the agent writes.
  await click(sheet, 0, 1)
  await sheet.page.keyboard.type("10")
  await pause()
  const theirs = structuredClone(written)
  theirs.sheets.main.cellData[1][1] = { v: 20 }
  theirs.sheets.main.cellData[0][2] = { v: "lit" }
  sheet.write(JSON.stringify(theirs, null, 2))
  await sleep(400)
  await sheet.page.keyboard.type("0")
  await press(sheet, "Enter")
  await until(() => cell(sheet, 2, 1)?.v === 120, "the total has both numbers")
  expect(cell(sheet, 0, 1).v).toBe(100)
  expect(cell(sheet, 0, 2).v).toBe("lit")
  await saved(sheet)
  await done(sheet)
})

test("the user stays where they are when somebody else writes", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await click(sheet, 5, 3)
  const theirs = structuredClone(written)
  theirs.sheets.main.cellData[4] = { 0: { v: "new" } }
  sheet.write(JSON.stringify(theirs))
  await turned(sheet.page, 2)
  await pause()
  await sheet.page.keyboard.type("here")
  await press(sheet, "Enter")
  await until(() => cell(sheet, 5, 3)?.v === "here", "it is written where the user was")
  expect(cell(sheet, 4, 0).v).toBe("new")
  await done(sheet)
})

test("the user is asked when both changed the same cell", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await click(sheet, 0, 1)
  await sheet.page.keyboard.type("10")
  await pause()
  const theirs = structuredClone(written)
  theirs.sheets.main.cellData[0][1] = { v: 99 }
  sheet.write(JSON.stringify(theirs))
  await sleep(300)
  await press(sheet, "Enter")
  await until(() => sheet.stands().stands === "torn", "it asks")
  expect(sheet.stands().why).toContain("main › cellData › 0 › 1")
  expect(cell(sheet, 0, 1).v).toBe(99)
  await sleep(300)
  sheet.say("keep mine costs.sheet.json")
  await saved(sheet)
  expect(cell(sheet, 0, 1).v).toBe(10)
  await done(sheet)
})

for (const [where, clipboard] of [["a browser", undefined], ["the window", "from elsewhere"]] as const)
test(`cells are copied and pasted, and undone, in ${where}`, async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written), clipboard)
  await ready(sheet, 1)
  await click(sheet, 2, 1)
  await press(sheet, "Control+c")
  await click(sheet, 2, 2)
  await press(sheet, "Control+v")
  await until(() => cell(sheet, 2, 2)?.f, "the formula is there twice")
  expect(cell(sheet, 2, 2).f).toBe("=SUM(C1:C2)")
  await press(sheet, "Control+z")
  await until(() => !cell(sheet, 2, 2)?.f, "it is undone")
  for (const key of ["Control+y", "Control+Shift+z"]) {
    await press(sheet, key)
    await until(() => cell(sheet, 2, 2)?.f, `${key} brings it back`)
    await press(sheet, "Control+z")
    await until(() => !cell(sheet, 2, 2)?.f, "it is undone again")
  }
  await done(sheet)
})

test("closing takes in the cell that is still open", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await click(sheet, 5, 3)
  await sheet.page.keyboard.type("42")
  await until(() => sheet.stands().stands === "open", "an open cell counts as not saved")
  sheet.say("close costs.sheet.json")
  await until(() => sheet.stands().stands === "closed", "it is closed", 5000)
  expect(cell(sheet, 5, 3)?.v).toBe(42)
  await sheet.close()
})

test("what the user took from somebody else stays while they type on", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await click(sheet, 0, 1)
  await sheet.page.keyboard.type("10")
  await pause()
  const theirs = structuredClone(written)
  theirs.sheets.main.cellData[0][1] = { v: 99 }
  sheet.write(JSON.stringify(theirs))
  await sleep(300)
  await press(sheet, "Enter")
  await until(() => sheet.stands().stands === "torn", "it asks")
  // Down the column, without a rest.
  const typing = (async () => {
    for (let row = 1; row < 12; row++) {
      await sheet.page.keyboard.type(String(row), { delay: 40 })
      await sheet.page.keyboard.press("Enter")
      await sleep(60)
    }
  })()
  await sleep(300)
  sheet.say("keep theirs costs.sheet.json")
  await typing
  await sleep(2500)
  expect(cell(sheet, 0, 1).v).toBe(99)
  await sheet.close()
})

test("nothing in it leads outside", async () => {
  const sheet = await open("new.sheet.json")
  await ready(sheet, 0)
  await sheet.page.evaluate(() => {
    const link = Object.assign(document.createElement("a"), { href: "https://example.com/", target: "_blank" })
    document.body.append(link)
    link.click()
    window.open("https://example.com/")
  })
  await sleep(300)
  expect(sheet.page.context().pages()).toHaveLength(1)
  await done(sheet)
})

test("a cell that was open when its file was changed and deleted is kept", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await click(sheet, 0, 1)
  await sheet.page.keyboard.type("10")
  await pause()
  const theirs = structuredClone(written)
  theirs.sheets.main.cellData[0][1] = { v: 99 }
  sheet.write(JSON.stringify(theirs))
  await sleep(500)
  unlinkSync(sheet.path)
  await sleep(500)
  await sheet.page.keyboard.press("Enter")
  await until(() => sheet.stands().stands === "torn", "it asks")
  sheet.say("keep mine costs.sheet.json")
  await until(() => existsSync(sheet.path) && cell(sheet, 0, 1)?.v === 10, "it is written anew")
  await sheet.close()
})

test("what the user took stays when the next cell was open already", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await click(sheet, 0, 1)
  await sheet.page.keyboard.type("10")
  await pause()
  const theirs = structuredClone(written)
  theirs.sheets.main.cellData[0][1] = { v: 99 }
  sheet.write(JSON.stringify(theirs))
  await sleep(400)
  // No pause between the two: the page is busy again before it gets the next turn.
  await sheet.page.keyboard.press("Enter")
  await sheet.page.keyboard.type("20")
  await until(() => sheet.stands().stands === "torn", "it asks")
  await sleep(1000)
  sheet.say("keep theirs costs.sheet.json")
  await sleep(1000)
  await sheet.page.keyboard.press("Enter")
  await until(() => cell(sheet, 1, 1)?.v === 20, "the cell after it is saved")
  expect(cell(sheet, 0, 1).v).toBe(99)
  await sheet.close()
})

/** A sheet with "42" in a cell that is still open. */
async function halfway(first?: (page: Sheet["page"]) => Promise<void>) {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await first?.(sheet.page)
  await click(sheet, 5, 3)
  await sheet.page.keyboard.type("42")
  await until(() => sheet.stands().stands === "open", "an open cell counts as not saved")
  return sheet
}

/** The page does nothing for so long, and hears nothing. It has begun with that once this is back, and what is returned
 * ends with it. */
async function hang(sheet: Sheet, ms: number) {
  await sheet.page.evaluate((ms) => {
    setTimeout(() => {
      const end = Date.now() + ms
      while (Date.now() < end);
    })
  }, ms)
  return { over: sheet.page.evaluate(() => {}) }
}

test("a page that is slow to finish is waited for", async () => {
  const sheet = await halfway()
  const hangs = await hang(sheet, 3500)
  sheet.say("close costs.sheet.json")
  await until(() => sheet.stands().stands === "closed", "it is closed")
  expect(cell(sheet, 5, 3)?.v).toBe(42)
  await hangs.over.catch(() => {})
  await sheet.close()
})

test("a file whose page doesn't finish in time comes back, and keeps the cell", async () => {
  const sheet = await halfway()
  const hangs = await hang(sheet, 7000)
  sheet.say("close costs.sheet.json")
  await until(() => sheet.stands().stands === "unsaved", "it comes back")
  expect(sheet.stands().why).toContain("in the middle of")
  expect(sheet.said().join()).toContain("costs.sheet.json was closed and couldn't be saved")
  await hangs.over
  await until(() => cell(sheet, 5, 3)?.v === 42, "the cell is saved after all")
  await saved(sheet)
  await sheet.close()
})

test("an open cell is saved when its page goes", async () => {
  const sheet = await halfway()
  await sheet.page.close()
  await until(() => cell(sheet, 5, 3)?.v === 42, "the cell is saved")
  sheet.say("close costs.sheet.json")
  await until(() => sheet.stands().stands === "closed", "it is closed")
  expect(sheet.said()).toEqual([])
  await sheet.close()
})

for (const [known, words] of [
  [true, "What you were writing in costs.sheet.json isn't in the file. It stands above it when you open it again."],
  [false, "What was still open in costs.sheet.json is lost: its page is gone."],
] as const) {
  test(`a cell that went with its page is spoken of, ${known ? "with its words kept" : "and that its words are lost"}`, async () => {
    // The page tells the window what is in the cell a moment after it is typed. Here that has arrived, or never does.
    const sheet = await halfway(async (page) => {
      if (!known) await page.route("**/words?*", () => {})
    })
    if (known) await until(() => sheet.typed().some((words) => words.endsWith(": 42")), "the window has the words")
    else expect(sheet.typed()).toEqual([])
    // Then it can't send anything on its way out.
    const crashed = sheet.page.waitForEvent("crash")
    sheet.page.goto("chrome://crash").catch(() => {})
    await crashed
    sheet.say("close costs.sheet.json")
    await until(() => sheet.stands().stands === "closed", "it is closed")
    expect(sheet.said()).toEqual([words])
    await sheet.close()
  })
}

test("closing takes in the open cell of a file that was deleted", async () => {
  const sheet = await halfway()
  unlinkSync(sheet.path)
  await until(() => sheet.stands().stands === "unsaved", "it is noticed")
  sheet.say("close costs.sheet.json")
  await until(() => sheet.said().some((words) => words.includes("couldn't be saved")), "it comes back with the cell")
  expect(existsSync(sheet.path)).toBe(false)
  sheet.say("save costs.sheet.json")
  await until(() => existsSync(sheet.path) && sheet.stands().stands === "saved", "it is written anew")
  expect(cell(sheet, 5, 3)?.v).toBe(42)
  await sheet.close()
})

test("a cell that has ended but wasn't sent yet counts as open", async () => {
  const sheet = await halfway()
  // The page works, and only its change doesn't get through.
  let held = true
  await sheet.page.route("**/change?*", async (route) => {
    while (held) await sleep(50)
    await route.continue()
  })
  sheet.say("close costs.sheet.json")
  await until(() => sheet.stands().stands === "unsaved", "it comes back")
  expect(sheet.said().join()).toContain("in the middle of")
  held = false
  await until(() => cell(sheet, 5, 3)?.v === 42, "the cell is saved after all")
  await saved(sheet)
  await sheet.close()
})

test("what another program copied is pasted into a cell once, and a cut cell moves", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written), "from elsewhere")
  await ready(sheet, 1)
  await click(sheet, 5, 1)
  await press(sheet, "Control+v")
  await until(() => cell(sheet, 5, 1)?.v === "from elsewhere", "the text is in the cell")
  await press(sheet, "Control+x")
  await click(sheet, 6, 2)
  await press(sheet, "Control+v")
  await until(() => cell(sheet, 6, 2)?.v === "from elsewhere" && !cell(sheet, 5, 1)?.v, "it has moved")
  await done(sheet)
})

test("a click on the cells doesn't take the keyboard away, not even for a moment", async () => {
  const sheet = await open("new.sheet.json")
  await ready(sheet, 0)
  await click(sheet, 0, 1)
  await sheet.page.evaluate(() => {
    document.addEventListener("focusout", () => (document.documentElement.dataset.lost = "yes"))
  })
  await click(sheet, 3, 2)
  await sheet.page.keyboard.type("4")
  await press(sheet, "Enter")
  await until(() => cell(sheet, 3, 2)?.v === 4, "the number is in the cell")
  expect(await sheet.page.locator("html[data-lost]").count()).toBe(0)
  await done(sheet)
})

for (const [name, row] of [["the first cell", 0], ["another cell", 3]] as const) test(`what is typed after a click on ${name} of a sheet that isn't drawn yet is kept there`, async () => {
  const sheet = await open("new.sheet.json")
  // Univer takes its gray picture away with the next frames. They come only when the test says so.
  await sheet.page.addInitScript(() => {
    const held: FrameRequestCallback[] = []
    const real = window.requestAnimationFrame.bind(window)
    let holds = true
    window.requestAnimationFrame = (then) => (holds ? held.push(then) : real(then))
    Object.assign(window, {
      draw() {
        holds = false
        for (const then of held.splice(0)) real(then)
      },
    })
  })
  await sheet.page.reload()
  await sheet.page.locator("html[data-ready]").waitFor()
  await sheet.page.locator("[aria-busy=true]").waitFor()
  await sheet.page.mouse.click(90, 136 + 24 * row)
  await sheet.page.keyboard.type("4")
  await sheet.page.evaluate(() => (window as unknown as { draw(): void }).draw())
  await sheet.page.locator("[aria-busy=true]").waitFor({ state: "detached" })
  await press(sheet, "Enter")
  await until(() => cell(sheet, row, 0)?.v === 4, `the number is in ${name}`)
  await done(sheet)
})

test("a file with nothing in place of a list or an object opens, and what is typed is saved", async () => {
  const empty = { resources: null, styles: null, locale: null, name: null }
  const main = { ...written.sheets.main, mergeData: null, rowData: null, columnData: null }
  const sheet = await open("costs.sheet.json", JSON.stringify({ ...written, ...empty, sheets: { ...written.sheets, main } }))
  await ready(sheet, 1)
  await type(sheet, 5, 1, "7")
  await until(() => cell(sheet, 5, 1)?.v === 7, "the number is in the file")
  await done(sheet)
})

test("a picture that is pasted into a sheet doesn't vanish without a word", async () => {
  const sheet = await open("costs.sheet.json", JSON.stringify(written))
  await ready(sheet, 1)
  await click(sheet, 5, 1)
  await sheet.page.evaluate(async () => {
    const canvas = Object.assign(document.createElement("canvas"), { width: 4, height: 4 })
    const png = await new Promise<Blob | null>((done) => canvas.toBlob(done))
    await navigator.clipboard.write([new ClipboardItem({ "image/png": png! })])
  })
  await press(sheet, "Control+v")
  await until(() => sheet.said().some((said) => said.includes("can't hold pictures")), "it is said")
  expect(sheet.text()).toBe(JSON.stringify(written))
  await done(sheet)
})

const EXCEL = `<html xmlns:x="urn:schemas-microsoft-com:office:excel"><head><style>.xl65 {mso-number-format:"\\@";}</style></head><body>
  <table><tr><td class=xl65>007</td><td>12</td></tr><tr><td class=xl65>Lamp</td><td>0,5</td></tr></table></body></html>`
const GOOGLE = `<google-sheets-html-origin><table><tr><td data-sheets-value='{"1":2,"2":"0048123"}'>0048123</td>
  <td data-sheets-value='{"1":3,"3":5}'>5</td></tr></table>`
const WRITER = `<html><body><p style="line-height: 100%">First one.</p>\n<p style="line-height: 100%">Second <b>one</b>.</p></body></html>`
for (const [from, html, text, wanted] of [
  ["Excel", EXCEL, "007\t12\r\nLamp\t0,5\r\n", [["007", 12], ["Lamp"]]],
  ["Google Sheets", GOOGLE, "0048123\t5", [["0048123", 5]]],
  ["a word processor", WRITER, "First one.\nSecond one.", [["First one."], ["Second one."]]],
] as const)
  test(`what was copied in ${from} is pasted as it was`, async () => {
    const sheet = await open("new.sheet.json")
    await ready(sheet, 0)
    await click(sheet, 0, 0)
    await sheet.page.evaluate(
      ([html, text]) =>
        navigator.clipboard.write([
          new ClipboardItem({ "text/html": new Blob([html!], { type: "text/html" }), "text/plain": new Blob([text!], { type: "text/plain" }) }),
        ]),
      [html, text],
    )
    await press(sheet, "Control+v")
    await until(() => cell(sheet, 0, 0)?.v !== undefined, "it is pasted")
    wanted.forEach((row, at) => row.forEach((value, column) => expect(cell(sheet, at, column).v).toBe(value)))
    await done(sheet)
  })
