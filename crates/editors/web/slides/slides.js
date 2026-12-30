// Slides: an HTML file in which each <section> is a slide of 1280 by 720.

import { Paper } from "./paper.js";
import { pictures } from "./pdf.js";
import { Sheet } from "./sheet.js";

const [WIDTH, HEIGHT, SMALL] = [1280, 720, 168];
const SCALE = SMALL / WIDTH;

const SLIDE = `
  html { font-family: system-ui, sans-serif; }
  html, [data-paper-around] { display: block !important; margin: 0 !important; padding: 0 !important; width: auto !important;
    max-width: none !important; height: auto !important; min-height: 0 !important; transform: none !important; }
  [data-paper-slide] { width: ${WIDTH}px !important; height: ${HEIGHT}px !important; min-height: 0 !important;
    max-width: none !important; margin: 0 !important; box-sizing: border-box !important; overflow: hidden !important;
    position: relative; }
`;
const ONE = `${SLIDE} html { overflow: hidden !important; } [data-paper-slide]:not([data-paper-now]) { display: none !important; }`;
const ALL = `${SLIDE} html { overflow: hidden !important; } [data-paper-slide] { margin-bottom: ${10 / SCALE}px !important; }`;
const PAPER = `${SLIDE} @page { size: ${WIDTH}px ${HEIGHT}px; margin: 0; }
  * { print-color-adjust: exact !important; -webkit-print-color-adjust: exact !important; }
  [data-paper-slide] { break-after: page; break-inside: avoid; } [data-paper-slide]:last-of-type { break-after: auto; }`;

/** What is printed: a page of paper for each slide, without anything that loads or runs. */
export const forPrint = (source) => new Paper(source).safe(PAPER, { numbered: false, slides: true });

const NEW = `
<section>
  <h2>New slide</h2>
  <p>Double-click a text to change it.</p>
</section>`;

export function slides(root, port) {
  root.innerHTML = `
    <header>
      <button data-do="back" aria-label="Previous slide" title="Previous slide">‹</button>
      <span class="where" role="status"></span>
      <button data-do="on" aria-label="Next slide" title="Next slide">›</button>
      <button data-do="add">Add slide</button>
      <button data-do="remove">Remove slide</button>
      <button data-do="undo" disabled>Undo</button>
      <button data-do="redo" disabled>Redo</button>
      <span class="gap"></span>
      <button data-do="present">Present</button>
      <span class="export"><button data-do="export" aria-haspopup="menu" aria-expanded="false">Export</button>
        <span class="menu" role="menu" hidden>
          <button role="menuitem" data-do="pdf">PDF, exact pages<small>The text is a picture. It can be searched and copied.</small></button>
          <button role="menuitem" data-do="print">Print…<small>Real text. Choose the paper in the next window.</small></button>
        </span></span>
    </header>
    <main>
      <nav aria-label="Slides"><div class="all"><iframe tabindex="-1" aria-hidden="true"></iframe><ol></ol></div></nav>
      <div class="stage"><iframe title="Slide"></iframe><p class="none" hidden></p><div class="bar" hidden></div></div>
    </main>`;
  const find = (what) => root.querySelector(what);
  const [stage, frame, strip, list] = [find(".stage"), find(".stage iframe"), find("nav iframe"), find("ol")];
  const button = (what) => find(`[data-do=${what}]`);
  strip.setAttribute("sandbox", "allow-same-origin");
  let now = 0;
  let source = "";
  const before = [];
  /** What was taken back, to be done again. */
  const after = [];

  const sheet = new Sheet(frame, find(".bar"), {
    save: (next, from) => change(next, from),
    comment: port.comment,
    link: port.link,
    say: port.say,
    arrived: (text) => arrive(text),
    typing: port.typing,
    drawn: () => {
      turn();
      sheet.page.addEventListener("keydown", key);
    },
  }, ONE);
  // The stage needs to know which sections are slides.
  sheet.how = { slides: true };

  function change(next, from = source) {
    before.push(from);
    after.length = 0;
    draw(next);
    port.save(next, from);
  }

  function draw(next) {
    source = next;
    const paper = new Paper(source);
    const all = paper.slides();
    now = Math.max(0, Math.min(now, all.length - 1));
    find(".none").hidden = all.length > 0;
    find(".none").textContent = "There is no slide yet. Each <section> in the file is one.";
    frame.hidden = all.length === 0;
    strip.style.cssText = `width:${WIDTH}px;height:${all.length * (HEIGHT + 10 / SCALE)}px;transform:scale(${SCALE})`;
    strip.srcdoc = paper.safe(ALL, { numbered: false, slides: true });
    list.replaceChildren(
      ...all.map(({ title }, at) => {
        const [row, one] = [document.createElement("li"), document.createElement("button")];
        one.setAttribute("aria-label", `${at + 1}. ${title || "Slide"}`);
        one.title = title;
        one.dataset.number = at + 1;
        one.onclick = () => go(at);
        row.append(one);
        return row;
      }),
    );
    button("undo").disabled = before.length === 0;
    button("redo").disabled = after.length === 0;
    button("remove").disabled = button("present").disabled = button("export").disabled = all.length === 0;
    turn();
    return sheet.show(source);
  }

  /** Shows the slide `now` on the stage, and marks it in the strip. */
  function turn() {
    const count = list.children.length;
    find(".where").textContent = count ? `${now + 1} of ${count}` : "";
    frame.dataset.where = `a text on slide ${now + 1}`;
    button("back").disabled = now === 0;
    button("on").disabled = now >= count - 1;
    [...list.children].forEach((row, at) => row.firstChild.toggleAttribute("aria-current", at === now));
    sheet.page?.querySelectorAll("[data-paper-slide]").forEach((one, at) => one.toggleAttribute("data-paper-now", at === now));
    fit();
  }

  function go(to) {
    if (to < 0 || to >= list.children.length) return;
    if (sheet.editing) sheet.finish();
    sheet.unpick();
    now = to;
    turn();
    list.children[now].scrollIntoView({ block: "nearest" });
  }

  function fit() {
    const space = root.classList.contains("presents") ? 0 : 48;
    const [width, height] = [stage.clientWidth - space, stage.clientHeight - space];
    const scale = Math.max(0.05, Math.min(width / WIDTH, height / HEIGHT));
    const [left, top] = [(stage.clientWidth - WIDTH * scale) / 2, (stage.clientHeight - HEIGHT * scale) / 2];
    frame.style.cssText = `width:${WIDTH}px;height:${HEIGHT}px;transform:translate(${left}px,${top}px) scale(${scale})`;
  }

  function present(on) {
    if (on === root.classList.contains("presents")) return;
    sheet.unpick();
    root.classList.toggle("presents", on);
    fit();
    port.present(on);
    // The keys are for the slides then, and not for the button.
    if (on) frame.focus();
  }
  // A browser of the user's own ends it by itself, and says only this.
  document.addEventListener("fullscreenchange", () => document.fullscreenElement || present(false));

  function key(event) {
    if (event.target.closest?.("textarea, input, [contenteditable]")) return;
    const step = { ArrowRight: 1, ArrowDown: 1, PageDown: 1, " ": 1, ArrowLeft: -1, ArrowUp: -1, PageUp: -1 }[event.key];
    const presents = root.classList.contains("presents");
    if (event.key === " " && !presents) return;
    if (step) {
      event.preventDefault();
      go(now + step);
    } else if (event.key === "Escape" && presents) present(false);
    else if (["z", "y"].includes(event.key.toLowerCase()) && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      const redo = event.shiftKey || event.key.toLowerCase() === "y";
      travel(...(redo ? [after, before] : [before, after]));
    }
  }

  /** Goes to the newest version of `from`, and leaves the one that is here in `to`. */
  function travel(from, to) {
    const next = from.pop();
    if (next === undefined) return;
    const here = source;
    to.push(here);
    draw(next);
    port.save(next, here);
  }

  /** Where the slide `now` is in the source. */
  const place = () => {
    const paper = new Paper(source);
    return paper.nodes[paper.slides()[now].number].sourceCodeLocation;
  };

  /** Changes the file to `next`, which should have `count` slides. In a broken file it can come out otherwise. */
  function changeSlides(next, count, open) {
    if (new Paper(next).slides().length !== count) {
      return port.say("The file's HTML is broken around this slide, so changing it here would change more. Ask the agent.");
    }
    now = open;
    change(next);
  }
  button("add").onclick = () => {
    const count = list.children.length;
    const body = source.search(/<\/body\s*>/i);
    const at = count ? place().endOffset : body < 0 ? source.length : body;
    changeSlides(source.slice(0, at) + NEW + source.slice(at), count + 1, count ? now + 1 : 0);
  };
  button("remove").onclick = () => {
    const { startOffset, endOffset } = place();
    const start = source.slice(0, startOffset).trimEnd().length;
    changeSlides(source.slice(0, start) + source.slice(endOffset), list.children.length - 1, now);
  };
  button("undo").onclick = () => travel(before, after);
  button("redo").onclick = () => travel(after, before);
  button("back").onclick = () => go(now - 1);
  button("on").onclick = () => go(now + 1);
  button("present").onclick = () => present(true);
  const menu = find(".menu");
  function opens(on) {
    menu.hidden = !on;
    button("export").setAttribute("aria-expanded", on);
    if (on) menu.querySelector("button").focus();
  }
  button("export").onclick = () => opens(menu.hidden);
  menu.addEventListener("focusout", (event) => {
    if (!find(".export").contains(event.relatedTarget)) opens(false);
  });
  find(".export").addEventListener("keydown", (event) => {
    const items = [...menu.querySelectorAll("button")];
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (menu.hidden || (!step && event.key !== "Escape")) return;
    event.preventDefault();
    event.stopPropagation();
    if (step) return items[(items.indexOf(document.activeElement) + step + items.length) % items.length].focus();
    opens(false);
    button("export").focus();
  });
  /** Runs one of the ways out, one at a time. */
  const exports = (way) => async () => {
    opens(false);
    button("export").disabled = true;
    button("export").textContent = "Exporting…";
    try {
      await way();
    } catch (problem) {
      port.say(`The slides weren't exported: ${problem.message}`);
    } finally {
      button("export").disabled = false;
      button("export").textContent = "Export";
    }
  };
  button("print").onclick = exports(async () => port.say(await port.pdf(forPrint(source), [WIDTH, HEIGHT])));
  button("pdf").onclick = exports(async () => {
    const paper = new Paper(source);
    const title = paper.nodes.find((node) => node.tagName === "title")?.childNodes[0]?.value ?? "";
    const show = (doc, at) =>
      doc.querySelectorAll("[data-paper-slide]").forEach((one, there) => one.toggleAttribute("data-paper-now", there === at));
    const file = await pictures(paper.safe(ONE, { numbered: false, slides: true }), paper.slides().length, show, [WIDTH, HEIGHT]);
    port.download(file, `${title.replace(/[^\p{L}\p{N} _-]+/gu, " ").trim().slice(0, 60) || "Slides"}.pdf`);
  });
  addEventListener("keydown", key);
  new ResizeObserver(fit).observe(stage);

  function arrive(text) {
    if (sheet.editing) return sheet.show(text);
    if (text === source && sheet.paper && !sheet.stale) return;
    // Going back past somebody else's change would take it away.
    if (text !== source) before.length = after.length = 0;
    return draw(text);
  }

  return {
    /** The file as it is now, from the user, an agent or anyone else. */
    show: arrive,
    /** What is typed and not saved yet is saved now. */
    finish: () => sheet.close(),
    begin: (fresh) => sheet.begin(fresh),
  };
}
