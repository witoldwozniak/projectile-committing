// Slides and Design with the real program behind the page.
import { type Page, expect, test } from "@playwright/test"
import { open, sleep, stop, turned, until } from "../test"
import { lure } from "./misbehaving.js"

test.afterAll(stop)

const inside = (page: Page) => page.frameLocator(".stage iframe")
const DECK = `<!doctype html>
<title>Harbor</title>
<section>
  <h1>Harbor lights</h1>
</section>


<section>
  <h2>Findings</h2>
</section>
`

for (const name of ["new.slides.html", "new.design.html"]) {
  test(`${name} is made, changed by both, and opens again as it was`, async () => {
    const it = await open(name)
    await until(() => it.stands().stands === "saved", "the new file is there")
    const blank = it.text()
    expect(blank.startsWith("<!doctype html>")).toBe(true)
    await inside(it.page).locator("h1").dblclick()
    await it.page.keyboard.type("Harbor")
    await it.page.keyboard.press("Enter")
    await until(() => it.text().includes("<h1>Harbor</h1>"), "the change is on disk")
    // The agent writes with its file tools.
    it.write(it.text().replace("Double-click a text to change it.", "Written by an agent"))
    await inside(it.page).getByText("Written by an agent").waitFor()
    const now = it.text()
    await it.page.close()
    const again = await it.view()
    await inside(again).getByText("Written by an agent").waitFor()
    await inside(again).locator("h1", { hasText: "Harbor" }).waitFor()
    expect(it.text()).toBe(now)
    expect([it.problems, it.outside]).toEqual([[], []])
    await it.close()
  })
}

test("two changes at once are both kept", async () => {
  const it = await open("a.slides.html", DECK)
  await turned(it.page, 1)
  await inside(it.page).locator("h1").dblclick()
  await it.page.keyboard.type("Mine")
  it.write(DECK.replace("Findings", "Theirs"))
  await sleep(300)
  await it.page.keyboard.press("Enter")
  await until(() => it.text() === DECK.replace("Findings", "Theirs").replace("Harbor lights", "Mine"), "both are on disk")
  await it.page.locator("nav li:nth-child(2) button[title=Theirs]").waitFor()
  await it.close()
})

test("comments and links reach the window, and a link to a file of the computer goes nowhere", async () => {
  const it = await open("a.slides.html", DECK.replace("</h1>", '</h1>\n  <a href="file:///etc/passwd">bad</a> <a href="https://example.com/">good</a>'))
  await inside(it.page).locator("h1").click()
  await it.page.click(".bar [data-do=comment]")
  await it.page.keyboard.type("Which harbor?")
  await it.page.keyboard.press("Enter")
  await until(() => it.heard.length === 1, "the comment is there")
  for (const link of ["bad", "good"]) await inside(it.page).getByText(link).click({ modifiers: ["Control"] })
  await until(() => it.heard.length === 3, "the links are there")
  expect(it.heard[0]).toEqual({ comment: { path: "a.slides.html", lines: [4, 4], text: 'On "Harbor lights": Which harbor?' } })
  expect(it.heard[1].said).toContain("left alone")
  expect(it.heard[2]).toEqual({ followed: "https://example.com/" })
  await it.close()
})

test("the PDF is printed from the prepared slides", async () => {
  const it = await open("a.slides.html", DECK)
  await turned(it.page, 1)
  await it.page.evaluate(() => {
    const add = document.body.append
    document.body.append = function (...all) {
      add.apply(this, all)
      const frame = all[0] as HTMLIFrameElement
      const print = () => {
        const page = frame.contentDocument!
        Object.assign(window, { printed: [page.querySelectorAll("[data-paper-slide]").length, frame.getAttribute("sandbox")] })
      }
      frame.addEventListener("load", () => (frame.contentWindow!.print = print), { capture: true, once: true })
    }
  })
  await it.page.click("[data-do=export]")
  await it.page.click("[data-do=print]")
  await it.page.waitForFunction(() => "printed" in window)
  expect(await it.page.evaluate(() => (window as any).printed)).toEqual([2, "allow-same-origin allow-modals"])
  expect(it.problems).toEqual([])
  await it.close()
})

for (const name of ["bad.slides.html", "bad.design.html"]) {
  test(`a file that misbehaves reaches neither the network nor the window: ${name}`, async () => {
    const { bait, hits, file } = await lure()
    const it = await open(name, "<section><h1>Hi</h1></section>")
    await turned(it.page, 1)
    const at = new URL(it.address()!)
    // It knows the address of the window's server and even its own, which no file can know.
    const calls = ["open", "tell?viewer=1", "change?viewer=1", "ask?viewer=1", "next?viewer=1", "kept", "main.js"]
    const tries = calls
      .map((call) => `${at.href}${call}`)
      .map((url) => `<img src="${url}"><link rel="stylesheet" href="${url}"><iframe src="${url}"></iframe>
        <form method="post" action="${url}"><button class="own">x</button></form><p style="background:url(${url})">p</p>`)
    // What was blocked shows up as a request too, but never gets an answer.
    const answers: string[] = []
    it.page.context().on("response", (response) => {
      if (response.frame() !== it.page.mainFrame()) answers.push(response.url())
    })
    it.write(file.replace("<section>", `<section>${tries.join("")}`))
    await inside(it.page).locator(".own").first().waitFor()
    for (const one of await inside(it.page).locator(".own").all()) await one.click({ force: true })
    await sleep(400)
    expect(hits).toEqual([])
    expect(answers).toEqual([])
    // Had anybody else opened the file, this page wouldn't have it any more.
    expect(await it.page.locator("#says").count()).toBe(0)
    expect(it.heard).toEqual([])
    expect(await it.page.evaluate(() => "ran" in window)).toBe(false)
    await it.close()
    bait.close()
  })
}
