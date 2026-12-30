import { setTimeout as sleep } from "node:timers/promises";
import { isDeepStrictEqual } from "node:util";

import { expect, test } from "@playwright/test";

import { browser, open, stop } from "../slides/stage.js";
import { ticks } from "./chart.js";
import { cellsOf, copied } from "./pasted.js";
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

test("copied cells are read as spreadsheets write them", () => {
  for (const [text, cells] of [
    ["word", [["word"]]],
    ['"word"', [['"word"']]],
    ["a\tb\r\nc\td\r\n", [["a", "b"], ["c", "d"]]],
    ['"two\nlines"\t"say ""hi"""\n', [["two\nlines", 'say "hi"']]],
    ['"odd" word\tb', [['"odd" word', "b"]]],
    ["a\t\n\tb", [["a", ""], ["", "b"]]],
    ["a\n\nb\0", [["a"], [""], ["b"]]],
    ["a\t", [["a", ""]]],
    ['"\t', [['"', ""]]],
  ])
    expect(cellsOf(text), JSON.stringify(text)).toEqual(cells);
});

test("a cell that is copied is one cell where it is pasted, whatever is in it", () => {
  const signs = ["a", "\t", "\n", '"', " ", ",", '""'];
  for (let seed = 0; seed < signs.length ** 4; seed++) {
    const text = [0, 1, 2, 3].map((at) => signs[Math.floor(seed / signs.length ** at) % signs.length]).join("");
    expect(cellsOf(copied(text)), JSON.stringify(text)).toEqual([[text]]);
  }
  expect([copied('say "hi"'), copied("")]).toEqual(['say "hi"', ""]);
});

test("undoing and redoing go through the reader, one after the other", async () => {
  const file = reader();
  const asked = [];
  let steps = { undo: 0, redo: 0 };
  const answer = (what) => {
    if (what.ask !== "travel" && what.ask !== "change") return file.answer(what);
    asked.push(what.ask === "travel" ? what.back : what.change);
    if (what.ask === "change") steps = { undo: 1, redo: 0 };
    else if (steps[what.back ? "undo" : "redo"] === 0) throw new Error("There is nothing to undo.");
    else steps = what.back ? { undo: 0, redo: 1 } : { undo: 1, redo: 0 };
    return { stamp: "1", ...steps };
  };
  const { page, calls, shut } = await open("data", undefined, { answer });
  const [undo, redo] = [page.locator("[data-do=undo]"), page.locator("[data-do=redo]")];
  await expect(undo).toBeDisabled();
  await cell(page, 0, 0).click();
  await page.click("[data-do=remove]");
  // As it is when the last row went, and its button is gray.
  await page.evaluate(() => document.activeElement.blur());
  await page.keyboard.press("Control+z");
  await expect(redo).toBeEnabled();
  await redo.click();
  await undo.click();
  await expect(redo).toBeEnabled();
  await expect(undo).toBeDisabled();
  await page.keyboard.press("Control+Shift+z");
  await expect(undo).toBeEnabled();
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Control+y");
  await expect(undo).toBeEnabled();
  expect(asked.slice(1)).toEqual([true, false, true, false, true, false]);
  // In a cell, it is about the letters there.
  await page.keyboard.press("x");
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Escape");
  expect(asked).toHaveLength(7);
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

/** A file of `count` rows that all look the same, so that a value in the wrong row isn't refused. Its rows come late. */
function slow(count, wait, changes = () => 0) {
  const rows = [...Array(count)].map(() => ["7", "7"]);
  const cells = (row) => row.map((one) => (one === "" ? "null" : { number: one }));
  let version = 1;
  const about = () => {
    const columns = ["a", "b"].map((name) => ({ name, kind: "" }));
    return { stamp: String(version), count: rows.length, columns, table: "", tables: [], changes: true };
  };
  const answer = async (what) => {
    if (what.ask === "open") return about();
    if (what.ask === "rows") {
      const answer = { stamp: String(version), rows: rows.slice(what.first, what.first + what.count).map(cells) };
      await sleep(wait());
      return answer;
    }
    await sleep(changes());
    if (what.stamp !== String(version)) throw new Error("Somebody else changed it.");
    const { set, remove_row: gone } = what.change;
    if (gone) rows.splice(gone.row, 1);
    else {
      if (JSON.stringify(cells(rows[set.row])[set.column]) !== JSON.stringify(set.was)) throw new Error("It is another cell.");
      rows[set.row][set.column] = set.to;
    }
    version++;
    return about();
  };
  /** An agent saves the file with another value. */
  const others = (row, column, value) => ((rows[row][column] = value), version++);
  return { answer, rows, others };
}

test("a column of numbers that is typed before its rows are here goes where it was typed", async () => {
  const file = slow(3000, () => 400);
  const { page, calls, shut } = await open("data", undefined, { answer: file.answer, size: { width: 500, height: 400 } });
  await cell(page, 0, 0).click();
  await page.keyboard.press("Control+End");
  for (let at = 0; at < 20; at++) await page.keyboard.press("ArrowUp");
  for (const key of ["1", "2", "Enter", "1", "3", "Enter", "x", "Escape", "ArrowDown", "a", "b", "Backspace", "Tab", "5", "Enter"]) {
    await page.keyboard.press(key);
  }
  await page.evaluate(() => editor.finish());
  const wanted = [...Array(3000)].map(() => ["7", "7"]);
  [wanted[2979][0], wanted[2980][0], wanted[2982][0], wanted[2982][1]] = ["12", "13", "a", "5"];
  expect(file.rows).toEqual(wanted);
  expect(await calls("say")).toEqual([]);
  await shut();
});

test("a value that goes back to what the page still shows is saved too", async () => {
  for (const [wanted, ...keys] of [
    [["7", "7"], "9", "9", "8", "Enter", "ArrowUp", "7", "Enter"],
    [["7", "7"], "ArrowRight", "9", "9", "8", "Tab", "7", "Enter"],
    [["7", "7"], "9", "Enter", "ArrowUp", "Delete", "7", "Enter"],
    [["", "7"], "Delete", "9", "Enter", "ArrowUp", "Delete"],
    // A field that is only opened and closed changes nothing, whatever it shows.
    [["9", "7"], "9", "Enter", "ArrowUp", "Enter", "Enter"],
  ]) {
    for (const wait of [0, 150]) {
      const file = slow(20, () => 0, () => wait);
      const { page, calls, shut } = await open("data", undefined, { answer: file.answer, size: { width: 500, height: 400 } });
      await cell(page, 1, 0).click();
      for (const key of keys) await page.keyboard.press(key);
      await page.evaluate(() => editor.finish());
      expect([keys, wait, file.rows[1], await calls("say")]).toEqual([keys, wait, wanted, []]);
      expect(file.rows.filter((_, at) => at !== 1).flat().every((one) => one === "7")).toBe(true);
      await shut();
    }
  }
});

test("a value that goes back is saved or said, also when an agent saves the file in between", async () => {
  const file = slow(20, () => 0);
  const { page, calls, shut } = await open("data", undefined, { answer: file.answer, size: { width: 500, height: 400 } });
  await cell(page, 1, 0).click();
  await page.keyboard.type("998");
  await page.keyboard.press("Enter");
  await expect.poll(() => file.rows[1][0]).toBe("998");
  // The page hasn't been told of it.
  file.others(5, 1, "6");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.type("7");
  await page.keyboard.press("Enter");
  await page.evaluate(() => editor.finish());
  expect(file.rows[5][1]).toBe("6");
  // Saved, when the page had seen the agent's file by then. Otherwise it is in its field again, or it is said.
  const [said, field] = [(await calls("say")).flat().join(" "), page.locator(".typed textarea")];
  if (file.rows[1][0] === "7") expect(said).toBe("");
  else expect([said, (await field.count()) ? await field.inputValue() : said.match(/: (\d+)$/)?.[1]]).toEqual([expect.stringMatching(/./), "7"]);
  await shut();
});

test("a refused value is said when somebody types on, or the file closes, before it is back in its field", async () => {
  for (const next of ["types", "closes"]) {
    // The rows that say where the value belongs now come late.
    let [refused, asked] = [false, false];
    const file = slow(20, () => (refused ? ((asked = true), 400) : 0));
    const answer = async (what) => {
      if (what.ask !== "change") return file.answer(what);
      refused = true;
      file.others(5, 1, "6");
      throw new Error("Somebody else changed it.");
    };
    const { page, calls, shut } = await open("data", undefined, { answer, size: { width: 500, height: 400 } });
    await cell(page, 1, 0).click();
    await page.keyboard.type("42");
    await page.keyboard.press("Enter");
    await expect.poll(() => asked).toBe(true);
    if (next === "types") {
      await page.keyboard.type("5");
      await expect.poll(async () => (await calls("say")).length).toBe(2);
      expect(await page.locator(".typed textarea").inputValue()).toBe("5");
    } else await page.evaluate(() => editor.finish());
    expect([next, (await calls("say")).flat()]).toEqual([next, ["Somebody else changed it.", "This wasn't saved. You wrote: 42"]]);
    await shut();
  }
});

// With `few` values and cells, they are often changed back while the change before is still on its way.
for (const few of [false, true]) test(`whatever keys are pressed, and however late the rows come, each value goes into its own cell${few ? ", also with few values" : ""}`, async () => {
  for (let seed = 1; seed <= 8; seed++) {
    // The keys are the same each time, whenever the page asks for something.
    const chance = (state) => (below) => (state = (state * 48271) % 2147483647) % below;
    const [random, late] = [chance(seed * 7919), chance(seed * 104729)];
    const file = slow(2000, () => late(4) * 60, () => (few ? late(3) * 40 : 0));
    const { page, calls, shut } = await open("data", undefined, { answer: file.answer, size: { width: 500, height: 400 } });
    await cell(page, 1, 0).click();
    const jump = (await page.locator(".table").evaluate((table) => Math.floor((table.clientHeight - 28) / 28))) - 1;
    // What the keys mean: the picked cell, and the field over it, whose words are all selected at first.
    const wanted = file.rows.map((row) => [...row]);
    let [row, column, field] = [1, 0, undefined];
    const pressed = [];
    const press = async (key) => {
      pressed.push(key);
      await page.keyboard.press(key);
    };
    const go = (by, over) => ([row, column] = [Math.max(0, Math.min(1999, row + by)), Math.max(0, Math.min(1, over))]);
    const commit = () => {
      if (field.changed) wanted[row][column] = field.words;
      field = undefined;
    };
    for (let at = 0; at < 60; at++) {
      const kind = random(10);
      if (kind < 4) {
        const digit = String(few ? 7 + random(2) : random(10));
        await press(digit);
        field = { words: field && !field.all ? field.words + digit : digit, changed: true };
      } else if (kind === 4 && field) {
        await press("Backspace");
        field = { words: field.all ? "" : field.words.slice(0, -1), changed: true };
      } else if (kind === 4) {
        await press("Delete");
        wanted[row][column] = "";
      } else if (kind === 5 && field) {
        await press("Escape");
        field = undefined;
      } else if (kind === 6 && field) {
        await press("Tab");
        commit();
        go(0, column + 1);
      } else if (kind === 7 && !field) {
        const [key, by] = [["ArrowDown", 1], ["ArrowUp", -1], ["PageDown", jump], ["PageUp", -jump]][random(few ? 2 : 4)];
        // Above the first row are the names of the columns.
        if (row + by < 0) continue;
        await press(key);
        go(by, column);
      } else if (kind === 8 && !field) {
        const end = !few && random(2);
        await press(end ? "Control+End" : "Home");
        if (end) row = 1999;
        else column = 0;
      } else {
        await press("Enter");
        if (field) {
          commit();
          go(1, column);
        } else field = { words: "", all: true, changed: false };
      }
    }
    if (field) commit();
    await page.evaluate(() => editor.finish());
    const differ = file.rows.flatMap((cells, at) => (String(cells) === String(wanted[at]) ? [] : [[at, cells, wanted[at]]]));
    expect({ seed, differ, pressed: differ.length ? pressed.join(" ") : "", said: await calls("say") }).toEqual({ seed, differ: [], pressed: "", said: [] });
    await shut();
  }
});

test("a click ends what is typed before its row is here, and it stays with its cell", async () => {
  const file = slow(3000, () => 300);
  const { page, shut } = await open("data", undefined, { answer: file.answer, size: { width: 500, height: 400 } });
  await cell(page, 0, 0).click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("42");
  await cell(page, 2995, 1).click();
  await page.keyboard.type("43");
  await page.evaluate(() => editor.finish());
  expect([file.rows[2999], file.rows[2995]]).toEqual([["42", "7"], ["7", "43"]]);
  expect(file.rows.flat().filter((one) => one !== "7").length).toBe(2);
  await shut();
});

test("a value stays in its row when one above it is removed at the same time", async () => {
  const file = slow(50, () => 0);
  // No change is done before all keys are pressed, so the table still shows the rows as they were.
  let go;
  const pressed = new Promise((done) => (go = done));
  const late = async (what) => (what.ask === "change" && (await pressed), file.answer(what));
  const { page, calls, shut } = await open("data", undefined, { answer: late, size: { width: 500, height: 600 } });
  file.rows.forEach((row, at) => (row[1] = String(at)));
  await cell(page, 3, 0).click();
  await page.click("[data-do=remove]");
  await cell(page, 9, 0).click();
  await page.keyboard.type("42");
  await page.keyboard.press("Enter");
  // The row that is just going, and a second removal of it.
  await cell(page, 3, 0).click();
  await page.click("[data-do=remove]");
  await cell(page, 3, 0).click();
  await page.keyboard.type("43");
  await page.keyboard.press("Enter");
  go();
  await page.evaluate(() => editor.finish());
  expect(file.rows.length).toBe(49);
  expect(file.rows.filter(([a]) => a !== "7")).toEqual([["42", "9"]]);
  expect(await calls("say")).toEqual([["The row was removed. You wrote: 43"]]);
  await shut();
});
