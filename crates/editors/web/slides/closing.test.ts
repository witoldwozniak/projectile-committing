// What somebody is in the middle of when a file is closed, or when its page is left, for Slides, Design, Data and 3D
// Builds. The window asks a page to finish first. A page that is left has no time for that.
import { existsSync, mkdtempSync, rmSync, symlinkSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { type Page, expect, test } from "@playwright/test"
import { open, sleep, stop, turned, until } from "../test"

const folder = mkdtempSync(join(tmpdir(), "editors-baku-"))
symlinkSync(join(import.meta.dirname, "../../src/builds/stand-in.py"), join(folder, "ba"))
process.env.PROJECTILE_BAKU = join(folder, "ba")
test.afterAll(async () => {
  await stop()
  rmSync(folder, { recursive: true })
})

const heading = (page: Page) => page.frameLocator(".stage iframe").locator("h1")
const cell = (page: Page) => page.locator('.table [data-row="0"][data-column="0"]')
const cube = (page: Page) => page.locator("li button", { hasText: "Cube" })

/** Each: the file, how to begin to type in it, and how to begin a comment, which says `about`. */
const editors = [
  {
    name: "a.slides.html",
    text: "<section><h1>Hi</h1></section>",
    type: (page: Page) => heading(page).dblclick(),
    comment: async (page: Page) => {
      await heading(page).click()
      await page.click(".bar [data-do=comment]")
    },
    about: 'On "Hi": Typed',
  },
  {
    name: "a.design.html",
    text: "<h1>Hi</h1>",
    type: (page: Page) => heading(page).dblclick(),
    comment: async (page: Page) => {
      await heading(page).click()
      await page.click(".bar [data-do=comment]")
    },
    about: 'On "Hi (1280 wide)": Typed',
  },
  {
    name: "a.csv",
    text: "a,b\n1,2\n",
    type: (page: Page) => cell(page).dblclick(),
    comment: async (page: Page) => {
      await cell(page).click()
      await page.click("[data-do=comment]")
    },
    about: 'a.csv, Row 1, "a": Typed\n',
  },
  {
    name: "a.blend",
    text: undefined,
    type: async (page: Page) => {
      await cube(page).click()
      await page.locator("[name=name]").selectText()
    },
    comment: async (page: Page) => {
      await cube(page).click()
      await page.click("[name=comment]")
    },
    about: 'a.blend, Object "Cube", seen from 310° around and 25° up: Typed\n',
  },
]

const ways = {
  "the file is closed": (it: Awaited<ReturnType<typeof open>>, name: string) => it.say(`close ${name}`),
  "the page is loaded again": (it: Awaited<ReturnType<typeof open>>) => it.page.reload(),
  "the page is closed": (it: Awaited<ReturnType<typeof open>>) => it.page.close({ runBeforeUnload: true }),
}

for (const editor of editors) {
  for (const [way, leave] of Object.entries(ways)) {
    test(`${editor.name}: what is typed is saved when ${way}`, async () => {
      const it = await open(editor.name, editor.text)
      await turned(it.page, 1)
      await editor.type(it.page)
      await it.page.keyboard.type("Typed")
      expect(it.text()).not.toContain("Typed")
      await leave(it, editor.name)
      await until(() => it.text().includes("Typed"), "it is on disk")
      expect(it.heard).toEqual([])
      await it.close()
    })
  }

  test(`${editor.name}: a comment that isn't sent goes to the text box when the file is closed`, async () => {
    const it = await open(editor.name, editor.text)
    await turned(it.page, 1)
    await editor.comment(it.page)
    await it.page.keyboard.type("Typed")
    it.say(`close ${editor.name}`)
    await until(() => it.heard.length > 0, "it is there")
    expect(it.heard.map((one) => one.comment.text)).toEqual([editor.about])
    await until(() => !it.address(), "the page is over")
    await it.close()
  })
}

// These two ask for parts of their file, and a picture is large.
for (const [name, text, part] of [["a.csv", "a,b\n1,2\n", "rows"], ["a.blend", undefined, "picture"]] as const) {
  test(`${name}: an answer that is cut off in the middle by loading the page again isn't spoken of`, async () => {
    const it = await open(name, text)
    await turned(it.page, 1)
    // As the browser does it: the beginning of the answer is here, and the rest never comes.
    await it.page.evaluate((part) => {
      const real = window.fetch
      const cutting = async (...all: Parameters<typeof fetch>) => {
        const answer = await real(...all)
        if (!String(all[1]?.body).includes(`"ask":"${part}"`)) return answer
        const cut = (body: ReadableStreamDefaultController) =>
          addEventListener("beforeunload", () => body.error(new TypeError("Failed to fetch")), true)
        document.documentElement.dataset.cut = "true"
        return new Response(new ReadableStream({ start: cut }), { status: answer.status })
      }
      window.fetch = cutting as typeof fetch
    }, part)
    // Somebody else saves it, so the page asks anew.
    await until(() => existsSync(it.path), "it is made")
    it.write(it.text().replace("Cube", "Block").replace("1,2", "3,4"))
    await it.page.locator("[data-cut]").waitFor({ state: "attached" })
    await it.page.reload()
    await turned(it.page, 1)
    await sleep(300)
    expect(it.heard).toEqual([])
    await it.close()
  })
}

test("a file that is closed while nobody types is closed at once", async () => {
  for (const name of ["a.csv", "a.slides.html"]) {
    const it = await open(name)
    await turned(it.page, 0)
    const start = Date.now()
    it.say(`close ${name}`)
    await until(() => !it.address(), "the page is over")
    expect(Date.now() - start).toBeLessThan(1500)
    await it.close()
  }
})

test("a change that is refused while the file closes is said with what was typed", async () => {
  const it = await open("a.csv", "a,b\n1,2\n")
  await turned(it.page, 1)
  await cell(it.page).dblclick()
  await it.page.keyboard.type("Typed")
  it.write("a,b\n8,9\n1,2\n")
  it.say("close a.csv")
  await until(() => it.heard.length > 0, "it is said")
  expect(it.heard[0].said).toContain("You wrote: Typed")
  expect(it.text()).toBe("a,b\n8,9\n1,2\n")
  await it.close()
})

test("the browser asks to stay only when something large would be lost, and never once the window closes the file", async () => {
  const text = `<section><h1>Hi</h1><p>${"many words ".repeat(8000)}</p></section>`
  for (const closes of [false, true]) {
    const it = await open("a.slides.html", text)
    await turned(it.page, 1)
    let asked = 0
    it.page.on("dialog", (dialog) => {
      asked++
      dialog.accept()
    })
    await heading(it.page).dblclick()
    await it.page.keyboard.type("Typed")
    if (closes) {
      // The page can't send it, so the window still waits when the page is ended.
      await it.page.route("**/change?*", () => {})
      it.say("close a.slides.html")
      await it.page.waitForRequest(/change/)
    }
    const gone = it.page.waitForEvent("close")
    await it.page.close({ runBeforeUnload: true })
    await gone
    expect(asked).toBe(closes ? 0 : 1)
    await it.close()
  }
})

test("a table whose page doesn't finish comes back once, and what is lost after that is said", async () => {
  const it = await open("a.csv", "a,b\n1,2\n")
  await turned(it.page, 1)
  await cell(it.page).dblclick()
  await it.page.keyboard.type("Typed")
  // The page hangs: nothing of it arrives any more.
  await it.page.route(/ask|finished/, () => {})
  it.say("close a.csv")
  await until(() => it.heard.length > 0, "it is said", 15_000)
  expect(it.heard[0].said).toContain("is open again")
  expect(it.address()).toBeTruthy()
  it.say("close a.csv")
  await until(() => !it.address(), "it is closed", 15_000)
  await until(() => it.heard.length > 1, "it is said")
  expect(it.heard[1].said).toContain("is lost")
  expect(it.text()).toBe("a,b\n1,2\n")
  await it.close()
})
