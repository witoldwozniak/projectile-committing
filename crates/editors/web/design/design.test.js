import { expect, test } from "@playwright/test";

import { misbehaving } from "../slides/misbehaving.js";
import { open, stop } from "../slides/stage.js";

const PAGE = `<!doctype html>
<style>.cards { display: grid; grid-template-columns: repeat(2, 1fr) } @media (max-width: 600px) { .cards { display: block } }
.card { min-height: 700px }</style>
<h1>Greenhouse</h1>
<div class="cards"><div class="card"><h2>Fern</h2><p>Water it <i>twice</i> a week.</p></div>
<div class="card"><h2>Ivy</h2><button>Done</button></div></div>
`;
test.afterAll(stop);

test("the page is laid out at the width that is picked, and remembers it", async () => {
  const { page, inside, calls, shut } = await open("design", PAGE);
  const wide = () => inside.locator("html").evaluate((html) => html.ownerDocument.defaultView.innerWidth);
  const left = (name) => inside.locator("h2", { hasText: name }).evaluate((one) => one.getBoundingClientRect().left);
  expect([await wide(), (await left("Ivy")) > (await left("Fern"))]).toEqual([1280, true]);
  await page.click("text=Phone");
  expect([await wide(), await left("Ivy")]).toEqual([390, await left("Fern")]);
  expect(await calls("keep")).toEqual([[{ width: 390 }]]);
  await shut();
  const again = await open("design", PAGE, { kept: { width: 390 } });
  expect(await again.page.textContent(".where")).toBe("390 wide");
  await again.shut();
});

test("a text is changed where it is, and the page doesn't jump", async () => {
  const { page, inside, saved, shut } = await open("design", PAGE, { kept: { width: 390 } });
  await inside.locator("button").dblclick();
  const place = () => inside.locator("html").evaluate((html) => html.ownerDocument.defaultView.scrollY);
  const before = await place();
  expect(before).toBeGreaterThan(100);
  await page.keyboard.type("Watered");
  await page.keyboard.press("Enter");
  await inside.locator("button", { hasText: "Watered" }).waitFor();
  expect(await place()).toBe(before);
  expect(await saved()).toEqual([PAGE.replace("Done", "Watered")]);
  await page.click("[data-do=undo]");
  await inside.locator("button", { hasText: "Done" }).waitFor();
  await inside.locator("body").press("Control+Shift+z");
  await inside.locator("button", { hasText: "Watered" }).waitFor();
  await page.click("[data-do=undo]");
  await inside.locator("button", { hasText: "Done" }).waitFor();
  await page.keyboard.press("Control+y");
  await inside.locator("button", { hasText: "Watered" }).waitFor();
  expect((await saved()).length).toBe(5);
  // The change of an agent is shown, and can't be taken back from here.
  await page.evaluate((text) => editor.show(text), PAGE.replace("Fern", "Moss"));
  await inside.locator("h2", { hasText: "Moss" }).waitFor();
  expect(await page.isDisabled("[data-do=undo]")).toBe(true);
  await shut();
});

test("a comment says where it was made", async () => {
  const { page, inside, calls, shut } = await open("design", PAGE);
  await inside.locator("p").click();
  await page.click(".bar [data-do=comment]");
  await page.keyboard.type("Once");
  await page.click("text=Add to message");
  const about = "Water it twice a week. (1280 wide)";
  expect(await calls("comment")).toEqual([[{ lines: [5, 5], about, text: "Once" }]]);
  await shut();
});

test("nothing in the file runs or loads, and nothing leads out of the page", () => misbehaving("design"));
