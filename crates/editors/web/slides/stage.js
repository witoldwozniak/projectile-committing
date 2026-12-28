// A stand-in for the window around an editor, for the tests of Slides, Design, Data and 3D Builds. It writes down what the
// editor asks for, and answers with what the test gives it.

import { readFileSync } from "node:fs";
import { chromium } from "@playwright/test";
import { build } from "esbuild";

const web = new URL("..", import.meta.url).pathname;
const COLORS = `:root { --side: #121214; --chat: #1a1a1e; --selected: #2c2c30; --raised: #222327; --line: #28282d;
  --text: #dfe0e3; --muted: #94979f; --accent: #5865a8; --link: #5aa7f0; --done: #4fb477 }
  html, body { height: 100%; margin: 0; background: var(--chat); color: var(--text); font: 14px/20px Inter, system-ui, sans-serif }
  button, select, input, textarea { font: inherit; color: inherit; background: var(--raised); border: 0; border-radius: 4px;
  padding: 4px 10px; height: 28px; box-sizing: border-box; white-space: nowrap } textarea { height: auto; white-space: pre-wrap }`;

let running;
export const browser = () => (running ??= chromium.launch({ executablePath: process.env.CHROMIUM }));
export async function stop() {
  await (await running)?.close();
  running = undefined;
}

const built = new Map();
async function script(name) {
  if (!built.has(name)) {
    const made = await build({
      entryPoints: [`${web}/${name}/${name}.js`],
      bundle: true,
      format: "esm",
      write: false,
    });
    built.set(name, made.outputFiles[0].text);
  }
  return built.get(name);
}

/**
 * Opens the editor `name`. One that works on text gets `text`, and the others ask `answer(what)`, which may throw.
 * `calls(name)` are the arguments of each call of the port, and `saved()` the texts.
 */
export async function open(name, text, { answer, kept, size = { width: 1000, height: 640 } } = {}) {
  const chrome = await browser();
  const page = await chrome.newPage({ viewport: size });
  page.setDefaultTimeout(3000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  if (answer) {
    await page.exposeFunction("answers", async (what) => {
      try {
        return { ok: await answer(what) };
      } catch (problem) {
        return { error: problem.message };
      }
    });
  }
  const styles = ["slides", name].map((one) => readFileSync(`${web}/${one}/${one}.css`, "utf8")).join("\n");
  await page.setContent(`<!doctype html><style>${COLORS}${styles}</style><div id="root" class="${name}"></div>`);
  const module = await script(name);
  await page.evaluate(
    async ({ module, name, text, kept }) => {
      const editors = await import(URL.createObjectURL(new Blob([module], { type: "text/javascript" })));
      window.calls = [];
      const log = (what) => (...all) => void window.calls.push([what, structuredClone(all)]);
      const port = Object.fromEntries(["save", "link", "say", "keep", "typing", "present"].map((what) => [what, log(what)]));
      // A test can have the window refuse comments.
      window.takes = true;
      port.comment = async (...all) => (log("comment")(...all), window.takes);
      port.download = async (file, name) => {
        const bytes = new Uint8Array(await file.arrayBuffer());
        log("download")(btoa(Array.from(bytes, (one) => String.fromCharCode(one)).join("")), name);
      };
      port.kept = kept;
      port.pdf = async (...all) => (log("pdf")(...all), "Exported");
      port.ask = async (what) => {
        const answer = await window.answers(what);
        if (answer.error) throw new Error(answer.error);
        return answer.ok;
      };
      window.editor = editors[name](document.getElementById("root"), port);
      await (text === undefined ? window.editor.ready : window.editor.show(text));
    },
    { module, name, text, kept },
  );
  const calls = (what) =>
    page.evaluate((what) => window.calls.filter(([one]) => one === what).map(([, all]) => all), what);
  return {
    browser: chrome,
    page,
    inside: page.frameLocator(".stage iframe"),
    calls,
    saved: async () => (await calls("save")).map(([text]) => text),
    async shut() {
      await page.close();
      if (errors.length) throw new Error(`the page failed: ${errors.join("; ")}`);
    },
  };
}
