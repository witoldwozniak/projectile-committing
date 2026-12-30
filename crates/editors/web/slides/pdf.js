// Slides as a PDF whose pages have exactly their size. The browser that shows them can only print through the window of
// the system, which picks the paper itself. So each slide is drawn as a picture here, and its words lie over it, unseen,
// where they can be searched and copied.

/** How many points of the picture there are for one of the slide: 3 makes 1280 by 720 into 3840 by 2160. */
const SCALE = 3;
/** A picture without loss may take so many bytes. Photos get larger, and are kept as JPEG. */
const LARGE = 1_500_000;

const NAME = /^[a-z_][\w.-]*$/i;

/**
 * A copy of `node` that can be written as XML, which allows less than HTML. Slides that aren't shown are empty in it: each
 * can have large pictures, and there is a copy for every slide.
 */
function copied(node) {
  if (node.nodeType === Node.TEXT_NODE) return node.cloneNode();
  if (node.nodeType !== Node.ELEMENT_NODE) return undefined;
  const plain = NAME.test(node.localName);
  const copy = plain ? node.cloneNode() : document.createElement(`x-${node.localName.replace(/[^\w-]/g, "-")}`);
  for (const { name, value, namespaceURI } of [...node.attributes]) {
    // Those of a namespace, such as `xlink:href` in a picture, know what stands before their colon.
    const fits = namespaceURI !== null || NAME.test(name);
    if (!fits && plain) copy.removeAttribute(name);
    if (fits && !plain) copy.setAttribute(name, value);
  }
  if (node.matches("[data-paper-slide]:not([data-paper-now])")) return copy;
  copy.append(...[...node.childNodes].map(copied).filter(Boolean));
  return copy;
}

/** Takes the color from every letter. In the element itself, because the file's own CSS can't change that. */
const UNSEEN = { color: "transparent", "-webkit-text-fill-color": "transparent", "-webkit-text-stroke-color": "transparent",
  "text-shadow": "none", "text-decoration-color": "transparent", "background-clip": "border-box" };

/** The page `doc`, which was made to be shown, as a picture at the size `width` by `height`. */
async function pictured(doc, width, height, letters = true) {
  const page = copied(doc.documentElement);
  for (const one of letters ? [] : page.querySelectorAll("body, body *")) {
    if (!one.style) continue;
    for (const [name, value] of Object.entries(UNSEEN)) one.style.setProperty(name, value, "important");
    if (one.closest("svg text")) for (const name of ["fill", "stroke"]) one.style.setProperty(name, "transparent", "important");
  }
  // There the picture is the root, and the page isn't.
  page.querySelectorAll("style").forEach((one) => (one.textContent = one.textContent.replaceAll(":root", "html:not(.x)")));
  page.style.cssText += `;display:block;width:${width}px;height:${height}px`;
  // eslint-disable-next-line no-control-regex
  const words = new XMLSerializer().serializeToString(page).replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\ufffe\uffff]/g, "");
  const picture = new Image();
  picture.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">` +
      `<foreignObject width="${width}" height="${height}">${words}</foreignObject></svg>`,
  )}`;
  await picture.decode();
  return picture;
}

/** `picture` on white paper, with `scale` points for one of its own. */
function painted(picture, width, height, scale, how = {}) {
  const canvas = document.createElement("canvas");
  [canvas.width, canvas.height] = [width * scale, height * scale];
  const pen = canvas.getContext("2d", { alpha: false, ...how });
  pen.fillStyle = "#fff";
  pen.fillRect(0, 0, canvas.width, canvas.height);
  pen.scale(scale, scale);
  pen.drawImage(picture, 0, 0, width, height);
  return { canvas, pen };
}

/** What a PDF takes of `picture`. */
async function drawn(picture, width, height) {
  const { canvas } = painted(picture, width, height, SCALE);
  const as = async (...how) => new Uint8Array(await (await new Promise((done) => canvas.toBlob(done, ...how))).arrayBuffer());
  const png = await as("image/png");
  const plain = png.length <= LARGE && parts(png);
  return { width: canvas.width, height: canvas.height, ...(plain || { bytes: await as("image/jpeg", 0.93), filter: "/DCTDecode" }) };
}

/** What a PDF takes of a PNG as it is, or `undefined` when it isn't one with three colors of eight bits. */
function parts(png) {
  const view = new DataView(png.buffer);
  const [columns, depth, color, interlaced] = [view.getUint32(16), png[24], png[25], png[28]];
  if (depth !== 8 || color !== 2 || interlaced) return undefined;
  const all = [];
  for (let at = 8; at < png.length; at += view.getUint32(at) + 12) {
    if (String.fromCharCode(...png.subarray(at + 4, at + 8)) === "IDAT") all.push(png.subarray(at + 8, at + 8 + view.getUint32(at)));
  }
  const bytes = new Uint8Array(all.reduce((sum, one) => sum + one.length, 0));
  all.reduce((at, one) => (bytes.set(one, at), at + one.length), 0);
  return { bytes, filter: `/FlateDecode /DecodeParms << /Predictor 15 /Colors 3 /Columns ${columns} >>` };
}

/** By how much a point has to differ, of 255, so that somebody sees it. */
const SEEN = 6;

/**
 * The words on the page `doc`, which looks like `picture`, and where each stands. Only those that somebody can see there:
 * whoever gets the PDF could copy the others all the same. Letters can be unseen in many ways, such as behind something or in
 * the color of the paper. So the page is drawn once more without any letter, and a word that isn't missed there is left out.
 */
async function words(doc, picture, width, height) {
  const points = (picture) => painted(picture, width, height, 1, { willReadFrequently: true }).pen.getImageData(0, 0, width, height).data;
  const [there, without] = [points(picture), points(await pictured(doc, width, height, false))];
  const isSeen = ({ left, top, right, bottom }) => {
    const [from, to] = [Math.max(0, Math.floor(left)), Math.min(width, Math.ceil(right))];
    for (let y = Math.max(0, Math.floor(top)); y < Math.min(height, Math.ceil(bottom)); y++)
      for (let at = 4 * (y * width + from); at < 4 * (y * width + to); at++)
        if (Math.abs(there[at] - without[at]) > SEEN) return true;
    return false;
  };
  const all = [];
  const walk = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
  const range = doc.createRange();
  while (walk.nextNode()) {
    const node = walk.currentNode;
    const style = doc.defaultView.getComputedStyle(node.parentElement);
    if (style.visibility !== "visible" || ["STYLE", "SCRIPT"].includes(node.parentElement.tagName)) continue;
    for (const { 0: text, index } of node.data.matchAll(/\S+/g)) {
      range.setStart(node, index);
      range.setEnd(node, index + text.length);
      const box = range.getClientRects()[0];
      if (!box?.width || box.right < 0 || box.bottom < 0 || box.left > width || box.top > height) continue;
      if (!isSeen(box)) continue;
      all.push({ text, left: box.left, bottom: box.bottom, width: box.width, size: box.height });
    }
  }
  return all;
}

/** `pages` as the bytes of a PDF. Each has a picture, and words with their places in points of the screen. */
export function pdf(pages, [width, height]) {
  // 96 points of the screen are an inch, and 72 of a PDF.
  const inch = 0.75;
  const number = (value) => String(Math.round(value * 1000) / 1000);
  const four = (value) => value.toString(16).padStart(4, "0");
  // A letter's number has four digits. Those that need more, such as emoji, get one that Unicode leaves free.
  const more = new Map();
  const letter = (one) => {
    if (one.length === 1) return four(one.charCodeAt(0));
    if (!more.has(one) && more.size < 0x1900) more.set(one, four(0xe000 + more.size));
    return more.get(one) ?? "fffd";
  };
  const hex = (text) => [...text].map(letter).join("");
  // First, because the table of letters has to know them all.
  pages.flatMap((page) => page.words).forEach(({ text }) => hex(text));
  const objects = [];
  const add = (head, bytes) => objects.push([head, bytes]);
  add("<< /Type /Catalog /Pages 2 0 R >>");
  const first = 7;
  add(`<< /Type /Pages /Count ${pages.length} /Kids [${pages.map((_, at) => `${first + at * 3} 0 R`).join(" ")}] >>`);
  // Nobody sees these letters, so they need no font. Each is its own number in Unicode, and all are equally wide.
  add("<< /Type /Font /Subtype /Type0 /BaseFont /Unseen /Encoding /Identity-H /DescendantFonts [4 0 R] /ToUnicode 6 0 R >>");
  add("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Unseen /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW 1000 /FontDescriptor 5 0 R >>");
  add("<< /Type /FontDescriptor /FontName /Unseen /Flags 4 /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 >>");
  const ascii = (text) => new TextEncoder().encode(text);
  // What stands for more than one half, and what is free, isn't itself.
  const plain = [...Array(256).keys()].filter((high) => high < 0xd8 || high > 0xf8).map((high) => high.toString(16).padStart(2, "0"));
  const ranges = plain.map((high) => `<${high}00> <${high}ff> <${high}00>`);
  const others = [...more].map(([one, code]) => `<${code}> <${four(one.charCodeAt(0))}${four(one.charCodeAt(1))}>`);
  // At most a hundred go together.
  const together = (all, kind) =>
    all.flatMap((_, at) => (at % 100 ? [] : [all.slice(at, at + 100)])).map((some) => `${some.length} begin${kind}\n${some.join("\n")}\nend${kind}`);
  const blocks = [...together(ranges, "bfrange"), ...together(others, "bfchar")];
  add("<< ", ascii(`/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Unseen def /CMapType 2 def
1 begincodespacerange <0000> <ffff> endcodespacerange
${blocks.join("\n")}
endcmap end end`));
  pages.forEach(({ picture, words }, at) => {
    const id = first + at * 3;
    add(`<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${number(width * inch)} ${number(height * inch)}] /Contents ${id + 1} 0 R /Resources << /XObject << /P ${id + 2} 0 R >> /Font << /F 3 0 R >> >> >>`);
    const lines = words.map(({ text, left, bottom, width: wide, size }) => {
      const stretch = (wide / ([...text].length * size)) * 100;
      const [x, y] = [left * inch, (height - bottom + size * 0.2) * inch];
      // The space after it keeps words apart when they are copied.
      return `/F ${number(size * inch)} Tf ${number(stretch)} Tz 1 0 0 1 ${number(x)} ${number(y)} Tm <${hex(`${text} `)}> Tj`;
    });
    add("<< ", ascii(`q ${number(width * inch)} 0 0 ${number(height * inch)} 0 0 cm /P Do Q\nBT 3 Tr\n${lines.join("\n")}\nET`));
    add(`<< /Type /XObject /Subtype /Image /Width ${picture.width} /Height ${picture.height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter ${picture.filter} `, picture.bytes);
  });
  const out = [ascii("%PDF-1.7\n")];
  let length = out[0].length;
  const put = (bytes) => void (out.push(bytes), (length += bytes.length));
  const places = objects.map(([head, bytes], at) => {
    const place = length;
    put(ascii(`${at + 1} 0 obj\n${head}`));
    if (bytes) [ascii(`/Length ${bytes.length} >>\nstream\n`), bytes, ascii("\nendstream")].forEach(put);
    put(ascii("\nendobj\n"));
    return place;
  });
  const table = places.map((place) => `${String(place).padStart(10, "0")} 00000 n \n`).join("");
  const start = length;
  put(ascii(`xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${table}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${start}\n%%EOF\n`));
  return new Blob(out, { type: "application/pdf" });
}

/**
 * A PDF of the page `html`, in which `slides` elements are slides, and `show(doc, at)` leaves only one of them on it.
 * `[width, height]` is the size of a slide.
 */
export async function pictures(html, count, show, [width, height]) {
  const frame = document.createElement("iframe");
  // As on the stage: nothing in the file runs.
  frame.setAttribute("sandbox", "allow-same-origin");
  frame.style.cssText = `position:fixed;left:0;top:0;width:${width}px;height:${height}px;border:0;opacity:0;pointer-events:none;z-index:-1`;
  const loaded = new Promise((done) => frame.addEventListener("load", done, { once: true }));
  frame.srcdoc = html;
  document.body.append(frame);
  try {
    await loaded;
    const doc = frame.contentDocument;
    await doc.fonts.ready;
    const pages = [];
    for (let at = 0; at < count; at++) {
      show(doc, at);
      let picture;
      let seen;
      try {
        const page = await pictured(doc, width, height);
        [picture, seen] = [await drawn(page, width, height), await words(doc, page, width, height)];
      } catch {
        throw new Error(`Slide ${at + 1} can't be drawn as a picture. "Print…" still works.`);
      }
      pages.push({ picture, words: seen });
    }
    return pdf(pages, [width, height]);
  } finally {
    frame.remove();
  }
}
