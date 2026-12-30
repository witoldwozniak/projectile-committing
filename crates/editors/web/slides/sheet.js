// The page of a paper in a frame, where a person picks something, changes its text or comments on it. Slides and Design
// share it. What they do around it is their own.

import { handOver } from "./comment.js";
import { Paper, Refused, shownAt } from "./paper.js";

const MARKS = `
  [data-paper-hover] { outline: 2px solid #5aa7f099 !important; outline-offset: 2px !important; }
  [data-paper-picked] { outline: 2px solid #5aa7f0 !important; outline-offset: 2px !important; }
  [contenteditable] { outline: 2px solid #4fb477 !important; outline-offset: 2px !important; cursor: text !important; }
  * { cursor: default; }
  /* CSS can make a page editable too. */
  :not([contenteditable], [contenteditable] *) { -webkit-user-modify: read-only !important; }
`;

const MODIFY = "-webkit-user-modify";

export class Sheet {
  /**
   * `on.save(source)` keeps a change, `on.comment({ lines, about, text })` passes one on, `on.link(address)` is a click
   * with Ctrl on a link, and `on.say(words)` tells the person something. `on.drawn()` comes after each new page.
   * `on.arrived(source)` gets what `show` was given while someone typed, when that led to no change.
   */
  constructor(frame, bar, on, style) {
    Object.assign(this, { frame, bar, on, style });
    // Without `allow-scripts` nothing in the file runs, and `allow-same-origin` lets this page listen and draw in it.
    frame.setAttribute("sandbox", "allow-same-origin");
    this.how = {};
    this.picked = undefined;
    this.editing = undefined;
    this.waiting = undefined;
    this.#buildBar();
  }

  get page() {
    return this.frame.contentDocument;
  }

  /** Shows `source`. While a text is being changed, it waits until that is done. */
  async show(source) {
    if (this.editing) {
      this.waiting = source;
      return;
    }
    if (this.paper?.source === source && !this.stale) return;
    const [left, top] = [this.frame.contentWindow?.scrollX ?? 0, this.frame.contentWindow?.scrollY ?? 0];
    if (this.picked) this.again = this.#known(this.picked);
    this.#letGo();
    // Nothing is picked until the new page is there. Only what somebody types stays.
    if (!this.#comments) this.bar.hidden = true;
    const paper = new Paper(source);
    const turn = (this.turn = (this.turn ?? 0) + 1);
    const loaded = new Promise((done) => this.frame.addEventListener("load", done, { once: true }));
    this.frame.srcdoc = paper.safe(this.style + MARKS, this.how);
    this.loads = true;
    await loaded;
    if (turn !== this.turn) return;
    this.loads = false;
    // Picked on the page that was still there.
    if (this.picked) this.again = this.#known(this.picked);
    this.#letGo();
    this.paper = paper;
    this.stale = false;
    paper.bind(this.page);
    this.#listen();
    this.on.drawn?.();
    this.frame.contentWindow.scrollTo(left, top);
    this.#pickAgain();
    if (this.opens && this.picked) this.#editPicked();
    this.opens = false;
  }

  /** How to find `shown` on the page that comes after this one. */
  #known(shown) {
    const number = this.paper.numbers.get(this.paper.at(shown));
    return { number, name: shown.localName, words: shown.textContent };
  }

  /** Picks what was picked before the page was drawn anew. A comment that is being typed stays open and stays about it. */
  #pickAgain() {
    const { again } = this;
    this.again = undefined;
    // The person picked something else meanwhile, or nothing.
    if (!again || this.picked || this.editing) return;
    const there = shownAt(this.page, again.number);
    const same = (one) => one?.localName === again.name && one.textContent === again.words;
    // Something may have come before it. Or its words have changed.
    const moved = () => {
      const all = [...this.page.querySelectorAll(again.name)].filter((one) => this.paper.at(one) && same(one));
      return all.length === 1 ? all[0] : undefined;
    };
    const found = same(there) ? there : (moved() ?? (there?.localName === again.name ? there : undefined));
    if (found) this.#mark(found);
    if (this.#comments) {
      this.commented.lines = found && this.paper.lines(found);
      this.#placeBar();
    } else if (found) this.#comment(false);
    else this.unpick();
  }

  #listen() {
    const page = this.page;
    page.addEventListener("mouseover", (event) => {
      page.querySelectorAll("[data-paper-hover]").forEach((one) => one.removeAttribute("data-paper-hover"));
      if (!this.editing) this.#target(event.target)?.setAttribute("data-paper-hover", "");
    });
    page.documentElement.addEventListener("mouseleave", () => {
      page.querySelectorAll("[data-paper-hover]").forEach((one) => one.removeAttribute("data-paper-hover"));
    });
    page.addEventListener("click", (event) => {
      const link = this.paper.linkAround(event.target);
      if (link) event.preventDefault();
      if (link && (event.ctrlKey || event.metaKey)) return this.on.link(this.paper.address(link));
      if (this.editing?.contains(event.target)) return;
      if (this.editing) this.finish();
      const target = this.#target(event.target);
      if (target) this.pick(target);
      else this.unpick();
    });
    page.addEventListener("mousedown", (event) => {
      // A double click beside a text would select the whole page.
      if (event.detail > 1 && !this.editing?.contains(event.target)) event.preventDefault();
    });
    page.addEventListener("dblclick", (event) => {
      if (this.editing) return;
      const target = this.paper.textAround(event.target);
      if (target) this.edit(target);
    });
    // The file's CSS can make anything on the page editable, and what is typed there would go nowhere.
    const typed = (event) => !this.editing?.contains(event.target);
    page.addEventListener("beforeinput", (event) => typed(event) && event.preventDefault(), true);
    // Some input can't be prevented, such as that of languages in which several keys make a letter.
    page.addEventListener("input", (event) => {
      if (!typed(event) || this.editing) return;
      this.stale = true;
      this.show(this.paper.source);
    }, true);
    page.addEventListener("auxclick", (event) => event.preventDefault());
    page.addEventListener("submit", (event) => event.preventDefault());
    page.addEventListener("keydown", (event) => this.#key(event));
    this.frame.contentWindow.addEventListener("scroll", () => this.#placeBar(), { passive: true });
  }

  #target(shown) {
    if (!shown || ["html", "body"].includes(shown.localName)) return undefined;
    return this.paper.textAround(shown) ?? (this.paper.at(shown) ? shown : undefined);
  }

  #key(event) {
    if (!this.editing) {
      if (event.key === "Escape") this.unpick();
      if (event.key === "Enter" && this.picked) {
        event.preventDefault();
        this.#editPicked();
      }
      return;
    }
    // The keys of the editor around the page aren't for someone who types.
    event.stopPropagation();
    if (event.key === "Escape") {
      // As in other programs for slides: it ends the typing, and undoing takes the words back.
      event.preventDefault();
      this.finish();
    } else if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      this.finish();
    } else if (event.key === "Enter" && !event.isComposing) {
      event.preventDefault();
      this.page.execCommand("insertLineBreak");
    }
  }

  pick(shown) {
    if (shown !== this.picked) this.#sendComment();
    this.unpick();
    this.#mark(shown);
    this.#comment(false);
  }

  #mark(shown) {
    this.picked = shown;
    shown.setAttribute("data-paper-picked", "");
    this.bar.hidden = false;
    this.bar.querySelector("[data-do=text]").hidden = !this.paper.textAround(shown);
  }

  unpick() {
    this.#letGo();
    this.opens = false;
    this.again = undefined;
    this.bar.hidden = true;
  }

  #letGo() {
    this.picked?.removeAttribute("data-paper-picked");
    this.picked = undefined;
  }

  #editPicked() {
    const target = this.paper.textAround(this.picked);
    if (target) this.edit(target);
  }

  /** Is ready for the keyboard. In a fresh file the first title is open, and the next key writes over it. */
  async begin(fresh) {
    while (this.loads || !this.paper) await new Promise((done) => setTimeout(done, 10));
    if (this.editing || this.#comments) return;
    this.frame.focus();
    const title = fresh && this.paper.textAround(this.page.querySelector("h1"));
    if (title) this.edit(title);
  }

  edit(shown) {
    if (this.loads) {
      // This page is about to go, with all that would be typed there. The text is opened on the next one.
      if (shown !== this.picked) this.pick(shown);
      this.opens = true;
      return;
    }
    this.unpick();
    this.editing = shown;
    this.before = shown.innerHTML;
    shown.removeAttribute("data-paper-hover");
    shown.setAttribute("contenteditable", "plaintext-only");
    // The file's CSS can't change these, so exactly this text can be typed in.
    shown.style.setProperty(MODIFY, "read-write-plaintext-only", "important");
    shown.parentElement.style.setProperty(MODIFY, "read-only", "important");
    shown.focus();
    shown.addEventListener("blur", () => this.editing === shown && this.finish(), { once: true });
    this.page.getSelection().selectAllChildren(shown);
    this.on.typing?.(true);
  }

  /** Keeps what was typed. */
  finish() {
    const shown = this.#stop();
    if (!shown) return;
    if (shown.innerHTML === this.before) return this.#as(this.waiting);
    try {
      const source = this.paper.written(shown);
      // What came meanwhile is of no use here: whoever keeps this change brings both together and shows the result.
      this.waiting = undefined;
      this.on.save(source, this.paper.source);
    } catch (problem) {
      if (!(problem instanceof Refused)) throw problem;
      this.on.say(problem.message);
      this.#anew();
    }
  }

  #stop() {
    const shown = this.editing;
    this.editing = undefined;
    shown?.removeAttribute("contenteditable");
    shown?.style.removeProperty(MODIFY);
    if (shown) this.on.typing?.(false);
    return shown;
  }

  /** Draws what came while someone typed, or else the page as it was before. */
  #anew() {
    const source = this.waiting ?? this.paper.source;
    // The page isn't what the file says any more, so it is drawn again also when the file is the same.
    this.stale = true;
    this.#as(source);
  }

  #as(source) {
    this.waiting = undefined;
    if (source !== undefined) this.on.arrived(source);
  }

  #buildBar() {
    this.bar.hidden = true;
    this.bar.innerHTML = `
      <button data-do="text">Change text</button>
      <button data-do="comment">Comment</button>
      <form hidden><textarea rows="2" aria-label="Comment" placeholder="What should change here?"></textarea>
      <button>Add to message</button></form>`;
    const field = this.bar.querySelector("textarea");
    this.bar.querySelector("[data-do=text]").onclick = () => this.#editPicked();
    this.bar.querySelector("[data-do=comment]").onclick = () => {
      this.#comment(true);
      field.focus();
    };
    this.bar.querySelector("form").onsubmit = async (event) => {
      event.preventDefault();
      const about = this.commented;
      // Otherwise the words stay where they are.
      if ((await this.#sendComment()) && this.commented === about) this.unpick();
    };
    field.oninput = () => this.#begin();
    field.onkeydown = (event) => {
      event.stopPropagation();
      if (event.key === "Escape" && this.picked) this.#comment(false);
      else if (event.key === "Escape") this.unpick();
      if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        this.bar.querySelector("form").requestSubmit();
      }
    };
  }

  /** What was typed as a comment goes to the text box, where it waits for the person to send it. */
  #sendComment() {
    const about = this.commented;
    return handOver(this.bar.querySelector("textarea"), (text) => this.on.comment({ ...about, text }));
  }

  /** Whether the field for a comment is open. */
  get #comments() {
    return !this.bar.hidden && !this.bar.querySelector("form").hidden;
  }

  /** The page is about to go. */
  close() {
    this.finish();
    this.#sendComment();
  }

  /** Until it is sent, a comment stays about what it was begun on. */
  #begin() {
    if (!this.picked || this.bar.querySelector("textarea").value.trim()) return;
    const about = this.picked.textContent.replace(/\s+/g, " ").trim().slice(0, 80);
    this.commented = { lines: this.paper.lines(this.picked), about };
  }

  #comment(open) {
    if (open) this.#begin();
    this.bar.querySelector("form").hidden = !open;
    this.bar.querySelectorAll("[data-do]").forEach((one) => one.classList.toggle("away", open));
    this.#placeBar();
  }

  /** The page has another place or size now. */
  moved() {
    this.#placeBar();
  }

  /** The bar stands under what is picked, or over it when there is no room below. */
  #placeBar() {
    if (!this.picked) return;
    const frame = this.frame.getBoundingClientRect();
    const around = this.bar.offsetParent.getBoundingClientRect();
    const box = this.picked.getBoundingClientRect();
    // The frame may be scaled.
    const scale = frame.width / this.frame.offsetWidth;
    const [width, height] = [this.bar.offsetWidth, this.bar.offsetHeight];
    const below = frame.top + box.bottom * scale + 8;
    const top = below + height < around.bottom ? below : Math.max(around.top + 8, frame.top + box.top * scale - height - 8);
    const left = Math.min(Math.max(frame.left + box.left * scale, around.left + 8), around.right - width - 8);
    this.bar.style.top = `${Math.min(top, around.bottom - height - 8) - around.top}px`;
    this.bar.style.left = `${left - around.left}px`;
  }
}
