// 3D Builds with the real program behind the page, and a stand-in for Baku behind that.
import { expect, test } from "@playwright/test"
import { mkdtempSync, rmSync, symlinkSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { open, sleep, stop, until } from "../test"

const folder = mkdtempSync(join(tmpdir(), "editors-baku-"))
symlinkSync(join(import.meta.dirname, "../../src/builds/stand-in.py"), join(folder, "ba"))
process.env.PROJECTILE_BAKU = join(folder, "ba")
test.afterAll(async () => {
  await stop()
  rmSync(folder, { recursive: true })
})

test("a new build is made, changed by both, and opens again as it was", async () => {
  const it = await open("new.blend")
  await it.page.locator("li", { hasText: "Cube" }).click()
  await it.page.locator("img[src^=data]").waitFor()
  await it.page.fill("[name=name]", "Plinth")
  await it.page.keyboard.press("Enter")
  await until(() => it.text().includes("Plinth"), "the change is on disk")
  // One after the other, faster than they are saved.
  for (const [axis, value] of [[1, "0.123456"], [2, "2"], [3, "3"]]) {
    await it.page.fill(`[data-of=location] input:nth-of-type(${axis})`, String(value))
    await it.page.keyboard.press("Tab")
  }
  await until(() => String(it.json()[0].location) === "0.123456,2,3", "all three are on disk")
  await it.page.click("[data-do=undo]")
  await until(() => String(it.json()[0].location) === "0.123456,2,1", "the last one is taken back")
  // The agent saves it with its own Baku.
  it.write(it.text().replace("Sun", "Moon"))
  await it.page.locator("li", { hasText: "Moon" }).waitFor()
  await it.page.close()
  const again = await it.view()
  await again.locator("li", { hasText: "Plinth" }).waitFor()
  expect(it.json().map((one: { name: string }) => one.name)).toEqual(["Plinth", "Moon"])
  expect([it.heard, it.problems, it.outside]).toEqual([[], [], []])
  await it.close()
})

test("a build that somebody else is still writing isn't called broken, and one that stays broken is", async () => {
  const it = await open("a.blend")
  await it.page.locator("li", { hasText: "Cube" }).waitFor()
  await it.page.locator("img[src^=data]").waitFor()
  // In pieces, as a program does that is slow. Each is there long enough to be read.
  const whole = it.text().replace("Cube", "Block")
  for (const piece of ["", whole.slice(0, 40), whole.slice(0, 90), whole]) {
    it.write(piece)
    await sleep(400)
  }
  await it.page.locator("li", { hasText: "Block" }).waitFor()
  expect([it.heard, it.problems]).toEqual([[], []])
  it.write("no build")
  await until(() => it.heard.length > 0, "it is said")
  expect(it.heard[0].said).toContain("not supported")
  it.write(whole)
  await it.page.locator("li", { hasText: "Block" }).waitFor()
  await it.close()
})
