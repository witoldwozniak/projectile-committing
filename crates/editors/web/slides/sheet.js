// The page of a paper in a frame, where a person picks something, changes its text or comments on it. Slides and Design
// share it. What they do around it is their own.

import { Paper, Refused, shownAt } from "./paper.js";

const MARKS = `
  [data-paper-hover] { outline: 2px solid #5aa7f099 !important; outline-offset: 2px !important; }
  [data-paper-picked] { outline: 2px solid #5aa7f0 !important; outline-offset: 2px !important; }
  [contenteditable] { outline: 2px solid #4fb477 !important; outline-offset: 2px !important; cursor: text !important; }
  * { cursor: default; }
  /* CSS can make a page editable too. */
  :not([contenteditable], [contenteditable] *) { -webkit-user-modify: read-only !important; }
`;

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
    const number = this.picked && this.paper?.numbers.get(this.paper.at(this.picked));
    this.unpick();
    const paper = new Paper(source);
    const turn = (this.turn = (this.turn ?? 0) + 1);
    const loaded = new Promise((done) => this.frame.addEventListener("load", done, { once: true }));
    this.frame.srcdoc = paper.safe(this.style + MARKS, this.how);
    await loaded;
    if (turn !== this.turn) return;
    this.paper = paper;
    this.stale = false;
    paper.bind(this.page);
    this.#listen();
    this.on.drawn?.();
    this.frame.contentWindow.scrollTo(left, top);
    const again = number !== undefined && shownAt(this.page, number);
    if (again) this.pick(again);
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
      const link = event.target.closest?.("a[href]");
      if (link) event.preventDefault();
      if (link && (event.ctrlKey || event.metaKey)) return this.on.link(this.paper.address(link));
      if (this.editing?.contains(event.target)) return;
      if (this.editing) this.finish();
      const target = this.#target(event.target);
      if (target) this.pick(target);
      else this.unpick();
    });
    page.addEventListener("dblclick", (event) => {
      if (this.editing) return;
      const target = this.paper.textAround(event.target);
      if (target) this.edit(target);
    });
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
      event.preventDefault();
      this.giveUp();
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
    this.picked = shown;
    shown.setAttribute("data-paper-picked", "");
    this.bar.hidden = false;
    this.bar.querySelector("[data-do=text]").hidden = !this.paper.textAround(shown);
    this.#comment(false);
    this.#placeBar();
  }

  unpick() {
    this.picked?.removeAttribute("data-paper-picked");
    this.picked = undefined;
    this.bar.hidden = true;
  }

  #editPicked() {
    const target = this.paper.textAround(this.picked);
    if (target) this.edit(target);
  }

  edit(shown) {
    this.unpick();
    this.editing = shown;
    this.before = shown.innerHTML;
    shown.removeAttribute("data-paper-hover");
    shown.setAttribute("contenteditable", "plaintext-only");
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

  /** Forgets what was typed. */
  giveUp() {
    if (this.#stop()) this.#anew();
  }

  #stop() {
    const shown = this.editing;
    this.editing = undefined;
    shown?.removeAttribute("contenteditable");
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
    this.bar.querySelector("form").onsubmit = (event) => {
      event.preventDefault();
      this.#sendComment();
      this.unpick();
    };
    field.onkeydown = (event) => {
      event.stopPropagation();
      if (event.key === "Escape") this.#comment(false);
      if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        this.bar.querySelector("form").requestSubmit();
      }
    };
  }

  /** What was typed as a comment goes to the text box, where it waits for the person to send it. */
  #sendComment() {
    const field = this.bar.querySelector("textarea");
    const text = field.value.trim();
    field.value = "";
    if (text) this.on.comment({ ...this.commented, text });
  }

  /** The page is about to go. */
  close() {
    this.finish();
    this.#sendComment();
  }

  #comment(open) {
    // Until it is sent, a comment stays about what it was begun on.
    if (open) {
      const about = this.picked.textContent.replace(/\s+/g, " ").trim().slice(0, 80);
      this.commented = { lines: this.paper.lines(this.picked), about };
    }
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
