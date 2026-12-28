// Draws what the reader counted up (`src/data/chart.rs`): bars, lines or dots.

/** Told apart by people who see colors differently, on both dark sets. More than three don't pass together for dots. */
export const COLORS = ["#338ced", "#e76624", "#00a888"];
const SVG = "http://www.w3.org/2000/svg";

const whole = new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 });
const short = new Intl.NumberFormat("en-US", { notation: "compact", maximumFractionDigits: 1 });
export const said = (value) => (value === null || value === undefined ? "–" : whole.format(value));
const tick = (value, most) => (Math.abs(most) >= 10_000 ? short : whole).format(value);

function make(name, attributes = {}, text) {
  const one = document.createElementNS(SVG, name);
  for (const [key, value] of Object.entries(attributes)) one.setAttribute(key, value);
  if (text !== undefined) one.textContent = text;
  return one;
}

function box(kind, text) {
  const one = document.createElement("div");
  one.className = kind;
  if (text !== undefined) one.textContent = text;
  return one;
}

/** Round numbers from `least` to `most`, about `count` of them. */
export function ticks(least, most, count = 5) {
  if (least === most) [least, most] = [least - 1, most + 1];
  const rough = (most - least) / count;
  const ten = 10 ** Math.floor(Math.log10(rough));
  const step = [1, 2, 5, 10].map((one) => one * ten).find((one) => one >= rough);
  const all = [];
  for (let at = Math.floor(least / step); at <= Math.ceil(most / step - 1e-9); at++) all.push(at * step);
  return all;
}

const DAY = 86_400_000;

function dateTicks(least, most, count) {
  const span = most - least;
  const steps = [3_600_000, 6 * 3_600_000, DAY, 2 * DAY, 7 * DAY, 14 * DAY];
  const step = steps.find((one) => span / one <= count);
  if (step) {
    const all = [];
    for (let at = Math.ceil(least / step) * step; at <= most; at += step) all.push(at);
    return all;
  }
  const months = [1, 2, 3, 6, 12, 24, 60, 120, 240, 600, 1200].find((one) => span / (one * 30.4 * DAY) <= count) ?? 6000;
  const start = new Date(least);
  const all = [];
  for (let month = 0; ; month += months) {
    const first = Math.floor(start.getUTCMonth() / Math.min(months, 12)) * Math.min(months, 12);
    const at = Date.UTC(start.getUTCFullYear(), first + month, 1);
    if (at > most) return all;
    if (at >= least) all.push(at);
  }
}

function saidDate(at, span = 0) {
  const date = new Date(at).toISOString();
  if (span > 0 && span < 3 * DAY) return `${date.slice(5, 10)} ${date.slice(11, 16)}`;
  if (span > 300 * DAY) return date.slice(0, 7);
  return date.endsWith("T00:00:00.000Z") ? date.slice(0, 10) : `${date.slice(0, 10)} ${date.slice(11, 16)}`;
}

/** Fills `root` with the chart `answer`, `width` by `height`. */
export function draw(root, answer, names, width, height) {
  root.replaceChildren();
  if (answer.series.length > 1) {
    const legend = box("legend");
    answer.series.forEach((name, at) => {
      const one = box("name", name);
      one.style.setProperty("--color", COLORS[at]);
      legend.append(one);
    });
    root.append(legend);
    height -= 28;
  }
  const note = notes(answer, names);
  if (note) height -= 24;
  const tip = box("tip");
  tip.hidden = true;
  (answer.form === "bars" ? bars : along)(root, answer, names, width, height, tip);
  if (note) root.append(box("note", note));
  root.append(tip);
}

function notes(answer, names) {
  if (answer.rest) return `The ${answer.bars.length} largest of ${whole.format(answer.bars.length + answer.rest.count)}.`;
  if (answer.joined) return "Rows that lie close to each other are drawn as one point.";
  if (answer.left_out) return `Rows without a number or date in "${names.x}": ${whole.format(answer.left_out)}.`;
  if (answer.seen > answer.points?.length) {
    return `${whole.format(answer.points.length)} of ${whole.format(answer.seen)} rows, picked at random.`;
  }
  return "";
}

function tell(tip, title, values, series, x, y, width) {
  tip.replaceChildren(box("when", title));
  values.forEach((value, at) => {
    const row = box("value");
    const number = document.createElement("b");
    number.textContent = said(value);
    row.style.setProperty("--color", COLORS[at]);
    row.append(number, ` ${series[at]}`);
    tip.append(row);
  });
  tip.hidden = false;
  const left = x + 14 + tip.offsetWidth > width ? x - 14 - tip.offsetWidth : x + 14;
  tip.style.transform = `translate(${Math.max(0, left)}px, ${Math.max(0, y)}px)`;
}

function bars(root, answer, names, width, height, tip) {
  const all = [...answer.bars];
  if (answer.rest) all.push({ x: `${whole.format(answer.rest.count)} others`, y: answer.rest.y, rest: true });
  const values = all.flatMap((bar) => bar.y).map((value) => value ?? 0);
  const [least, most] = [Math.min(0, ...values), Math.max(0, ...values)];
  const thick = answer.series.length === 1 ? 18 : 10;
  const row = (thick + 2) * answer.series.length + 10;
  const [names_, end] = [Math.min(180, width * 0.3), 64];
  const room = Math.max(20, width - names_ - end - 8 - (least < 0 ? end : 0));
  const zero = names_ + 8 + (least < 0 ? end + (-least / (most - least)) * room : 0);
  const scale = most === least ? 0 : room / (most - least);
  const tall = all.length * row + 4;
  const svg = make("svg", { width, height: tall, role: "img", "aria-label": `${answer.series.join(", ")} by ${names.x}` });
  all.forEach((bar, at) => {
    const top = at * row + 4;
    const group = make("g", { class: bar.rest ? "bar rest" : "bar", tabindex: 0 });
    group.append(make("rect", { class: "hit", x: 0, y: top - 4, width, height: row }));
    const label = make("text", { x: names_, y: top + (row - 10) / 2, class: "label" }, bar.x || "(empty)");
    group.append(label);
    bar.y.forEach((value, one) => {
      const long = Math.max(value === null || value === 0 ? 0 : 1, Math.abs(value ?? 0) * scale);
      const y = top + one * (thick + 2);
      const r = Math.min(4, long);
      const way = value < 0 ? -1 : 1;
      const d = `M${zero},${y} h${way * (long - r)} q${way * r},0 ${way * r},${r} v${thick - 2 * r} q0,${r} ${-way * r},${r} h${-way * (long - r)} z`;
      group.append(make("path", { d, fill: COLORS[one] }));
      const text = { x: zero + way * (long + 6), y: y + thick / 2, class: "end", "text-anchor": way < 0 ? "end" : "start" };
      group.append(make("text", text, tick(value ?? 0, Math.max(most, -least))));
    });
    const show = () => tell(tip, bar.x || "(empty)", bar.y, answer.series, zero, top - scroll.scrollTop, width);
    group.addEventListener("pointermove", show);
    group.addEventListener("focus", show);
    group.addEventListener("blur", () => (tip.hidden = true));
    svg.append(group);
  });
  const scroll = box("scroll");
  scroll.style.height = `${height}px`;
  scroll.append(svg);
  scroll.addEventListener("pointerleave", () => (tip.hidden = true));
  root.append(scroll);
  // Names that are too long end in dots.
  for (const label of svg.querySelectorAll(".label")) {
    const name = label.textContent;
    for (let keep = name.length; label.getComputedTextLength() > names_ - 4 && keep > 1; ) {
      keep = Math.min(keep - 1, Math.floor((keep * (names_ - 4)) / label.getComputedTextLength()));
      label.textContent = `${name.slice(0, Math.max(1, keep))}…`;
    }
  }
}

function along(root, answer, names, width, height, tip) {
  const { points, series, dates } = answer;
  const line = answer.form === "line";
  const [left, right, top, bottom] = [64, 20, 12, 28];
  const values = points.flatMap((point) => point.y).filter((value) => value !== null);
  // Lines may start anywhere, but one that only shows a small part of the way from zero says too much.
  const low = Math.min(...values);
  const high = Math.max(...values);
  const rows = ticks(low > 0 && low < high * 0.5 ? 0 : low, high, Math.max(2, Math.floor(height / 60)));
  const [from, to] = [Math.min(...points.map((point) => point.x)), Math.max(...points.map((point) => point.x))];
  const spread = to - from || 1;
  const x = (value) => left + ((value - from) / spread) * (width - left - right);
  const y = (value) =>
    height - bottom - ((value - rows[0]) / (rows.at(-1) - rows[0])) * (height - top - bottom);
  const title = `${series.join(", ")} along ${names.x}`;
  const svg = make("svg", { width, height, role: "img", "aria-label": title, tabindex: 0 });
  for (const value of rows) {
    svg.append(make("line", { class: "grid", x1: left, x2: width - right, y1: y(value), y2: y(value) }));
    svg.append(make("text", { class: "tick", x: left - 8, y: y(value), "text-anchor": "end" }, tick(value, rows.at(-1))));
  }
  const count = Math.max(2, Math.floor((width - left - right) / 90));
  const columns = dates ? dateTicks(from, to, count) : ticks(from, to, count).filter((one) => one >= from && one <= to);
  for (const value of columns) {
    const text = dates ? saidDate(value, spread) : tick(value, to);
    svg.append(make("text", { class: "tick", x: x(value), y: height - 10, "text-anchor": "middle" }, text));
  }
  if (line) {
    series.forEach((_, at) => {
      let d = "";
      let pen = false;
      for (const point of points) {
        const value = point.y[at];
        if (value !== null) d += `${pen ? "L" : "M"}${x(point.x).toFixed(1)},${y(value).toFixed(1)}`;
        pen = value !== null;
      }
      svg.append(make("path", { class: "line", d, stroke: COLORS[at] }));
    });
  } else {
    for (const point of points) {
      point.y.forEach((value, at) => {
        if (value !== null) svg.append(make("circle", { cx: x(point.x), cy: y(value), r: 4, fill: COLORS[at] }));
      });
    }
  }
  const cross = make("line", { class: "cross", y1: top, y2: height - bottom });
  const marks = series.map((_, at) => make("circle", { class: "mark", r: 5, fill: COLORS[at] }));
  const layer = make("g", { visibility: "hidden" });
  layer.append(...(line ? [cross] : []), ...marks);
  svg.append(layer);
  let now = -1;
  const show = (at) => {
    now = Math.max(0, Math.min(points.length - 1, at));
    const point = points[now];
    cross.setAttribute("x1", x(point.x));
    cross.setAttribute("x2", x(point.x));
    marks.forEach((mark, one) => {
      const value = point.y[one];
      mark.setAttribute("visibility", value === null ? "hidden" : "inherit");
      mark.setAttribute("cx", x(point.x));
      mark.setAttribute("cy", y(value ?? rows[0]));
    });
    layer.setAttribute("visibility", "visible");
    const first = point.y.find((value) => value !== null) ?? rows[0];
    const said_ = dates ? saidDate(point.x) : said(point.x);
    tell(tip, `${names.x}: ${said_}`, point.y, series, x(point.x), line ? top : y(first), width);
  };
  const hide = () => {
    layer.setAttribute("visibility", "hidden");
    tip.hidden = true;
  };
  svg.addEventListener("pointermove", (event) => {
    const area = svg.getBoundingClientRect();
    const [px, py] = [event.clientX - area.left, event.clientY - area.top];
    let best = [Infinity, 0];
    points.forEach((point, at) => {
      const far = line
        ? Math.abs(x(point.x) - px)
        : Math.min(...point.y.filter((one) => one !== null).map((one) => Math.hypot(x(point.x) - px, y(one) - py)));
      if (far < best[0]) best = [far, at];
    });
    if (line || best[0] < 24) show(best[1]);
    else hide();
  });
  svg.addEventListener("pointerleave", hide);
  svg.addEventListener("blur", hide);
  svg.addEventListener("keydown", (event) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    show(now + step);
  });
  root.append(svg);
}
