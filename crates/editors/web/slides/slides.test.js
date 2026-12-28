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

test("Escape forgets what was typed", async () => {
  const { page, inside, saved, shut } = await editor();
  await inside.locator("h1").dblclick();
  await page.keyboard.type("Oops");
  await page.keyboard.press("Escape");
  await inside.locator("h1", { hasText: "Harbor" }).waitFor({ timeout: 2000 });
  expect(await saved()).toEqual([]);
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
  await page.keyboard.type("Oops");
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

test("presenting goes through the slides with the arrow keys", async () => {
  const { page, inside, shut } = await editor();
  await page.click("[data-do=present]");
  expect(await page.isVisible("header")).toBe(false);
  await page.keyboard.press("ArrowRight");
  await inside.locator("h2").waitFor({ state: "visible" });
  await page.keyboard.press("Escape");
  expect(await page.isVisible("header")).toBe(true);
  await shut();
});

test("the PDF has a page for each slide", async () => {
  const { page, calls, shut, browser } = await editor();
  await page.click("[data-do=pdf]");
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

test("nothing in the file runs or loads, and nothing leads out of the page", () => misbehaving("slides"));

test("nothing runs or loads while the PDF is made either", async () => {
  const { page, calls, shut, browser } = await editor(DECK);
  const { bait, hits, file } = await lure();
  await page.evaluate((text) => editor.show(text), file);
  await page.click("[data-do=pdf]");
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
