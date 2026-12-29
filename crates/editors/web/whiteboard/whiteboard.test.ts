import { expect, test } from "@playwright/test"
import { open, sleep, stop, turned, until } from "../test"

test.afterAll(stop)

type Shape = Record<string, any> & { id: string }
type Board = Awaited<ReturnType<typeof open>>

/** As an agent writes one that knows only the basics of the format, and with things that Excalidraw doesn't know. */
const written = {
  type: "excalidraw",
  version: 2,
  madeBy: { tool: "an agent", steps: [1, 2.5, 1e-7] },
  elements: [
    { id: "hologram", type: "hologram", x: 1, depth: 3 },
    { id: "box", type: "rectangle", x: 0, y: 0, width: 200, height: 100, backgroundColor: "#ffc9c9", note: "keep me" },
    { id: "words", type: "text", x: 400, y: 0, width: 70, height: 25, text: "Żółw", fontSize: 20, fontFamily: 5 },
  ] as Shape[],
  appState: { viewBackgroundColor: "#ffffff", zoomedBy: "nobody" },
  files: { unused: { id: "unused", mimeType: "image/png", dataURL: "data:image/png;base64,AAAA", created: 1 } },
}

const shape = (board: Board, id: string) => (board.json().elements as Shape[]).find((one) => one.id === id)
const saved = (board: Board) => until(() => board.stands().stands === "saved", "it is saved")

/** Where the middle of the box is on the page: the board is shown in the middle of the window. */
async function box(board: Board) {
  const { width, height } = board.page.viewportSize()!
  // From the left end of the box to the right end of the words are 470, and the box is 100 high.
  return { x: width / 2 - 470 / 2 + 100, y: height / 2 }
}

async function drag(board: Board, by: { x: number; y: number }, meanwhile?: () => Promise<void>) {
  const { mouse } = board.page
  const from = await box(board)
  await mouse.move(from.x, from.y)
  await mouse.down()
  await mouse.move(from.x + by.x / 2, from.y + by.y / 2, { steps: 4 })
  await meanwhile?.()
  await mouse.move(from.x + by.x, from.y + by.y, { steps: 4 })
  await mouse.up()
}

async function draw(board: Board, tool: string, x: number, y: number) {
  await board.page.keyboard.press(tool)
  await board.page.mouse.move(x, y)
  await board.page.mouse.down()
  await board.page.mouse.move(x + 90, y + 60, { steps: 4 })
  await board.page.mouse.up()
}

async function done(board: Board) {
  expect(board.problems).toEqual([])
  expect(board.outside).toEqual([])
  await board.close()
}

test("a new board is a file at once, and what is drawn on it is there when it is opened again", async () => {
  const board = await open("new.excalidraw")
  expect(board.json()).toMatchObject({ type: "excalidraw", elements: [] })
  await turned(board.page, 0)
  await draw(board, "r", 260, 200)
  await until(() => board.json().elements.length === 1, "the rectangle is in the file")
  await draw(board, "a", 400, 300)
  await board.page.keyboard.press("t")
  await board.page.mouse.click(330, 450)
  await board.page.keyboard.type("Zażółć gęślą")
  await board.page.keyboard.press("Escape")
  await until(() => board.json().elements.length === 3, "all three are in the file")
  await saved(board)
  const text = board.text()
  expect(board.json().elements.map((one: Shape) => one.type)).toEqual(["rectangle", "arrow", "text"])
  expect(board.json().elements[2].text).toBe("Zażółć gęślą")
  await done(board)

  const again = await open("again.excalidraw", text)
  await turned(again.page, 1)
  await sleep(1200)
  expect(again.text()).toBe(text)
  await done(again)
})

test("only what the user changed changes in a file that an agent made", async () => {
  // Written in one line, which is as good.
  const board = await open("board.excalidraw", JSON.stringify(written))
  await turned(board.page, 1)
  await sleep(1200)
  expect(board.text()).toBe(JSON.stringify(written))
  await drag(board, { x: 40, y: 80 })
  await until(() => shape(board, "box")!.x === 40, "the box moved")
  await saved(board)
  const { version, versionNonce, updated, ...moved } = shape(board, "box")!
  expect(moved).toEqual({ ...written.elements[1], x: 40, y: 80 } as Shape)
  const elements = board.json().elements.map((one: Shape) => (one.id === "box" ? written.elements[1] : one))
  expect({ ...board.json(), elements }).toEqual(written)
  await done(board)
})

test("the user and an agent change it at the same time", async () => {
  const board = await open("board.excalidraw", JSON.stringify(written))
  await turned(board.page, 1)
  await drag(board, { x: 60, y: 90 }, async () => {
    const theirs = structuredClone(written)
    theirs.elements[1].backgroundColor = "#b2f2bb"
    theirs.elements.push({ id: "round", type: "ellipse", x: 100, y: -200, width: 80, height: 80 })
    board.write(JSON.stringify(theirs, null, 2))
    await sleep(400)
  })
  await until(() => shape(board, "box")!.x === 60 && shape(board, "round"), "both changes are in the file")
  expect(shape(board, "box")).toMatchObject({ y: 90, backgroundColor: "#b2f2bb", note: "keep me" })
  await saved(board)
  // The page has theirs too: it takes the new shape with all others.
  await turned(board.page, 2)
  await board.page.keyboard.press("Control+a")
  await board.page.keyboard.press("ArrowRight")
  await until(() => shape(board, "round")!.x > 100, "the new shape moved")
  await done(board)
})

test("undoing takes back what the user did and leaves what somebody else did", async () => {
  const board = await open("board.excalidraw", JSON.stringify(written))
  await turned(board.page, 1)
  await drag(board, { x: 60, y: 90 })
  await until(() => shape(board, "box")!.x === 60, "the box moved")
  await saved(board)
  const theirs = board.json()
  theirs.elements.push({ id: "round", type: "ellipse", x: 100, y: -200, width: 80, height: 80 })
  board.write(JSON.stringify(theirs))
  await turned(board.page, 2)
  await board.page.keyboard.press("Control+z")
  await until(() => shape(board, "box")!.x === 0, "the box is back")
  for (const key of ["Control+y", "Control+Shift+z"]) {
    await board.page.keyboard.press(key)
    await until(() => shape(board, "box")!.x === 60, `${key} moves it again`)
    await board.page.keyboard.press("Control+z")
    await until(() => shape(board, "box")!.x === 0, "the box is back again")
  }
  await saved(board)
  expect(shape(board, "round")).toBeTruthy()
  await done(board)
})

test("the user is asked when both changed the same", async () => {
  for (const keep of ["mine", "theirs"]) {
    const board = await open("board.excalidraw", JSON.stringify(written))
    await turned(board.page, 1)
    const theirs = JSON.stringify(written).replace('"box","type":"rectangle","x":0', '"box","type":"rectangle","x":-500')
    await drag(board, { x: 60, y: 90 }, async () => {
      board.write(theirs)
      await sleep(300)
    })
    await until(() => board.stands().stands === "torn", "it asks")
    expect(board.stands().why).toContain("box › x")
    expect(board.text()).toBe(theirs)
    // The end of the dragging is on its way too.
    await sleep(300)
    board.say(`keep ${keep} board.excalidraw`)
    await saved(board)
    expect(shape(board, "box")!.x).toBe(keep === "mine" ? 60 : -500)
    await done(board)
  }
})

test("closing keeps what was just drawn", async () => {
  const board = await open("new.excalidraw")
  await turned(board.page, 0)
  await draw(board, "o", 260, 200)
  await until(() => board.stands().stands === "open", "the window knows of it")
  board.say("close new.excalidraw")
  await until(() => board.stands().stands === "closed", "it is closed")
  expect(board.json().elements).toHaveLength(1)
  await board.page.getByText("This file was closed").waitFor()
  await board.close()
})

test("two pages never overwrite each other", async () => {
  const board = await open("board.excalidraw", JSON.stringify(written))
  await turned(board.page, 1)
  const first = board.page
  board.page = await board.view()
  await turned(board.page, 1)
  await first.getByText("open in another place").waitFor()
  await draw(board, "r", 260, 450)
  await until(() => board.json().elements.length === 4, "the second page is heard")
  await first.getByRole("button", { name: "Use it here" }).click()
  await turned(first, 1)
  await board.page.getByText("open in another place").waitFor()
  board.page = first
  await draw(board, "r", 500, 450)
  await until(() => board.json().elements.length === 5, "the first page has all and is heard")
  await board.close()
})

test("a file that can't be changed without a loss stays shut and as it is", async () => {
  const [{ id, ...nameless }] = written.elements
  for (const [text, why] of [
    [JSON.stringify({ ...written, elements: [nameless] }), 'element 1 of its "elements" has no "id"'],
    [JSON.stringify({ ...written, elements: [written.elements[1], written.elements[1]] }), 'have the id "box"'],
    [JSON.stringify(written).slice(0, -5), "it isn't valid JSON"],
  ]) {
    const board = await open("board.excalidraw", text)
    expect(board.stands().stands).toBe("shut")
    expect(board.stands().why).toContain(why)
    expect(board.address()).toBeFalsy()
    // Once it is put right, it opens by itself.
    board.write(JSON.stringify(written))
    await until(() => board.stands().stands === "saved", "it opens")
    expect(board.address()).toBeTruthy()
    await board.close()
  }
})

test("closing takes in the text that is still open", async () => {
  const board = await open("new.excalidraw")
  await turned(board.page, 0)
  await board.page.keyboard.press("t")
  await board.page.mouse.click(500, 300)
  await board.page.keyboard.type("Zażółć")
  await until(() => board.stands().stands === "open", "an open text counts as not saved")
  board.say("close new.excalidraw")
  await until(() => board.stands().stands === "closed", "it is closed", 5000)
  expect(board.json().elements.map((one: Shape) => one.text)).toEqual(["Zażółć"])
  await board.close()
})

test("nothing in it leads outside or shows a page of its own", async () => {
  const html = "<a href='https://example.com/' target='_blank'>Sign in</a><script>parent.document.title='in'</script>"
  const customData = { generationData: { status: "done", html } }
  const elements = [
    { id: "page", type: "iframe", x: 0, y: 0, width: 400, height: 300, customData },
    { id: "film", type: "embeddable", x: 500, y: 0, width: 400, height: 300, link: "https://www.youtube.com/embed/x" },
  ]
  const text = JSON.stringify({ ...written, elements })
  const board = await open("board.excalidraw", text)
  await turned(board.page, 1)
  await board.page.getByText("A page is embedded here").waitFor()
  await sleep(500)
  expect(await board.page.locator("iframe").count()).toBe(0)
  await expect(board.page.getByRole("button", { name: /library/i })).toHaveCount(0)
  await expect(board.page.getByText("Library", { exact: true })).toBeHidden()
  const { width, height } = board.page.viewportSize()!
  await board.page.mouse.click(width / 2 - 200, height / 2, { button: "right" })
  await board.page.getByText("Duplicate").waitFor()
  for (const words of ["Copy link to object", "Add to library"])
    await expect(board.page.getByText(words)).toBeHidden()
  await board.page.keyboard.press("Escape")
  await board.page.keyboard.press("?")
  const links = board.page.locator("a[href^=http]")
  await links.first().waitFor()
  for (const link of await links.all()) {
    expect(await link.getAttribute("href")).not.toContain(new URL(board.address()!).pathname.slice(1, -1))
    await link.click()
  }
  await sleep(300)
  expect(board.page.context().pages()).toHaveLength(1)
  expect(board.text()).toBe(text)
  await done(board)
})

test("the library doesn't come back with a file that is dropped", async () => {
  const board = await open("new.excalidraw")
  await turned(board.page, 0)
  await board.page.evaluate(() => {
    const data = new DataTransfer()
    const library = { type: "excalidrawlib", version: 2, libraryItems: [] }
    data.items.add(new File([JSON.stringify(library)], "a.excalidrawlib"))
    const about = { bubbles: true, cancelable: true, clientX: 500, clientY: 300, dataTransfer: data }
    document.querySelector(".excalidraw")!.dispatchEvent(new DragEvent("drop", about))
  })
  await sleep(500)
  await expect(board.page.locator(".sidebar")).toHaveCount(0)
  // Searching uses the same sidebar.
  await board.page.keyboard.press("Control+f")
  await board.page.locator(".sidebar").waitFor()
  await expect(board.page.locator(".sidebar .library-menu-items-container")).toHaveCount(0)
  await expect(board.page.locator(".sidebar .sidebar-triggers")).toBeHidden()
  await done(board)
})

for (const [where, clipboard] of [["a browser", undefined], ["the window", "from elsewhere"]] as const)
  test(`shapes are copied and pasted in ${where}`, async () => {
    const board = await open("board.excalidraw", JSON.stringify(written), clipboard)
    await turned(board.page, 1)
    const at = await box(board)
    // A board that has only just been shown can miss a click. What can be done with a shape shows once it is picked.
    await expect(async () => {
      await board.page.mouse.click(at.x, at.y)
      await expect(board.page.locator(".App-menu__left")).toBeVisible({ timeout: 1000 })
    }).toPass()
    await board.page.keyboard.press("Control+c")
    // Nothing on the page says that it has been copied.
    await sleep(300)
    await board.page.mouse.move(at.x, at.y + 200)
    await board.page.keyboard.press("Control+v")
    const boxes = () => (board.json().elements as Shape[]).filter((one) => one.type === "rectangle" && !one.isDeleted)
    await until(() => boxes().length === 2, "there are two boxes")
    expect(boxes()[1]).toMatchObject({ width: 200, height: 100, backgroundColor: "#ffc9c9" })
    await done(board)
  })

test("what is typed right behind a paste stays behind it, and no paste is lost", async () => {
  const board = await open("board.excalidraw", JSON.stringify(written), "[paste]")
  await turned(board.page, 1)
  const { x, y } = await box(board)
  await board.page.keyboard.press("t")
  await board.page.mouse.click(x, y - 200)
  await board.page.waitForFunction(() => document.activeElement instanceof HTMLTextAreaElement)
  // Without waiting for the page between two keys.
  const line = await board.page.context().newCDPSession(board.page)
  const key = (key: string, paste = false) => {
    const says = { key, windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0), modifiers: paste ? 2 : 0 }
    const text = paste ? {} : { text: key }
    return [line.send("Input.dispatchKeyEvent", { type: "keyDown", ...says, ...text }), line.send("Input.dispatchKeyEvent", { type: "keyUp", ...says })]
  }
  await Promise.all([..."a^b^^^c^d"].flatMap((one) => (one === "^" ? key("v", true) : key(one))))
  await board.page.waitForFunction(() => (document.activeElement as HTMLTextAreaElement).value.endsWith("d"))
  const value = await board.page.evaluate(() => (document.activeElement as HTMLTextAreaElement).value)
  expect(value).toBe("a[paste]b[paste][paste][paste]c[paste]d")
  await done(board)
})

test("what another program copied is pasted onto the board, and into and out of a text", async () => {
  const board = await open("board.excalidraw", JSON.stringify(written), "from elsewhere")
  await turned(board.page, 1)
  const texts = () => (board.json().elements as Shape[]).filter((one) => one.type === "text" && !one.isDeleted)
  const { x, y } = await box(board)
  await board.page.mouse.move(x, y + 200)
  await board.page.keyboard.press("Control+v")
  await until(() => texts().some((one) => one.text === "from elsewhere"), "it is a text on the board")
  await board.page.keyboard.press("Escape")
  await board.page.keyboard.press("t")
  await board.page.mouse.click(x, y - 200)
  await board.page.keyboard.type("Hi ")
  await board.page.keyboard.press("Control+v")
  await board.page.waitForFunction(() => (document.activeElement as HTMLTextAreaElement).value === "Hi from elsewhere")
  await board.page.keyboard.press("Control+a")
  await board.page.keyboard.press("Control+x")
  await board.page.waitForFunction(() => (document.activeElement as HTMLTextAreaElement).value === "")
  await board.page.keyboard.type("Now ")
  await board.page.keyboard.press("Control+v")
  await board.page.waitForFunction(() => (document.activeElement as HTMLTextAreaElement).value === "Now Hi from elsewhere")
  await board.page.keyboard.press("Escape")
  await until(() => texts().some((one) => one.text === "Now Hi from elsewhere"), "the text is saved")
  await done(board)
})

test("the link of a shape goes to the window, which decides about it", async () => {
  const box = { id: "box", type: "rectangle", x: 0, y: 0, width: 300, height: 200, backgroundColor: "#ffc9c9" }
  const board = await open("board.excalidraw", JSON.stringify({ ...written, elements: [{ ...box, link: "../notes.md" }] }))
  await turned(board.page, 1)
  const { width, height } = board.page.viewportSize()!
  await sleep(500)
  await board.page.mouse.click(width / 2, height / 2)
  await board.page.locator(".excalidraw-hyperlinkContainer a").click()
  await until(() => board.heard.some((one: any) => JSON.stringify(one).includes("../notes.md")), "the window heard of it")
  expect(board.page.context().pages()).toHaveLength(1)
  expect(board.outside).toEqual([])
  await done(board)
})
