import { setTimeout as sleep } from "node:timers/promises";
import { isDeepStrictEqual } from "node:util";

import { expect, test } from "@playwright/test";

import { open, stop } from "../slides/stage.js";
import { project, viewOf } from "./builds.js";
import example from "./example.json" with { type: "json" };

test.afterAll(stop);

const DOT = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/** Answers as in the example, which the test of `src/builds.rs` compares with the real thing. */
function baku({ slow = false, wait = 0 } = {}) {
  let at = 0;
  const pictures = [];
  const answer = async (what) => {
    const state = example.states[at];
    const stamp = String(at + 1);
    if (what.ask === "picture") {
      pictures.push(what);
      await sleep(wait);
      return { picture: DOT, slow, stamp };
    }
    if (what.ask === "open") return state.answers[0].answer;
    if (!isDeepStrictEqual(what, state.change)) throw new Error(`not in the example: ${JSON.stringify(what)}`);
    return example.states[++at].answers[0].answer;
  };
  return { answer, pictures, fall: () => at++, back: () => example.states[--at].answers[0].answer, get at() { return at; } };
}

const quiet = (page) => page.waitForFunction(() => !document.querySelector("[aria-busy]"));

test("turning the model asks for a picture from there, one at a time", async () => {
  const program = baku({ wait: 60 });
  const { page, calls, shut } = await open("builds", undefined, { answer: program.answer });
  const first = program.pictures[0].view;
  await page.mouse.move(300, 300);
  await page.mouse.down();
  await page.mouse.move(400, 300, { steps: 20 });
  expect(await page.getAttribute("svg path", "d")).toContain("M");
  await page.mouse.up();
  await page.waitForTimeout(250);
  await quiet(page);
  const last = program.pictures.at(-1).view;
  // A hundred points are 40 degrees, as far from the middle as before.
  const angle = ({ location, target }) => Math.atan2(location[1] - target[1], location[0] - target[0]) * (180 / Math.PI);
  expect(angle(first) - angle(last)).toBeCloseTo(40, 3);
  expect(program.pictures.length).toBeLessThan(12);
  await page.click("text=Top");
  await quiet(page);
  const top = program.pictures.at(-1).view;
  [top.location[0], top.location[1], top.up[0], top.up[1] - 1].forEach((one) => expect(one).toBeCloseTo(0, 6));
  await page.waitForTimeout(550);
  expect((await calls("keep")).at(-1)[0].eye.up).toBe(90);
  await shut();
});

test("an object is picked in the picture, renamed and moved at once", async () => {
  const program = baku();
  const { page, calls, shut } = await open("builds", undefined, { answer: program.answer });
  await page.locator(".stage").click();
  expect(await page.inputValue("[name=name]")).toBe("Cube");
  await page.fill("[name=name]", "Plinth");
  await page.keyboard.press("Enter");
  await page.fill("[data-of=location] input:nth-of-type(3)", "3.5");
  await page.keyboard.press("Enter");
  await page.evaluate(() => editor.finish());
  expect(await calls("say")).toEqual([]);
  expect(program.at).toBe(2);
  expect(await page.locator("li [aria-current]").textContent()).toBe("Plinth");
  await page.fill("[name=comment]", "Rounder edges");
  await page.click("[data-do=comment]");
  const [[comment]] = await calls("comment");
  expect(comment).toEqual({ lines: undefined, about: 'Object "Plinth", seen from 310° around and 25° up', text: "Rounder edges" });
  await shut();
});

test("a name that is changed back while the first change is on its way is changed back", async () => {
  const program = baku();
  const names = [];
  const answer = async (what) => {
    if (what.ask !== "change") return program.answer(what);
    names.push([what.change.object, what.change.name]);
    await sleep(200);
    return names.length === 1 ? program.answer(what) : program.back();
  };
  const { page, calls, shut } = await open("builds", undefined, { answer });
  await page.locator(".stage").click();
  for (const name of ["Plinth", "Cube"]) {
    await page.fill("[name=name]", name);
    await page.keyboard.press("Enter");
  }
  // The same once more is no change.
  await page.fill("[name=name]", "Cube ");
  await page.keyboard.press("Enter");
  await page.evaluate(() => editor.finish());
  expect(names).toEqual([["Cube", "Plinth"], ["Plinth", "Cube"]]);
  expect(await calls("say")).toEqual([]);
  expect(await page.inputValue("[name=name]")).toBe("Cube");
  await shut();
});

test("a refused value doesn't take the place of what is typed meanwhile", async () => {
  const program = baku();
  const answer = async (what) => {
    if (what.ask !== "change") return program.answer(what);
    await sleep(300);
    throw new Error("Baku says no.");
  };
  const { page, calls, shut } = await open("builds", undefined, { answer });
  await page.locator(".stage").click();
  const [name, height] = [page.locator("[name=name]"), page.locator("[data-of=location] input").nth(2)];
  await name.fill("Plinth");
  await height.fill("3.5");
  await name.fill("Pedestal");
  await expect.poll(async () => (await calls("say")).length).toBe(2);
  await page.waitForTimeout(100);
  expect([await name.inputValue(), await height.inputValue()]).toEqual(["Pedestal", "3.5"]);
  await shut();
});

test("a change is taken back, by the button and by the keys, but not from a field", async () => {
  const program = baku();
  const asked = [];
  const answer = async (what) => {
    asked.push(what.ask);
    if (what.ask !== "undo") return program.answer(what);
    expect(what.stamp).toBe(String(program.at + 1));
    return program.back();
  };
  const { page, calls, shut } = await open("builds", undefined, { answer });
  const button = page.locator("[data-do=undo]");
  await page.locator(".stage").click();
  await expect(button).toBeDisabled();
  await page.keyboard.press("Control+z");
  for (const how of [() => button.click(), () => page.locator(".stage").press("Control+z")]) {
    await page.fill("[name=name]", "Plinth");
    await page.keyboard.press("Enter");
    await page.locator("li [aria-current]", { hasText: "Plinth" }).waitFor();
    await page.click("[name=comment]");
    await page.keyboard.type("x");
    await page.keyboard.press("Control+z");
    expect(await page.inputValue("[name=comment]")).toBe("");
    expect(asked).not.toContain("undo");
    await how();
    await page.locator("li [aria-current]", { hasText: "Cube" }).waitFor();
    await expect(button).toBeDisabled();
    asked.length = 0;
  }
  expect(await calls("say")).toEqual([]);
  await shut();
});

test("a comment on an object that an agent takes away meanwhile is still about it", async () => {
  const program = baku();
  let gone = false;
  const answer = async (what) => {
    const all = await program.answer(what);
    return gone && all.objects ? { ...all, objects: all.objects.filter(({ name }) => name !== "Cube") } : all;
  };
  const { page, calls, shut } = await open("builds", undefined, { answer });
  await page.locator(".stage").click();
  await page.click("[name=comment]");
  await page.keyboard.type("Rounder");
  gone = true;
  await page.evaluate(() => editor.changed());
  await page.keyboard.type(" edges");
  await page.evaluate(() => editor.finish());
  const about = 'Object "Cube", seen from 310° around and 25° up';
  expect(await calls("comment")).toEqual([[{ lines: undefined, about, text: "Rounder edges" }]]);
  await shut();
});

test("a change of an agent is shown", async () => {
  const program = baku({ slow: true });
  const { page, shut } = await open("builds", undefined, { answer: program.answer });
  expect(await page.textContent(".where")).toContain("without a graphics card");
  program.fall();
  await page.evaluate(() => editor.changed());
  expect(await page.locator("li").allTextContents()).toEqual(["Plinth", "Sun"]);
  await shut();
});

test("what Baku can't do is said", async () => {
  const answer = () => {
    throw new Error("3D Builds need Baku, which isn't installed.");
  };
  const { calls, shut } = await open("builds", undefined, { answer });
  expect(await calls("say")).toEqual([["3D Builds need Baku, which isn't installed."]]);
  await shut();
});

test("the frame around an object is where the picture has it", () => {
  const target = [1, 2, 3];
  for (const [around, up] of [[0, 0], [-90, 90], [37, -20], [200, 89]]) {
    const view = viewOf({ around, up, far: 10, target });
    const [x, y, deep] = project(view, target, 640, 480);
    [[x, 320], [y, 240], [deep, 10]].forEach(([is, wanted]) => expect(is).toBeCloseTo(wanted, 6));
    // What is seen from top to bottom is as high as the angle says.
    const high = 10 * Math.tan((view.fov_v / 2) * (Math.PI / 180));
    const edge = project(view, target.map((one, axis) => one + view.up[axis] * high), 640, 480);
    expect(edge[1]).toBeCloseTo(0, 6);
  }
});

test("a change that is refused stays in its fields", async () => {
  const program = baku();
  const answer = (what) => {
    if (what.ask === "change") throw new Error("a.blend can only be read.");
    return program.answer(what);
  };
  const { page, calls, shut } = await open("builds", undefined, { answer });
  await page.locator("li button").first().click();
  await page.fill("[data-of=location] input:nth-of-type(3)", "3.5");
  await page.keyboard.press("Enter");
  await page.evaluate(() => editor.finish());
  expect(await calls("say")).toEqual([["a.blend can only be read."]]);
  expect(await page.inputValue("[data-of=location] input:nth-of-type(3)")).toBe("3.5");
  await shut();
});

test("changes don't wait for pictures", async () => {
  const program = baku({ wait: 400 });
  const { page, shut } = await open("builds", undefined, { answer: program.answer });
  await quiet(page);
  await page.locator("li button").first().click();
  const before = program.pictures.length;
  await page.fill("[name=name]", "Plinth");
  await page.keyboard.press("Enter");
  await page.fill("[data-of=location] input:nth-of-type(3)", "3.5");
  await page.keyboard.press("Enter");
  await page.evaluate(() => editor.finish());
  expect([program.at, program.pictures.length - before]).toEqual([2, 1]);
  await shut();
});

test("in a narrow display every button is there", async () => {
  const { page, shut } = await open("builds", undefined, { answer: baku({ slow: true }).answer, size: { width: 440, height: 700 } });
  for (const button of await page.locator("header button:visible").all()) {
    const { x, width } = await button.boundingBox();
    expect(x >= 0 && x + width <= 440).toBe(true);
  }
  await shut();
});
