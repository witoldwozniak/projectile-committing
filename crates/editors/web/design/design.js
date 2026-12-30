// Design: one HTML page that an agent draws, at the width of a phone, a tablet or a desktop. The user comments on it and
// changes its texts. It isn't dragged around.

import { Sheet } from "../slides/sheet.js";

const WIDTHS = { Phone: 390, Tablet: 820, Desktop: 1280 };

export function design(root, port) {
  root.innerHTML = `
    <header>
      <span class="widths" role="group" aria-label="Width"></span>
      <button data-do="undo" disabled>Undo</button>
      <button data-do="redo" disabled>Redo</button>
      <span class="gap"></span>
      <span class="where" role="status"></span>
    </header>
    <div class="stage"><iframe title="Design"></iframe><div class="bar" hidden></div></div>`;
  const find = (what) => root.querySelector(what);
  const [stage, frame, undo, redo] = [".stage", "iframe", "[data-do=undo]", "[data-do=redo]"].map(find);
  let width = port.kept?.width ?? WIDTHS.Desktop;
  let source = "";
  const before = [];
  /** What was taken back, to be done again. */
  const after = [];

  const sheet = new Sheet(frame, find(".bar"), {
    save: (next, from) => {
      before.push(from);
      after.length = 0;
      show(next);
      port.save(next, from);
    },
    comment: (comment) => port.comment({ ...comment, about: `${comment.about} (${width} wide)` }),
    link: port.link,
    say: port.say,
    arrived: (text) => arrive(text),
    typing: port.typing,
    drawn: () => {
      fit();
      sheet.page.addEventListener("keydown", key);
    },
  }, "");

  find(".widths").append(
    ...Object.entries(WIDTHS).map(([name, wide]) => {
      const one = document.createElement("button");
      one.textContent = name;
      one.dataset.width = wide;
      one.onclick = () => {
        width = wide;
        port.keep({ width });
        fit();
      };
      return one;
    }),
  );

  function show(text) {
    source = text;
    undo.disabled = before.length === 0;
    redo.disabled = after.length === 0;
    return sheet.show(source);
  }

  /** The page is laid out at its own width, and gets smaller when the display is narrower than that. */
  function fit() {
    const scale = Math.min(1, stage.clientWidth / width);
    const left = Math.max(0, (stage.clientWidth - width * scale) / 2);
    frame.style.cssText = `width:${width}px;height:${stage.clientHeight / scale}px;transform:translateX(${left}px) scale(${scale})`;
    find(".where").textContent = `${width} wide${scale < 1 ? `, shown at ${Math.round(scale * 100)}%` : ""}`;
    find(".widths").childNodes.forEach((one) => one.setAttribute("aria-pressed", Number(one.dataset.width) === width));
    sheet.moved();
  }

  /** Goes to the newest version of `from`, and leaves the one that is here in `to`. */
  function travel(from, to) {
    const next = from.pop();
    if (next === undefined) return;
    const here = source;
    to.push(here);
    show(next);
    port.save(next, here);
  }
  undo.onclick = () => travel(before, after);
  redo.onclick = () => travel(after, before);
  function key(event) {
    if (event.target.closest?.("textarea, input, [contenteditable]")) return;
    if (!["z", "y"].includes(event.key.toLowerCase()) || !(event.ctrlKey || event.metaKey)) return;
    event.preventDefault();
    const redo = event.shiftKey || event.key.toLowerCase() === "y";
    travel(...(redo ? [after, before] : [before, after]));
  }
  addEventListener("keydown", key);
  new ResizeObserver(fit).observe(stage);

  function arrive(text) {
    if (sheet.editing) return sheet.show(text);
    if (text === source && sheet.paper && !sheet.stale) return;
    // Going back past somebody else's change would take it away.
    if (text !== source) before.length = after.length = 0;
    return show(text);
  }

  return {
    /** The file as it is now, from the user, an agent or anyone else. */
    show: arrive,
    finish: () => sheet.close(),
    begin: (fresh) => sheet.begin(fresh),
  };
}
