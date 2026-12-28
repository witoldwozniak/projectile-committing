// An HTML file that an agent wrote, as a page to look at and to change text in. Slides and Design share it.
//
// The page is never the file. `safe()` is a copy without anything that runs or loads, in which every element carries a
// number, and a change goes back into the file at the exact place of that element. So whatever the page leaves out, and
// the way the agent laid out its source, stays in the file as it was.

import { parse, serialize } from "parse5";

/** Doesn't get onto the page: it runs, loads something, changes what an address means, or hides what is in it. */
const OUT = new Set([
  "script", "iframe", "frame", "frameset", "object", "embed", "applet", "base", "link", "portal", "template",
]);
const NUMBER = "data-paper";
const LINK = "data-paper-link";
const HIDDEN = "paper:";
const HTML = "http://www.w3.org/1999/xhtml";
/** Nothing in here is text that someone reads. */
const NOT_TEXT = new Set(["head", "style", "script", "template", "title", "svg", "math", "textarea", "select", "option"]);

/** Nothing on the page may load, whatever it says. The frame it is shown in has no scripts either. */
export const POLICY =
  "default-src 'none'; img-src data: blob:; media-src data: blob:; font-src data:; style-src 'unsafe-inline'";

const isElement = (node) => node.tagName !== undefined;
const isText = (node) => node.nodeName === "#text";
const attribute = (node, name) => node.attrs?.find((one) => one.name === name)?.value;
const inside = (node) => node.childNodes ?? [];
/** Where a link leads. In SVG it can have two addresses, and the one without `xlink:` counts. */
const addressOf = (node) => {
  const all = node.attrs?.filter((one) => one.name === "href") ?? [];
  return (all.find((one) => !one.prefix) ?? all[0])?.value;
};

function* walk(node) {
  yield node;
  for (const child of inside(node)) yield* walk(child);
}

function leftOut(node) {
  if (!isElement(node)) return false;
  // Animation can give a link another address than the one it has here.
  const animates = attribute(node, "attributeName")?.toLowerCase().endsWith("href");
  if (animates) return true;
  return OUT.has(node.tagName) || (node.tagName === "meta" && attribute(node, "http-equiv") !== undefined);
}

function words(node) {
  if (isText(node)) return node.value;
  if (node.tagName === "style" || node.tagName === "script") return "";
  return inside(node).map(words).join("");
}

export const escape = (text) =>
  text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/\u00a0/g, "&nbsp;");

export class Refused extends Error {}

export class Paper {
  constructor(source) {
    this.source = source;
    this.tree = parse(source, { sourceCodeLocationInfo: true, scriptingEnabled: false });
    this.nodes = [...walk(this.tree)];
    this.numbers = new Map(this.nodes.map((node, at) => [node, at]));
    /** Which node of the file one on the page stands for. */
    this.stands = new WeakMap();
  }

  /**
   * The page, with `style` in front of the file's own styles. `numbered` pages can be bound to the file, `slides` marks
   * each slide with `data-paper-slide` and what stands around them with `data-paper-around`.
   */
  safe(style = "", { numbered = true, slides = false } = {}) {
    const copy = parse(this.source, { scriptingEnabled: false });
    // The copy is made of the same text, so the nodes come in the same order.
    const numbers = new Map([...walk(copy)].map((node, at) => [node, at]));
    const marks = new Map();
    for (const slide of slides ? this.slides() : []) {
      marks.set(slide.number, "data-paper-slide");
      for (let one = this.nodes[slide.number].parentNode; one; one = one.parentNode) {
        marks.set(this.numbers.get(one), "data-paper-around");
      }
    }
    const clean = (node) => {
      if (!node.childNodes) return;
      node.childNodes = node.childNodes.map((child) =>
        leftOut(child)
          ? { nodeName: "#comment", data: HIDDEN + numbers.get(child), parentNode: node }
          : child,
      );
      node.childNodes.forEach(clean);
      if (!isElement(node)) return;
      // What somebody typed into a part that the file itself makes editable would go nowhere.
      const out = (name) => name.startsWith("on") || name.startsWith(NUMBER) || name === "contenteditable";
      node.attrs = node.attrs.filter(({ name }) => !out(name));
      // On paper, an address that isn't whole would become one of this page, which nobody else may know.
      if (!numbered && ["a", "area"].includes(node.tagName)) {
        node.attrs = node.attrs.filter(({ name, value }) => name !== "href" || /^(https?:\/\/|mailto:)/i.test(value.trim()));
      }
      // A link leads nowhere, whichever button opens it, and is known by a mark. Only one of HTML itself keeps an address,
      // for its look, and that one says nothing about this page.
      const isLink = numbered && ["a", "area"].includes(node.tagName) && addressOf(node) !== undefined;
      if (isLink) {
        node.attrs = node.attrs.filter(({ name }) => !["href", "ping", "target", "download"].includes(name));
        if (node.tagName === "a" && node.namespaceURI === HTML) node.attrs.push({ name: "href", value: "about:invalid" });
        node.attrs.push({ name: LINK, value: "" });
      }
      const mark = marks.get(numbers.get(node));
      if (mark) node.attrs.push({ name: mark, value: "" });
      if (numbered) node.attrs.push({ name: NUMBER, value: String(numbers.get(node)) });
    };
    clean(copy);
    const html = copy.childNodes.find((node) => node.tagName === "html");
    const head = html.childNodes.find((node) => node.tagName === "head");
    const first = parse(
      `<head><meta http-equiv="Content-Security-Policy" content="${POLICY}"><style>${style}</style>`,
    );
    const ours = first.childNodes[0].childNodes[0].childNodes;
    if (numbered) ours.forEach((node) => node.attrs.push({ name: "data-paper-ours", value: "" }));
    head.childNodes.unshift(...ours);
    return serialize(copy);
  }

  /** Remembers which node of the file each node of the shown page stands for. */
  bind(page) {
    for (const shown of page.querySelectorAll(`[${NUMBER}]`)) {
      const node = this.nodes[Number(shown.getAttribute(NUMBER))];
      const [here, there] = [[...shown.childNodes].filter((one) => !one.dataset || !("paperOurs" in one.dataset)), inside(node)];
      if (here.length !== there.length) continue;
      here.forEach((one, at) => this.stands.set(one, there[at]));
      this.stands.set(shown, node);
    }
  }

  at(shown) {
    return this.stands.get(shown);
  }

  /**
   * The smallest element around `shown` whose text can be changed as one, or `undefined`. One that also has blocks in it,
   * such as a list below its text, can't: typing over it would take them away.
   */
  textAround(shown) {
    for (let one = shown; one; one = one.parentElement) {
      const node = this.at(one);
      if (!node || !isElement(node)) return undefined;
      if (this.#within(node, NOT_TEXT)) return undefined;
      if (["html", "body"].includes(node.tagName)) return undefined;
      const style = (one) => one.ownerDocument.defaultView.getComputedStyle(one).display;
      const own = inside(node).some((child) => isText(child) && child.value.trim());
      if (own && !(style(one).startsWith("inline") && this.#hasTextBeside(node))) {
        const runs = [...one.querySelectorAll("*")].every((inner) => /^(inline|none|contents)/.test(style(inner)));
        return runs && this.#place(node) ? one : undefined;
      }
    }
    return undefined;
  }

  /** The link on the page that `shown` is in. */
  linkAround(shown) {
    return shown.closest?.(`[${LINK}]`) ?? undefined;
  }

  /** Where the link `shown` leads in the file. */
  address(shown) {
    return addressOf(this.at(shown));
  }

  /** The first and the last line of what `shown` stands for. */
  lines(shown) {
    const place = this.at(shown)?.sourceCodeLocation;
    return place ? [place.startLine, place.endLine] : undefined;
  }

  /** The source with the text of `shown` as it is on the page now. */
  written(shown) {
    const node = this.at(shown);
    const place = node && this.#place(node);
    if (!place) throw new Refused("This text has no clear place in the file. Ask the agent to change it.");
    const source = this.source.slice(0, place[0]) + this.#inner(shown) + this.source.slice(place[1]);
    this.#check(source, node, shown);
    return source;
  }

  /** Where the inside of `node` starts and ends in the source. */
  #place(node) {
    const place = node.sourceCodeLocation;
    if (!place?.startTag) return undefined;
    return [place.startTag.endOffset, place.endTag?.startOffset ?? place.endOffset];
  }

  #within(node, tags) {
    for (let one = node; one; one = one.parentNode) if (tags.has(one.tagName)) return true;
    return false;
  }

  #hasTextBeside(node) {
    return inside(node.parentNode).some((one) => isText(one) && one.value.trim());
  }

  #slice(node) {
    const place = node.sourceCodeLocation;
    return place ? this.source.slice(place.startOffset, place.endOffset) : "";
  }

  #inner(shown) {
    return [...shown.childNodes]
      .map((one) => {
        const node = this.at(one);
        if (one.nodeType === 3) {
          return node && isText(node) && node.value === one.data ? this.#slice(node) : escape(one.data);
        }
        if (one.nodeType === 8) return node ? this.#slice(node) : "";
        if (one.nodeType !== 1) return "";
        const place = node?.sourceCodeLocation;
        if (!place?.startTag) return node ? this.#slice(node) : one.localName === "br" ? "<br>" : this.#inner(one);
        const tag = ({ startOffset, endOffset }) => this.source.slice(startOffset, endOffset);
        return tag(place.startTag) + this.#inner(one) + (place.endTag ? tag(place.endTag) : "");
      })
      .join("");
  }

  /** A source that is broken in the right way can put text elsewhere than where it was written. */
  #check(source, node, shown) {
    const next = new Paper(source);
    const outside = (paper, number) => {
      const out = [];
      const visit = (one) => {
        if (paper.numbers.get(one) === number) return void out.push("[here]");
        out.push(isElement(one) ? `<${one.tagName}>` : (one.value ?? one.data ?? ""));
        inside(one).forEach(visit);
      };
      visit(paper.tree);
      return out.join("\u0000");
    };
    const number = this.numbers.get(node);
    const here = next.nodes[number];
    const text = [...walk(here ?? {})].filter(isText).map((one) => one.value).join("");
    const wanted = shown.textContent;
    const same = here?.tagName === node.tagName && outside(this, number) === outside(next, number);
    if (!same || text !== wanted) {
      throw new Refused("The file's HTML is broken around this text, so changing it here would change more. Ask the agent.");
    }
  }

  /** The elements that are slides: every `<section>` that isn't in another one. */
  slides() {
    const out = [];
    const visit = (node) => {
      if (node.tagName === "section") return void out.push(node);
      inside(node).forEach(visit);
    };
    visit(this.tree);
    return out.map((node) => {
      const heading = [...walk(node)].find((one) => /^h[1-6]$/.test(one.tagName ?? ""));
      const title = words(heading ?? node).replace(/\s+/g, " ").trim();
      return { number: this.numbers.get(node), title: title.slice(0, 80) };
    });
  }
}

/** The element on `page` with this number. */
export const shownAt = (page, number) => page.querySelector(`[${NUMBER}="${number}"]`);
