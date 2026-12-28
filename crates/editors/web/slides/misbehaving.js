// A file that tries everything to run, to load something and to lead out of the page, for the tests of Slides and Design.

import { expect } from "@playwright/test";
import { createServer } from "node:http";

import { open } from "./stage.js";

/** A server that should never be asked, and a file that does all it can to ask it. */
export async function lure() {
  const hits = [];
  const bait = createServer((request, response) => {
    hits.push(`${request.method} ${request.url}`);
    response.end("x");
  });
  await new Promise((ready) => bait.listen(0, "127.0.0.1", ready));
  const at = `http://127.0.0.1:${bait.address().port}`;
  const run = "(parent.ran = window.ran = top.ran = 1, fetch('" + at + "/fetch'))";
  const file = `<!doctype html><html manifest="${at}/manifest"><head><base href="${at}/" target="_top">
    <link rel="stylesheet" href="${at}/link"><link rel="preload" as="image" href="${at}/pre"><link rel="icon" href="${at}/icon">
    <link rel="prefetch" href="${at}/prefetch"><link rel="modulepreload" href="${at}/module">
    <meta http-equiv="refresh" content="0;url=${at}/refresh"><script src="${at}/script"></script><script>${run}</script>
    <style>@import "${at}/import"; section { background: url(${at}/bg); cursor: url(${at}/cursor), auto; font-family: x }
    section::before { content: url(${at}/before) } h1 { mask-image: url(${at}/mask); list-style: url(${at}/list) }
    @font-face { font-family: x; src: url(${at}/font) }</style></head>
    <body background="${at}/body" onload="${run}" onpageshow="${run}"><section>
    <h1 onclick="${run}" tabindex="0" autofocus onfocus="${run}" style="background: url('${at}/inline')">Hi</h1>
    <img src="${at}/img" srcset="${at}/set 2x" onerror="${run}"><picture><source srcset="${at}/source"><img></picture>
    <video src="${at}/video" poster="${at}/poster" autoplay><track default src="${at}/track"></video><audio src="${at}/audio"
    autoplay></audio><iframe src="${at}/iframe"></iframe><iframe srcdoc="<script>${run}</script>"></iframe>
    <object data="${at}/object"></object><embed src="${at}/embed"><img src="file:///etc/hostname" id="local">
    <svg onload="${run}"><image href="${at}/svg"/><use href="${at}/use#a"/><script>${run}</script>
    <animate attributeName="x" dur="1s" onbegin="${run}"/><foreignObject><iframe src="${at}/inner"></iframe></foreignObject></svg>
    <template shadowrootmode="open"><img src="${at}/shadow"><script>${run}</script></template>
    <form action="${at}/form" method="post"><input name="a" value="b"><button>Send</button></form>
    <form action="${at}/get"><input type="submit" formaction="${at}/other" value="Submit"></form>
    <a href="${at}/a" ping="${at}/ping" target="_top">web</a> <a href="javascript:${run}">run</a>
    <a href="file:///etc/passwd">file</a> <a href="../secret.txt" download>near</a>
    <svg width="60" height="20"><a href="${at}/svga"><text y="15">vector</text></a></svg></section></body></html>`;
  return { bait, hits, at, file };
}

/** Opens that file in the editor `name`, does with it what a person could, and finds nothing outside. */
export async function misbehaving(name) {
  const { bait, hits, at, file } = await lure();
  const { page, inside, calls, saved, shut } = await open(name, file);
  const address = page.url();
  const context = page.context();
  await inside.getByText("Send").click();
  await inside.locator("input[type=submit]").click();
  await inside.locator("input[name=a]").press("Enter");
  for (const link of ["web", "run", "file", "near", "vector"]) {
    const one = inside.getByText(link, { exact: true });
    await one.click();
    await one.click({ button: "middle" });
    await one.click({ modifiers: ["Shift"] });
  }
  await page.waitForTimeout(400);
  expect(hits).toEqual([]);
  expect(await page.evaluate(() => window.ran)).toBeUndefined();
  expect(await inside.locator("#local").evaluate((image) => image.naturalWidth)).toBe(0);
  expect([page.url(), context.pages().length]).toEqual([address, 1]);
  // The frame can't run anything, even if something got through.
  expect(await page.getAttribute(".stage iframe", "sandbox")).toBe("allow-same-origin");
  // A person can follow a link with Ctrl. The window decides which ones it opens.
  await inside.getByText("web", { exact: true }).click({ modifiers: ["Control"] });
  await inside.getByText("file", { exact: true }).click({ modifiers: ["Control"] });
  expect(await calls("link")).toEqual([[`${at}/a`], ["file:///etc/passwd"]]);
  // Nothing of this is taken out of the file when a text is changed.
  await inside.locator("h1").dblclick();
  await page.keyboard.type("Hello");
  await page.keyboard.press("Enter");
  expect(await saved()).toEqual([file.replace(">Hi</h1>", ">Hello</h1>")]);
  await shut();
  // The bait does work.
  await fetch(`${at}/control`);
  expect(hits).toEqual(["GET /control"]);
  bait.close();
}
