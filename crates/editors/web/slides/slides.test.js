import { writeFileSync } from "node:fs";

import { expect, test } from "@playwright/test";
import { lure, misbehaving } from "./misbehaving.js";
import { open, stop } from "./stage.js";

const DECK = `<!doctype html>
<html><head><title>Harbor</title>
<script>parent.ran = true</script>
<style>section { background: #0f2a3d; color: #f3ead8; font-size: 32px }</style></head>
<body onload="parent.ran = true"><main>
<section>
  <h1>Harbor   lights</h1>
  <p>What we learned in <b class=red>ten</b> weeks &amp; three storms</p>
</section>
<section><h2>Findings</h2><ul><li>Lamps failed <em>twice</em><li>Nobody noticed &mdash; until March</ul></section>
</main></body></html>
`;

const editor = (text = DECK) => open("slides", text);
test.afterAll(stop);

test("a changed text changes nothing else in the file", async () => {
  const { page, inside, saved, shut } = await editor();
  const line = inside.locator("section p");
  await line.dblclick();
  await page.keyboard.press("End");
  await page.keyboard.type(" <now>");
  await page.keyboard.press("Enter");
  expect(await saved()).toEqual([DECK.replace("three storms", "three storms &lt;now&gt;")]);
  // The next one is made from that, also where the file leaves out the end of an element.
  await page.click("nav li:nth-child(2) button");
  await inside.locator("li").first().dblclick();
  await page.keyboard.type("Fine");
  await page.keyboard.press("Enter");
  const second = (await saved())[1];
  expect(second).toBe(DECK.replace("three storms", "three storms &lt;now&gt;").replace("Lamps failed <em>twice</em>", "Fine"));
  await page.click("[data-do=undo]");
  await page.click("[data-do=undo]");
  expect((await saved()).at(-1)).toBe(DECK);
  await shut();
});

test("Escape keeps what was typed, and undoing takes it back", async () => {
  const { page, inside, saved, shut } = await editor();
  await inside.locator("h1").dblclick();
  await page.keyboard.type("Mine");
  await page.keyboard.press("Escape");
  await inside.locator("h1:not([contenteditable])", { hasText: "Mine" }).waitFor({ timeout: 2000 });
  expect((await saved()).at(-1)).toBe(DECK.replace("Harbor   lights", "Mine"));
  await page.click("[data-do=undo]");
  await inside.locator("h1", { hasText: "Harbor" }).waitFor({ timeout: 2000 });
  expect((await saved()).at(-1)).toBe(DECK);
  // Without a change there is nothing to save.
  const before = (await saved()).length;
  await inside.locator("h1").dblclick();
  await page.keyboard.press("Escape");
  expect((await saved()).length).toBe(before);
  await shut();
});

test("what an agent writes while someone types waits", async () => {
  const { page, inside, saved, calls, shut } = await editor();
  const theirs = DECK.replace("Findings", "What we found");
  const second = page.locator("nav li:nth-child(2) button");
  await inside.locator("h1").dblclick();
  await page.keyboard.type("Mine");
  await page.evaluate((text) => void editor.show(text), theirs);
  expect(await inside.locator("h1").textContent()).toBe("Mine");
  expect(await second.getAttribute("title")).toBe("Findings");
  await page.keyboard.press("Enter");
  // The change names the file that it was made from, so the app can bring both together, and shows what comes of it.
  expect(await calls("save")).toEqual([[DECK.replace("Harbor   lights", "Mine"), DECK]]);
  await page.evaluate((text) => editor.show(text), theirs.replace("Harbor   lights", "Mine"));
  expect(await second.getAttribute("title")).toBe("What we found");
  expect(await inside.locator("h1").textContent()).toBe("Mine");
  // Without a change of the user, it is shown as it came.
  await inside.locator("h1").dblclick();
  await page.evaluate((text) => void editor.show(text), theirs);
  await page.keyboard.press("Escape");
  await inside.locator("h1", { hasText: "Harbor" }).waitFor();
  expect((await saved()).length).toBe(1);
  await shut();
});

test("slides are added after the open one and removed", async () => {
  const { page, saved, shut } = await editor();
  await page.click("[data-do=add]");
  const [added] = await saved();
  expect(added.match(/<section>/g).length).toBe(3);
  expect(added.indexOf("New slide")).toBeLessThan(added.indexOf("Findings"));
  expect(await page.textContent(".where")).toBe("2 of 3");
  await page.click("[data-do=remove]");
  expect((await saved())[1]).toBe(DECK);
  await shut();
});

test("a file without slides says so, and gets its first one", async () => {
  const { page, saved, shut } = await editor("<body><p>Nothing</p></body>");
  expect(await page.textContent(".none")).toContain("no slide yet");
  await page.click("[data-do=add]");
  expect((await saved())[0]).toMatch(/<p>Nothing<\/p>\n<section>[^]*<\/section><\/body>$/);
  await shut();
});

test("a comment names the lines and goes to the message", async () => {
  const { page, inside, calls, shut } = await editor();
  await inside.locator("section p").click();
  await page.click(".bar [data-do=comment]");
  await page.keyboard.type("Which storms?");
  await page.keyboard.press("Enter");
  const about = "What we learned in ten weeks & three storms";
  expect(await calls("comment")).toEqual([[{ lines: [8, 8], about, text: "Which storms?" }]]);
  await shut();
});

test("a comment that is being typed stays open while an agent rewrites the file", async () => {
  const { page, inside, calls, shut } = await editor();
  await inside.locator("section p").click();
  await page.click(".bar [data-do=comment]");
  await page.keyboard.type("Which ");
  // Two at once, one with a slide before it, and then one in which the words themselves are others.
  const more = DECK.replace("<main>", "<main>\n<section><p>First</p></section>");
  await page.evaluate((all) => void all.forEach((text) => editor.show(text)), [DECK.replace("Findings", "Found"), more]);
  await inside.locator("p", { hasText: "First" }).waitFor({ state: "attached" });
  await page.keyboard.type("sto");
  await page.evaluate((text) => editor.show(text), more.replace("three", "four"));
  await inside.locator("p", { hasText: "four" }).waitFor({ state: "attached" });
  await page.keyboard.type("rms?");
  expect([await calls("comment"), await page.inputValue(".bar textarea")]).toEqual([[], "Which storms?"]);
  await page.keyboard.press("Enter");
  await page.waitForSelector(".bar", { state: "hidden" });
  const about = "What we learned in ten weeks & three storms";
  expect(await calls("comment")).toEqual([[{ lines: [9, 9], about, text: "Which storms?" }]]);
  await shut();
});

test("a comment whose element is gone still goes out whole", async () => {
  const { page, inside, calls, shut } = await editor();
  await inside.locator("section p").click();
  await page.click(".bar [data-do=comment]");
  await page.keyboard.type("Whi");
  await page.evaluate(() => editor.show("<section><h1>New</h1></section>"));
  await inside.locator("h1", { hasText: "New" }).waitFor();
  await page.keyboard.type("ch?");
  await page.keyboard.press("Enter");
  await page.waitForSelector(".bar", { state: "hidden" });
  const about = "What we learned in ten weeks & three storms";
  expect(await calls("comment")).toEqual([[{ lines: undefined, about, text: "Which?" }]]);
  await shut();
});

test("a comment that the window doesn't take stays in its field", async () => {
  const { page, inside, calls, shut } = await editor();
  await inside.locator("section p").click();
  await page.click(".bar [data-do=comment]");
  await page.keyboard.type("Which storms?");
  await page.evaluate(() => void (takes = false));
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await calls("comment")).length).toBe(1);
  expect([await page.isVisible(".bar textarea"), await page.inputValue(".bar textarea")]).toEqual([true, "Which storms?"]);
  await page.evaluate(() => void (takes = true));
  await page.keyboard.press("Enter");
  await page.waitForSelector(".bar", { state: "hidden" });
  await page.evaluate(() => editor.finish());
  expect((await calls("comment")).length).toBe(2);
  await shut();
});

test("the file's CSS makes nothing editable, and doesn't get in the way of what is", async () => {
  for (const css of [
    "#k { -webkit-user-modify: read-write !important }",
    "@layer a { #k, section { -webkit-user-modify: read-write !important } }",
    "body, body * { -webkit-user-modify: read-write !important }",
    "#k#k { -webkit-user-modify: read-only !important }",
  ]) {
    const { page, inside, saved, shut } = await editor(`<style>${css}</style><section><p id="k">Keep</p><p>Other</p></section>`);
    await inside.locator("#k").click();
    await page.keyboard.type("lost");
    await page.keyboard.press("Backspace");
    expect(await inside.locator("#k").textContent()).toBe("Keep");
    await inside.locator("#k").click();
    // As a language does in which several keys make a letter. That can't be prevented.
    const line = await page.context().newCDPSession(page);
    await line.send("Input.imeSetComposition", { text: "に", selectionStart: 1, selectionEnd: 1 });
    await line.send("Input.insertText", { text: "日" });
    await expect.poll(() => inside.locator("section").textContent()).toBe("KeepOther");
    await inside.locator("#k").dblclick();
    await page.keyboard.type("Kept");
    await page.keyboard.press("Enter");
    await expect.poll(saved).toEqual([`<style>${css}</style><section><p id="k">Kept</p><p>Other</p></section>`]);
    await shut();
  }
});

test("links in pictures lead nowhere either", async () => {
  const dot = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
  const { page, inside, calls, shut } = await editor(`<section><h1>Map</h1>
<img src="${dot}" width="200" height="100" usemap="#m"><map name="m"><area shape="rect" coords="0,0,200,100" href="https://example.com/area"></map>
<svg width="200" height="100"><a xlink:href="https://example.com/old"><rect id="old" width="90" height="100"/></a>
<a href="https://example.com/new" xlink:href="https://example.com/not"><rect id="new" x="100" width="90" height="100"/></a></svg></section>`);
  for (const what of ["img", "#old", "#new"]) {
    const there = inside.locator(what);
    await there.click({ force: true });
    await there.click({ force: true, button: "middle" });
    await there.click({ force: true, modifiers: ["Control"] });
    await page.waitForTimeout(100);
    expect(await inside.locator("h1").textContent()).toBe("Map");
  }
  expect((await calls("link")).flat()).toEqual(["area", "old", "new"].map((one) => `https://example.com/${one}`));
  expect(page.context().pages().length).toBe(1);
  await shut();
});

test("what was taken back can be done again, until something else is changed", async () => {
  const { page, inside, saved, shut } = await editor();
  const type = async (words) => {
    await inside.locator("h1").dblclick();
    await page.keyboard.type(words);
    await page.keyboard.press("Enter");
    await inside.locator("h1", { hasText: words }).waitFor();
  };
  await type("One");
  await type("Two");
  const shows = (words) => inside.locator("h1", { hasText: words }).waitFor();
  await page.click("[data-do=undo]");
  await shows("One");
  await page.keyboard.press("Control+z");
  await shows("Harbor");
  await page.keyboard.press("Control+Shift+z");
  await shows("One");
  await page.keyboard.press("Control+y");
  await shows("Two");
  await page.click("[data-do=undo]");
  await shows("One");
  await page.click("[data-do=redo]");
  await shows("Two");
  await expect(page.locator("[data-do=redo]")).toBeDisabled();
  expect((await saved()).map((text) => /<h1>(\w+)/.exec(text)[1])).toEqual(["One", "Two", "One", "Harbor", "One", "Two", "One", "Two"]);
  await page.click("[data-do=undo]");
  await shows("One");
  await type("Three");
  await expect(page.locator("[data-do=redo]")).toBeDisabled();
  await shut();
});

test("a double click beside a text selects nothing", async () => {
  const { page, inside, shut } = await editor();
  await inside.locator("section").first().dblclick({ position: { x: 1000, y: 600 } });
  expect(await inside.locator("body").evaluate((body) => String(body.ownerDocument.getSelection()))).toBe("");
  await inside.locator("h1").dblclick();
  await page.keyboard.type("Typed");
  expect(await inside.locator("h1").textContent()).toBe("Typed");
  await page.keyboard.press("Escape");
  await shut();
});

test("in a narrow display every button is there, and the slides can be turned", async () => {
  const { page, inside, shut } = await open("slides", DECK, { size: { width: 440, height: 700 } });
  for (const button of await page.locator("header button:visible").all()) {
    const { x, width } = await button.boundingBox();
    expect(x >= 0 && x + width <= 440).toBe(true);
  }
  await page.click("[data-do=on]");
  await inside.locator("h2").waitFor({ state: "visible" });
  await expect(page.locator("[data-do=on]")).toBeDisabled();
  await page.click("[data-do=back]");
  await inside.locator("h1").waitFor({ state: "visible" });
  await shut();
});

test("presenting goes through the slides with the arrow keys", async () => {
  const { page, inside, calls, shut } = await editor();
  await page.click("[data-do=present]");
  expect(await page.isVisible("header")).toBe(false);
  await page.keyboard.press("ArrowRight");
  await inside.locator("h2").waitFor({ state: "visible" });
  await page.keyboard.press("Escape");
  expect(await page.isVisible("header")).toBe(true);
  expect(await calls("present")).toEqual([[true], [false]]);
  await shut();
});

test("the PDF has a page for each slide", async () => {
  const { page, calls, shut, browser } = await editor();
  await page.click("[data-do=export]");
  await page.click("[data-do=print]");
  const [[html, size]] = await calls("pdf");
  expect(size).toEqual([1280, 720]);
  const paper = await browser.newPage();
  await paper.setContent(html);
  const pdf = (await paper.pdf({ preferCSSPageSize: true, printBackground: true })).toString("latin1");
  expect(pdf.match(/\/Type\s*\/Page\b/g).length).toBe(2);
  // 1280 by 720 points of the screen are 960 by 540 of a PDF.
  expect(pdf).toMatch(/\/MediaBox\s*\[0 0 960 540/);
  await paper.close();
  await shut();
});

/** The words on each page of a PDF of ours, and the pictures, by their head. */
function read(pdf) {
  const text = pdf.toString("latin1");
  const others = new Map([...text.matchAll(/<([0-9a-f]{4})> <([0-9a-f]{8})>\n/g)].map(([, code, both]) => [code, both]));
  const letters = (hex) => hex.match(/.{4}/g).map((one) => others.get(one) ?? one).join("").match(/.{4}/g);
  const words = [...text.matchAll(/BT 3 Tr\n([^]*?)ET/g)].map(([, page]) =>
    [...page.matchAll(/([\d.]+) ([\d.]+) Tm <([0-9a-f]+)> Tj/g)].map(([, x, y, hex]) => ({
      text: letters(hex).map((one) => String.fromCharCode(parseInt(one, 16))).join("").trim(),
      x: Number(x),
      y: Number(y),
    })),
  );
  const pictures = [...text.matchAll(/\/Subtype \/Image \/Width (\d+) \/Height (\d+)[^]*?\/Filter \/(\w+)/g)].map((one) => one.slice(1));
  // Each object is where the table says.
  const [, table] = /xref\n0 \d+\n([^]*?)trailer/.exec(text);
  const places = [...table.matchAll(/(\d{10}) 00000 n/g)].map(([, place], at) => text.startsWith(`${at + 1} 0 obj`, Number(place)));
  return { sizes: [...text.matchAll(/\/MediaBox \[([^\]]*)\]/g)].map(([, box]) => box), words, pictures, whole: places.every(Boolean) };
}

test("the exact PDF has a picture of each slide in its size, with the words at their places", async () => {
  const deck = DECK.replace("Harbor   lights", "Żółte światła 🏮").replace("<style>", "<style>:root { --ink: #f3ead8 } h1 { color: var(--ink) } ")
    .replace("<h2>", '<!-- a -- b --><x:mark v-on:click="y"></x:mark><h2 @odd="x" v-on:click="y" x:y="z" onclick="parent.ran = true">');
  const { page, calls, shut } = await editor(deck);
  await page.click("[data-do=export]");
  await page.click("[data-do=pdf]");
  await expect.poll(async () => (await calls("download")).length + (await calls("say")).length, { timeout: 20_000 }).toBe(1);
  expect(await calls("say")).toEqual([]);
  const [[bytes, name]] = await calls("download");
  if (process.env.KEEP) writeFileSync(process.env.KEEP, Buffer.from(bytes, "base64"));
  const { sizes, words, pictures, whole } = read(Buffer.from(bytes, "base64"));
  expect([name, whole, sizes]).toEqual(["Harbor.pdf", true, ["0 0 960 540", "0 0 960 540"]]);
  expect(pictures.map(([width, height]) => [width, height])).toEqual([["3840", "2160"], ["3840", "2160"]]);
  expect(words[0].map(({ text }) => text).join(" ")).toBe("Żółte światła 🏮 What we learned in ten weeks & three storms");
  expect(words[1].map(({ text }) => text).slice(0, 4)).toEqual(["Findings", "Lamps", "failed", "twice"]);
  // The heading is above the line below it, and a line goes on to the right.
  expect(words[0][0].y).toBeGreaterThan(words[0][3].y);
  expect(words[0][4].x).toBeGreaterThan(words[0][3].x);
  expect(await page.evaluate(() => window.ran)).toBe(undefined);
  await expect(page.locator("[data-do=export]")).toHaveText("Export");
  await shut();
});

test("words that nobody sees on a slide aren't in the exact PDF", async () => {
  const deck = `<!doctype html><html><head><title>Unseen</title><style>
    section { width: 1280px; height: 720px; position: relative; background: #fff } p { position: absolute; font-size: 30px; margin: 0 }
    p:nth-child(1) { color: #222 !important }</style></head><body><section>
    <p style="top: 10px">plain</p>
    <p style="top: 60px; color: transparent; background: linear-gradient(90deg, red, blue); -webkit-background-clip: text">gradient</p>
    <p style="top: 110px; opacity: 0">opacity</p>
    <div style="opacity: 0.004"><p style="top: 160px">faint</p></div>
    <p style="top: 210px; color: #fff">paper</p>
    <p style="top: 260px; color: rgb(0 0 0 / 0)">alpha</p>
    <p style="top: 310px">covered</p><div style="position: absolute; top: 300px; width: 400px; height: 60px; background: linear-gradient(90deg, #333, #ddd)"></div>
    <p style="top: 380px; width: 200px; height: 2px; overflow: hidden"><span style="position: relative; top: 20px">cutoff</span></p>
    <p style="top: 430px; clip-path: inset(100%)">clipped</p>
    <p style="top: 480px; background: #222; color: #ddd">dark</p>
    <svg style="position: absolute; top: 540px; left: 0" width="400" height="60"><text x="0" y="40" font-size="30" fill="#080">drawn</text>
      <text x="200" y="40" font-size="30" fill="none">hollow</text></svg>
    </section></body></html>`;
  const { page, calls, shut } = await editor(deck);
  await page.click("[data-do=export]");
  await page.click("[data-do=pdf]");
  await expect.poll(async () => (await calls("download")).length + (await calls("say")).length, { timeout: 20_000 }).toBe(1);
  expect(await calls("say")).toEqual([]);
  const { words } = read(Buffer.from((await calls("download"))[0][0], "base64"));
  expect(words[0].map(({ text }) => text)).toEqual(["plain", "gradient", "dark", "drawn"]);
  await shut();
});

test("the menu of exports opens and closes with the keyboard", async () => {
  const { page, shut } = await editor();
  await page.focus("[data-do=export]");
  await page.keyboard.press("Enter");
  await expect(page.locator("[data-do=pdf]")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(page.locator("[data-do=print]")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.locator(".menu")).toBeHidden();
  await expect(page.locator("[data-do=export]")).toBeFocused();
  await shut();
});

test("a text with a list below it can't take the list away", async () => {
  const { page, inside, saved, shut } = await editor("<section><div>Loose text<ul><li>One</li></ul></div></section>");
  await inside.locator("div").dblclick({ position: { x: 5, y: 8 } });
  expect(await inside.locator("[contenteditable]").count()).toBe(0);
  expect(await page.isVisible(".bar [data-do=text]")).toBe(false);
  expect(await page.isVisible(".bar [data-do=comment]")).toBe(true);
  await inside.locator("li").dblclick();
  await page.keyboard.type("Two");
  await page.keyboard.press("Enter");
  expect(await saved()).toEqual(["<section><div>Loose text<ul><li>Two</li></ul></div></section>"]);
  await shut();
});

test("a broken file is never changed in more places than one", async () => {
  // The browser moves the text out of the table, and repeats the <b> in the second paragraph.
  let tried = 0;
  for (const text of ["<section><table>lost<tr><td>cell</table></section>", "<section><p><b>one<p>two</b></section>"]) {
    const { page, inside, saved, calls, shut } = await editor(text);
    for (const words of ["lost", "one", "two"].filter((one) => text.includes(one))) {
      const before = (await saved()).length;
      const said = (await calls("say")).length;
      // The text that was moved out of the table stands in the slide itself, at its top.
      if (words === "lost") await inside.locator("section").dblclick({ position: { x: 5, y: 8 } });
      else await inside.getByText(words, { exact: true }).first().dblclick();
      tried++;
      if (!(await inside.locator("[contenteditable]").count())) continue;
      await page.keyboard.type("new");
      await page.keyboard.press("Enter");
      const all = await saved();
      if (all.length === before) expect((await calls("say")).length).toBeGreaterThan(said);
      else expect(all.at(-1).replace("new", words)).toBe(before ? all[before - 1] : text);
      await page.click("[data-do=undo]:enabled", { timeout: 200 }).catch(() => {});
    }
    await shut();
  }
  expect(tried).toBe(3);
});

test("a part that the file makes editable itself is changed like any other", async () => {
  const text = '<section><p contenteditable>One</p><p style="-webkit-user-modify: read-write">Two</p></section>';
  const { page, inside, saved, shut } = await editor(text);
  for (const words of ["One", "Two"]) {
    await inside.getByText(words).click();
    await page.keyboard.type("lost");
    expect(await inside.getByText("lost").count()).toBe(0);
  }
  await inside.getByText("One").dblclick();
  await page.keyboard.type("New");
  await page.keyboard.press("Enter");
  expect(await saved()).toEqual([text.replace("One", "New")]);
  await shut();
});

test("a page that is drawn again while the mouse moves and clicks doesn't fail", async () => {
  // Each round types something that the broken file refuses, so the page is drawn anew under the mouse.
  const { page, inside, shut } = await editor("<section><p><b>one<p>two</b></section>");
  for (let round = 0; round < 15; round++) {
    const target = inside.getByText("two", { exact: true }).first();
    await target.dblclick();
    await page.keyboard.type("x");
    await page.keyboard.press(round % 2 ? "Enter" : "Escape");
    const box = await page.locator(".stage iframe").boundingBox();
    for (let step = 0; step < 6; step++) await page.mouse.move(box.x + 20 + step * 30, box.y + 20 + step * 9);
    await page.mouse.click(box.x + 30, box.y + 20);
    if (await page.isEnabled("[data-do=undo]")) await page.click("[data-do=undo]");
  }
  // Fails when anything was thrown.
  await shut();
});

test("a text that is opened while a new page loads is opened there", async () => {
  const { page, inside, calls, saved, shut } = await open("slides", "<section><h1>One</h1><p>Two</p></section>");
  const next = "<section><h2>New</h2><h1>One</h1><p>Two</p></section>";
  // Both in one step, so the page that goes is still there.
  await page.evaluate(async (next) => {
    const shown = editor.show(next);
    const text = document.querySelector(".stage iframe").contentDocument.querySelector("p");
    for (const kind of ["click", "click", "dblclick"]) text.dispatchEvent(new MouseEvent(kind, { bubbles: true }));
    await shown;
  }, next);
  await inside.locator("p[contenteditable]").waitFor();
  await page.keyboard.type("Three");
  await page.keyboard.press("Enter");
  expect(await saved()).toEqual([next.replace("Two", "Three")]);
  expect(await calls("say")).toEqual([]);
  await shut();
});

test("a text that isn't on the new page isn't opened, and nothing waits for it", async () => {
  const { page, inside, calls, shut } = await open("slides", "<section><h1>One</h1><p>Two</p></section>");
  await page.evaluate(async () => {
    const shown = editor.show("<section><h1>One</h1></section>");
    const text = document.querySelector(".stage iframe").contentDocument.querySelector("p");
    text.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await shown;
  });
  await page.evaluate(() => editor.show("<section><h1>Last</h1></section>"));
  await inside.getByText("Last").waitFor();
  expect(await inside.locator("[contenteditable]").count()).toBe(0);
  expect(await calls("say")).toEqual([]);
  await shut();
});

test("a slide isn't added or removed where the file is too broken for it", async () => {
  const { page, saved, calls, shut } = await editor("<section><h1>One</h1><textarea></section>");
  await page.click("[data-do=add]");
  expect(await saved()).toEqual([]);
  expect((await calls("say"))[0][0]).toContain("broken");
  expect(await page.textContent(".where")).toBe("1 of 1");
  await shut();
});

test("no address on the page or in the PDF says where the page is", async () => {
  const deck = `<section><h1>Hi</h1><a href="notes.md">near</a> <a href="#x">here</a> <a href="https://example.com/a">web</a>
    <svg width="60" height="20"><a><set attributeName="href" to="https://example.com/set" begin="0s"/>
    <animate attributeName="xlink:href" values="/b" dur="1s"/><text y="15">vector</text></a></svg></section>`;
  const { page, inside, calls, shut, browser } = await editor(deck);
  const addresses = (all) => all.map((one) => one.href.animVal ?? one.href);
  expect(new Set(await inside.locator("a").evaluateAll(addresses))).toEqual(new Set(["about:invalid", ""]));
  await inside.getByText("near").click({ modifiers: ["Control"] });
  expect(await calls("link")).toEqual([["notes.md"]]);
  await page.click("[data-do=export]");
  await page.click("[data-do=print]");
  const [[html]] = await calls("pdf");
  const paper = await browser.newPage();
  await paper.setContent(html);
  expect(await paper.locator("a[href]").evaluateAll((all) => all.map((one) => one.href))).toEqual(["https://example.com/a"]);
  await paper.close();
  await shut();
});

test("nothing in the file runs or loads, and nothing leads out of the page", () => misbehaving("slides"));

test("nothing runs or loads while the PDF is made either", async () => {
  const { page, calls, shut, browser } = await editor(DECK);
  const { bait, hits, file } = await lure();
  await page.evaluate((text) => editor.show(text), file);
  await page.click("[data-do=export]");
  await page.click("[data-do=print]");
  const [[html]] = await calls("pdf");
  // Printed as it is, without the frame that keeps scripts out.
  const paper = await browser.newPage();
  await paper.setContent(html);
  await paper.pdf();
  await paper.waitForTimeout(200);
  expect(await paper.evaluate(() => window.ran)).toBeUndefined();
  expect(hits).toEqual([]);
  await paper.close();
  await shut();
  bait.close();
});
