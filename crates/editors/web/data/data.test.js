import { isDeepStrictEqual } from "node:util";

import { expect, test } from "@playwright/test";

import { browser, open, stop } from "../slides/stage.js";
import { ticks } from "./chart.js";
import example from "./example.json" with { type: "json" };

test.afterAll(stop);

/** Answers as the reader does in the example, which its own test compares with the real one. */
function reader() {
  let at = 0;
  const same = (a, b) => isDeepStrictEqual(a, b);
  const file = {
    get text() {
      return example.states[at].file;
    },
    answer(what) {
      const state = example.states[at];
      const found = state.answers.find(({ ask }) => same({ ...ask, table: "" }, { ...what, table: "" }));
      if (found) return found.answer;
      if (!same(what, state.change)) throw new Error(`not in the example: ${JSON.stringify(what)}`);
      return { stamp: String(++at + 1) };
    },
  };
  return file;
}

const cell = (page, row, column) => page.locator(`.table [data-row="${row}"][data-column="${column}"]`);
const words = (page) => page.locator(".row").evaluateAll((rows) => rows.map((row) => [...row.children].map((one) => one.textContent)));

test("a cell is changed, a row removed, and the file has it", async () => {
  const file = reader();
  const { page, calls, shut } = await open("data", undefined, { answer: file.answer });
  expect(await words(page)).toEqual([["1", "Fern", "3"], ["2", "Ivy", "5"], ["3", "Fern", "4"]]);
  await cell(page, 1, 1).dblclick();
  await page.keyboard.type("about 6, or 7");
  await page.keyboard.press("Enter");
  await cell(page, 1, 1).filter({ hasText: "about 6, or 7" }).waitFor();
  expect(file.text).toBe(example.states[1].file);
  await cell(page, 0, 0).click();
  await page.click("[data-do=remove]");
  await page.locator(".where", { hasText: "2 rows" }).waitFor();
  expect(file.text).toBe(example.states[2].file);
  expect(await calls("say")).toEqual([]);
  await shut();
});

test("the keyboard reaches every cell, and Escape forgets", async () => {
  const file = reader();
  const { page, shut } = await open("data", undefined, { answer: file.answer });
  await cell(page, 0, 0).click();
  for (const key of ["ArrowDown", "ArrowRight", "x", "Escape"]) await page.keyboard.press(key);
  expect(file.text).toBe(example.states[0].file);
  expect(await page.locator(".picked").textContent()).toBe("5");
  await shut();
});

test("a chart is drawn, kept, and there again the next time", async () => {
  const { page, calls, shut } = await open("data", undefined, { answer: reader().answer });
  await page.click("[data-do=chart]");
  await page.locator("svg .bar").first().waitFor();
  expect(await page.locator("svg .label").allTextContents()).toEqual(["Fern", "Ivy"]);
  await page.hover("svg .bar:nth-child(2)");
  expect(await page.textContent(".tip")).toBe("Ivy5 size");
  const [kept] = (await calls("keep")).at(-1);
  await shut();
  const again = await open("data", undefined, { answer: reader().answer, kept });
  await again.page.locator("svg .bar").first().waitFor();
  await again.shut();
});

test("a comment names the cell", async () => {
  const { page, calls, shut } = await open("data", undefined, { answer: reader().answer });
  await cell(page, 1, 1).click();
  await page.click("[data-do=comment]");
  await page.keyboard.type("In cm?");
  await page.keyboard.press("Enter");
  expect(await calls("comment")).toEqual([[{ lines: undefined, about: 'Row 2, "size"', text: "In cm?" }]]);
  await shut();
});

test("a comment that the window doesn't take stays in its field", async () => {
  const { page, calls, shut } = await open("data", undefined, { answer: reader().answer });
  await cell(page, 1, 1).click();
  await page.click("[data-do=comment]");
  await page.keyboard.type("In cm?");
  await page.evaluate(() => void (takes = false));
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await calls("comment")).length).toBe(1);
  await expect(page.locator(".bar textarea")).toBeVisible();
  expect(await page.inputValue(".bar textarea")).toBe("In cm?");
  await shut();
});

/** Ten million rows, of which each says its number. */
function endless(changes = true) {
  const asked = [];
  const count = 10_000_000;
  const answer = (what) => {
    asked.push(what);
    if (what.ask === "open") {
      return { tables: ["all"], table: "all", columns: [{ name: "at", kind: "INTEGER" }], count, stamp: "1", changes };
    }
    if (what.ask === "change") throw new Error("Somebody else changed it.");
    const rows = Array.from({ length: Math.min(what.count, count - what.first) }, (_, at) => [{ number: `${what.first + at}` }]);
    return { rows, stamp: "1" };
  };
  return { answer, asked };
}

test("only what is on the screen is asked for, up to the last of ten million rows", async () => {
  const { answer, asked } = endless();
  const { page, shut } = await open("data", undefined, { answer });
  await cell(page, 0, 0).click();
  await page.keyboard.press("Control+End");
  await cell(page, 9_999_999, 0).filter({ hasText: "9999999" }).waitFor();
  await page.keyboard.press("ArrowUp");
  await page.locator(".picked", { hasText: "9999998" }).waitFor();
  await page.locator(".table").evaluate((table) => (table.scrollTop = table.scrollHeight / 2));
  await page.waitForFunction(() => {
    const at = Number(document.querySelector(".row .at").textContent);
    return Math.abs(at - 5_000_000) < 10_000;
  });
  const rows = asked.filter((what) => what.ask === "rows").reduce((sum, what) => sum + what.count, 0);
  expect(rows).toBeLessThan(1500);
  await shut();
});

test("a change that is refused is said, and one that isn't allowed can't be made", async () => {
  const refused = await open("data", undefined, { answer: endless().answer });
  await cell(refused.page, 0, 0).click();
  await refused.page.keyboard.type("7");
  await refused.page.keyboard.press("Enter");
  await refused.page.waitForFunction(() => calls.some(([what]) => what === "say"));
  expect(await refused.calls("say")).toEqual([["Somebody else changed it."]]);
  // What was typed is still there, also when the person goes elsewhere, until they forget it.
  const field = refused.page.locator(".typed textarea");
  await field.waitFor();
  await refused.page.locator(".where").click();
  expect(await field.inputValue()).toBe("7");
  await field.press("Escape");
  expect(await cell(refused.page, 0, 0).textContent()).toBe("0");
  await refused.shut();
  const { answer, asked } = endless(false);
  const { page, shut } = await open("data", undefined, { answer });
  expect(await page.isVisible("[data-do=row]")).toBe(false);
  await cell(page, 0, 0).dblclick();
  await page.keyboard.press("Delete");
  expect(await page.locator(".typed").count()).toBe(0);
  expect(asked.filter((what) => what.ask === "change")).toEqual([]);
  await shut();
});

test("words from a file are shown as words", async () => {
  const bad = "<img src=x onerror='window.ran = 1'>";
  const answer = ({ ask }) => ({
    open: { tables: [""], table: "", columns: [{ name: bad, kind: "" }], count: 1, stamp: "1", changes: true },
    rows: { rows: [[{ text: bad }]], stamp: "1" },
    chart: { form: "bars", bars: [{ x: bad, y: [1] }], rest: null, series: [bad, "b"] },
  })[ask];
  const { page, shut } = await open("data", undefined, { answer });
  await page.click("[data-do=chart]");
  await page.hover("svg .bar");
  expect(await page.locator("img").count()).toBe(0);
  expect(await page.evaluate(() => window.ran)).toBeUndefined();
  expect(await page.locator(".tip .when").textContent()).toBe(bad);
  await shut();
});

test("the numbers beside a chart are round and hold all of it", () => {
  for (const [least, most] of [[0, 7], [-3.2, 0.4], [12, 12], [0, 1e9], [0.001, 0.0023], [99, 101]]) {
    const all = ticks(least, most);
    expect(all.length).toBeGreaterThan(1);
    expect(all.length).toBeLessThan(10);
    expect(all[0]).toBeLessThanOrEqual(least);
    expect(all.at(-1)).toBeGreaterThanOrEqual(most * (1 - 1e-9));
  }
});

test("in a narrow display every button is there", async () => {
  const { page, shut } = await open("data", undefined, { answer: reader().answer, size: { width: 440, height: 600 } });
  for (const button of await page.locator("header button:visible").all()) {
    const { x, width } = await button.boundingBox();
    expect(x >= 0 && x + width <= 440).toBe(true);
  }
  await shut();
});

test("a table that takes a while says so", async () => {
  const { answer } = reader();
  let go;
  const waits = new Promise((done) => (go = done));
  const slow = async (what) => (what.ask === "open" && (await waits), answer(what));
  const opening = open("data", undefined, { answer: slow });
  const { contexts } = await browser().then((chrome) => ({ contexts: () => chrome.contexts() }));
  await expect.poll(async () => (await contexts().at(-1)?.pages()[0]?.textContent(".where").catch(() => "")) ?? "").toBe("Reading…");
  go();
  const { page, shut } = await opening;
  await expect(page.locator(".where")).toHaveText(/rows/);
  await shut();
});

test("what is typed reaches the picked cell, wherever the table was scrolled to", async () => {
  const rows = [...Array(30_000)].map((_, at) => [{ text: `a${at}` }, { number: String(at === 29_999 ? 1_111_111 : at) }]);
  const changes = [];
  const answer = async (what) => {
    const about = { stamp: "1", count: rows.length, columns: [{ name: "a", kind: "" }, { name: "n", kind: "" }], table: "", tables: [], changes: true };
    if (what.ask === "open") return about;
    if (what.ask === "rows") return { stamp: "1", rows: rows.slice(what.first, what.first + what.count) };
    changes.push(what.change);
    return about;
  };
  const { page, shut } = await open("data", undefined, { answer, size: { width: 500, height: 400 } });
  await cell(page, 2, 0).click();
  await page.keyboard.press("End");
  await expect(cell(page, 2, 1)).toHaveClass(/picked/);
  await page.keyboard.press("Home");
  await expect(cell(page, 2, 0)).toHaveClass(/picked/);
  // Far enough for its rows to be forgotten.
  for (let at = 1; at <= 60; at++) {
    await page.locator(".table").evaluate((table, at) => (table.scrollTop = at * 28 * 450), at);
    await page.waitForTimeout(20);
  }
  await expect(cell(page, 2, 0)).toHaveCount(0);
  await page.keyboard.type("Typed");
  await page.keyboard.press("Enter");
  await expect.poll(() => changes.map(({ set }) => [set.row, set.to])).toEqual([[2, "Typed"]]);
  // A number is never cut: there is room for the longest that was seen.
  await page.keyboard.press("Control+End");
  const last = cell(page, 29_999, 1);
  await expect(last).toHaveText("1111111");
  await expect.poll(() => last.evaluate((one) => one.scrollWidth <= one.clientWidth)).toBe(true);
  await shut();
});
