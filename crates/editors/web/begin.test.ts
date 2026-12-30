// What the user makes has the keyboard at once: they type without a click, and it lands where they would write first.
import { expect, test } from "@playwright/test"
import { open, stop, until } from "./test"

test.afterAll(stop)

type Open = Awaited<ReturnType<typeof open>>

/** Gives the file `name` the keyboard as the window does. */
async function begun(name: string, text?: string) {
  const file = await open(name, text)
  await focus(file, name)
  return file
}

async function focus(file: Open, name: string) {
  const had = file.heard.length
  file.say(`focus ${name}`)
  await until(() => file.heard.slice(had).some((line) => line.focus), "the editor is ready")
  expect(file.heard.slice(had)).toEqual([{ focus: "Has" }])
}

for (const name of ["talk.slides.html", "poster.design.html"]) {
  test(`the title of a new ${name} is typed over`, async () => {
    const file = await begun(name)
    await file.page.keyboard.type("Harbor lights")
    await file.page.keyboard.press("Enter")
    await until(() => /<h1>Harbor lights<\/h1>/.test(file.text()), "it is the title")
    // Nobody wants to write over a title when they come back.
    await focus(file, name)
    await file.page.keyboard.type("x")
    await file.page.keyboard.press("Control+z")
    await until(() => !file.text().includes("Harbor"), "undoing hears the key")
    await file.close()
  })
}

test("a new sheet has the keyboard in A1", async () => {
  const file = await begun("lamps.sheet.json")
  await file.page.keyboard.type("Lamp")
  await file.page.keyboard.press("Tab")
  await file.page.keyboard.type("Oil")
  await file.page.keyboard.press("Enter")
  const cells = () => file.json().sheets.sheet1.cellData[0]
  await until(() => cells()?.[1], "both are saved")
  expect([cells()[0].v, cells()[1].v]).toEqual(["Lamp", "Oil"])
  await file.close()
})

test("a table has the keyboard in its first cell", async () => {
  const file = await begun("lamps.csv", "Name,Value\nFirst,1\n")
  await file.page.keyboard.type("North")
  await file.page.keyboard.press("Tab")
  await until(() => file.text() === "Name,Value\nNorth,1\n", "it is saved")
  await file.close()
})

test("a new whiteboard hears the keys of its tools", async () => {
  const file = await begun("rooms.excalidraw")
  await file.page.keyboard.press("r")
  await file.page.mouse.move(300, 300)
  await file.page.mouse.down()
  await file.page.mouse.move(400, 380, { steps: 4 })
  await file.page.mouse.up()
  await until(() => file.json().elements.length === 1, "a rectangle is drawn")
  expect(file.json().elements[0].type).toBe("rectangle")
  await file.close()
})

test("a page that nobody gives the keyboard opens nothing by itself", async () => {
  const file = await open("talk.slides.html")
  await file.page.keyboard.type("Harbor lights")
  await file.page.waitForTimeout(500)
  expect(await file.page.frameLocator(".stage iframe").locator("[contenteditable]").count()).toBe(0)
  expect(file.text()).not.toContain("Harbor")
  await file.close()
})
