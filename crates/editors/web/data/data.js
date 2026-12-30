// Data: the rows of a table, of which only those on the screen are here, and a chart over them. The reader beside the
// window (`src/data.rs`) has the file. This page asks it.

import { cellsOf, copied } from "./pasted.js";
import { handOver } from "../slides/comment.js";
import { draw } from "./chart.js";

const ROW = 28;
const BLOCK = 100;
const BLOCKS = 40;
/** After this many milliseconds, whoever waits hears that something happens. */
const SLOW = 300;
/** Browsers stop at about twice this height. Beyond it, the scroll bar moves by more than one row at a time. */
const TALLEST = 8_000_000;

const make = (name, kind = "", text) => {
  const one = document.createElement(name);
  if (kind) one.className = kind;
  if (text !== undefined) one.textContent = text;
  return one;
};
const kindOf = (cell) => (typeof cell === "string" ? "null" : Object.keys(cell)[0]);
const wordsOf = (cell) => (typeof cell === "string" ? "" : Object.values(cell)[0]);

export function data(root, port) {
  root.innerHTML = `
    <header>
      <select data-do="table" aria-label="Table" hidden></select>
      <span class="where" role="status"></span>
      <button data-do="row">Add row</button>
      <button data-do="column">Add column</button>
      <button data-do="remove" disabled>Remove row</button>
      <button data-do="undo" disabled>Undo</button>
      <button data-do="redo" disabled>Redo</button>
      <button data-do="comment" disabled>Comment</button>
      <span class="gap"></span>
      <button data-do="chart" aria-pressed="false">Chart</button>
    </header>
    <section class="chart" aria-label="Chart" hidden>
      <form>
        <select name="form" aria-label="Kind of chart">
          <option value="bars">Bars</option><option value="line">Line</option><option value="dots">Dots</option></select>
        <select name="how" aria-label="How rows are counted up">
          <option value="count">Number of rows</option><option value="sum">Sum of</option><option value="mean">Mean of</option></select>
        <span class="ys"></span>
        <span class="by">by</span><select name="x" aria-label="Along"></select>
      </form>
      <div class="drawn"></div>
    </section>
    <div class="table" tabindex="0" role="grid" aria-label="Rows"><div class="names" role="row"></div><div class="tall"></div></div>
    <form class="bar" hidden><textarea rows="2" aria-label="Comment" placeholder="What about this?"></textarea>
      <button>Add to message</button></form>`;
  const find = (what) => root.querySelector(what);
  const button = (what) => find(`[data-do=${what}]`);
  const [table, names, tall, controls, drawn, bar] = [".table", ".names", ".tall", ".chart form", ".drawn", ".bar"].map(find);

  let open = { table: "", tables: [], columns: [], count: 0, stamp: "", changes: false };
  let widths = [];
  let blocks = new Map();
  let turn = 0;
  /** The cell that is picked: its row, or -1 for the names, and its column. */
  let picked;
  let field;
  /** Ends the open field: its text is saved. */
  let endField = () => {};
  /** The page is about to go, so nothing that needs a person can be opened any more. */
  let ends = false;
  const kept = port.kept ?? {};

  /** Opens the file again. What is picked and where the table stands stay. */
  function load(name = open.table) {
    return (loading = loadNow(name));
  }

  let loading = Promise.resolve();
  async function loadNow(name) {
    const mine = ++turn;
    let answer;
    const where = find(".where");
    const was = where.textContent;
    const slow = setTimeout(() => (where.textContent = "Reading…"), SLOW);
    try {
      answer = await port.ask({ ask: "open", table: name || null });
    } catch (problem) {
      where.textContent = was;
      return port.say(problem.message);
    } finally {
      clearTimeout(slow);
    }
    // A newer one is on its way, and whoever waits wants that.
    if (mine !== turn) return loading;
    const same = answer.table === open.table && answer.columns.length === open.columns.length;
    // What is on the screen stays, and can be typed in, until its rows are here again. The first say how wide the columns
    // are.
    const next = new Map();
    const shown = same ? [...screen(), Math.floor((picked?.row ?? 0) / BLOCK)] : [];
    const wanted = new Set([0, ...shown.filter((block) => block > 0 && block * BLOCK < answer.count)]);
    await Promise.all([...wanted].map((block) => rowsAt(block, next, answer)));
    if (mine !== turn) return loading;
    open = answer;
    blocks = next;
    if (!same) {
      widths = [];
      held.clear();
    }
    const tables = button("table");
    tables.hidden = open.tables.length < 2;
    tables.replaceChildren(...open.tables.map((one) => new Option(one, one, false, one === open.table)));
    if (picked && (!same || picked.row >= open.count)) picked = undefined;
    for (const what of ["row", "column", "remove", "undo", "redo"]) button(what).hidden = !open.changes;
    measure();
    for (const { rows } of blocks.values()) if (rows) grow(rows);
    place();
    fillControls();
    if (!find(".chart").hidden) chart();
    // The file changed once more between the two questions.
    if ([...blocks.values()].some(({ stamp }) => stamp && stamp !== open.stamp)) return load();
  }

  const pen = document.createElement("canvas").getContext("2d");
  function wide(text) {
    pen.font = getComputedStyle(root).font;
    // The digits of a table are all as wide as a 0.
    return pen.measureText(text.slice(0, 60).replace(/\d/g, "0")).width + 25;
  }
  /** The columns that the person gave a width. */
  const held = new Set();

  /** Makes room for longer numbers further down: half of one says something wrong. Returns whether a column grew. */
  function grow(rows) {
    let grew = false;
    open.columns.forEach((_, at) => {
      if (held.has(at)) return;
      const long = rows.map((row) => row[at]).filter((cell) => kindOf(cell) === "number").map(wordsOf);
      const longest = long.reduce((one, other) => (other.length > one.length ? other : one), "");
      const width = Math.round(Math.min(320, longest ? wide(longest) : 0));
      if (width > widths[at]) [widths[at], grew] = [width, true];
    });
    return grew;
  }

  function measure() {
    const first = blocks.get(0)?.rows ?? [];
    open.columns.forEach((column, at) => {
      const cells = first.slice(0, 50).map((row) => wide(wordsOf(row[at])));
      widths[at] = Math.round(Math.min(320, Math.max(64, wide(column.name) + 6, ...cells, widths[at] ?? 0)));
    });
  }

  const number = () => String(Math.max(open.count, 100)).length * 8 + 20;
  const layout = () => `${number()}px ${widths.map((width) => `${width}px`).join(" ")}`;

  /** The rows of a block, once they are here. Those that weren't looked at for long are forgotten. */
  function rowsAt(block, from = blocks, about = open) {
    const known = from.get(block);
    if (known) {
      from.delete(block);
      from.set(block, known);
      return known.wait;
    }
    const entry = {};
    entry.wait = port.ask({ ask: "rows", table: about.table, first: block * BLOCK, count: BLOCK }).then(
      (answer) => {
        entry.rows = answer.rows;
        entry.stamp = answer.stamp;
        if (from === blocks) (grow(answer.rows) ? place : paint)();
        // The file has changed since it was opened, and nobody said so yet.
        if (from === blocks && answer.stamp !== open.stamp) load();
      },
      (problem) => {
        from.delete(block);
        port.say(problem.message);
      },
    );
    from.set(block, entry);
    if (from.size > BLOCKS) from.delete(from.keys().next().value);
    return entry.wait;
  }

  const cellAt = (row, column) => blocks.get(Math.floor(row / BLOCK))?.rows?.[row % BLOCK]?.[column];
  const height = () => Math.min(open.count * ROW, TALLEST);
  const visible = () => Math.max(1, table.clientHeight - ROW);

  /** The number of the first row on the screen, and how far it is scrolled out of it. */
  function first() {
    if (open.count * ROW <= TALLEST) return table.scrollTop / ROW;
    const share = table.scrollTop / Math.max(1, height() - visible());
    return share * (open.count - visible() / ROW);
  }

  /** Whether the table has to be drawn anew once the open field is done. */
  let late = false;
  function place() {
    late = Boolean(field);
    if (late) return;
    const all = widths.reduce((sum, width) => sum + width, number());
    tall.style.height = `${height()}px`;
    tall.style.width = names.style.width = `${all}px`;
    const count = new Intl.NumberFormat("en-US").format(open.count);
    find(".where").textContent = `${count} ${open.count === 1 ? "row" : "rows"}`;
    names.style.gridTemplateColumns = layout();
    names.replaceChildren(make("div", "corner"), ...open.columns.map((column, at) => {
      const one = make("div", "name", column.name);
      one.title = column.kind ? `${column.name} (${column.kind})` : column.name;
      one.setAttribute("role", "columnheader");
      Object.assign(one.dataset, { row: -1, column: at });
      const grip = make("i");
      grip.onpointerdown = (event) => widen(event, at);
      one.append(grip);
      return one;
    }));
    paint();
  }

  /** The numbers of the rows on the screen, and some around them. */
  function range() {
    const start = first();
    return [Math.max(0, Math.floor(start) - 5), Math.min(open.count, Math.ceil(start + visible() / ROW) + 5)];
  }
  function screen() {
    const [from, to] = range();
    const all = [];
    for (let block = Math.floor(from / BLOCK); block * BLOCK < to; block++) all.push(block);
    return all;
  }

  function paint() {
    if (field) return;
    const start = first();
    const [from, to] = range();
    const top = table.scrollTop - start * ROW;
    const rows = [];
    screen().forEach((block) => rowsAt(block));
    for (let at = from; at < to; at++) {
      const row = make("div", "row");
      row.setAttribute("role", "row");
      row.setAttribute("aria-rowindex", at + 2);
      row.style.cssText = `top:${top + at * ROW}px;grid-template-columns:${layout()}`;
      row.append(make("div", "at", at + 1));
      open.columns.forEach((_, column) => {
        const cell = cellAt(at, column);
        const kind = cell === undefined ? "waits" : kindOf(cell);
        const one = make("div", `cell ${kind}`, cell === undefined ? "" : wordsOf(cell).replace(/\s*\n\s*/g, " ↵ "));
        one.setAttribute("role", "gridcell");
        Object.assign(one.dataset, { row: at, column });
        row.append(one);
      });
      rows.push(row);
    }
    tall.replaceChildren(...rows);
    mark();
  }

  function mark() {
    root.querySelectorAll(".picked").forEach((one) => one.classList.remove("picked"));
    if (picked) shownAt(picked)?.classList.add("picked");
    button("remove").disabled = !picked || picked.row < 0;
    button("comment").disabled = !picked;
  }

  const shownAt = ({ row, column }) => root.querySelector(`[data-row="${row}"][data-column="${column}"]`);

  function pick(row, column) {
    if (open.columns.length === 0) return;
    picked = {
      row: Math.max(-1, Math.min(open.count - 1, row)),
      column: Math.max(0, Math.min(open.columns.length - 1, column)),
    };
    sendComment();
    bring();
  }

  /** Scrolls to the picked cell when it isn't on the screen. */
  function bring() {
    if (picked.row >= 0) {
      const [start, room] = [first(), visible() / ROW];
      const to = picked.row < start ? picked.row : picked.row + 1 > start + room ? picked.row + 1 - room : start;
      if (to !== start) {
        const share = to / (open.count - room);
        table.scrollTop = open.count * ROW <= TALLEST ? to * ROW : share * (height() - visible());
      }
    }
    const left = number() + widths.slice(0, picked.column).reduce((sum, width) => sum + width, 0);
    if (left - number() < table.scrollLeft) table.scrollLeft = left - number();
    const right = left + widths[picked.column] - table.clientWidth;
    if (right > table.scrollLeft) table.scrollLeft = right;
    paint();
  }

  /** Opens the picked cell as [edit] does, wherever the table was scrolled to since. */
  function begin(typed) {
    if (!shownAt(picked)) bring();
    edit(typed);
  }

  /** The picked cell, as what the person sees now: what is in it, and in which version of the file. */
  function here() {
    const { row, column } = picked;
    const names = columnNames();
    if (row < 0) return { row, column, stamp: open.stamp, cell: { text: names[column] }, seen: { names } };
    const block = Math.floor(row / BLOCK);
    rowsAt(block);
    // These are the rows that were asked for now. Others can take their place on the screen before they are here.
    const entry = blocks.get(block);
    const cells = entry.rows?.[row % BLOCK];
    return { row, column, stamp: (cells && entry.stamp) || open.stamp, cell: cells?.[column], seen: { names, row: cells }, entry };
  }

  /** Waits for the row of `at`, which wasn't here when somebody began to type in it. */
  async function arrive(at) {
    if (at.cell !== undefined) return;
    await at.entry.wait;
    if (!at.entry.rows) throw new Error("This row can't be read.");
    const there = along(at.stamp, at.row, at.entry.stamp);
    const cells = there.stamp === at.entry.stamp && at.entry.rows[there.row - Math.floor(at.row / BLOCK) * BLOCK];
    // Nobody has seen what is in it, so nothing says that it is still the same row.
    if (!cells) throw new Error("The rows changed, so this has no clear place any more.");
    at.cell = cells[at.column];
    at.seen.row = cells;
  }

  /** Writes `to` into the cell `at`, once its row is here. `comes`: what is refused comes back into its field. */
  function put(at, to, comes = true) {
    const make = () => ({ set: { row: at.row < 0 ? null : at.row, column: at.column, was: at.cell, to } });
    if (at.cell !== undefined) return change(make(), at.stamp, comes && at.seen);
    return change(async () => {
      try {
        await arrive(at);
        if (kindOf(at.cell) === "odd") throw new Error("This cell can't be changed here. Ask the agent.");
      } catch (problem) {
        port.say(to === "" ? problem.message : `${problem.message} You wrote: ${to}`);
        return undefined;
      }
      return make();
    }, at.stamp, comes && at.seen);
  }

  /**
   * Opens a field over the cell that is picked. `typed` replaces what is in it. `refused`: it couldn't be saved, so it
   * stays there until it is sent again with Enter, or forgotten with Escape. It opens at once, also when the row isn't here
   * yet: what is typed belongs to this cell, and only saving waits.
   */
  function edit(typed, refused = false) {
    if (!open.changes) return;
    const at = here();
    if (at.cell !== undefined && kindOf(at.cell) === "odd") return port.say("This cell can't be changed here. Ask the agent.");
    const spot = shownAt(picked);
    if (!spot) return;
    field = make("textarea");
    field.value = typed ?? (at.cell === undefined ? "" : wordsOf(at.cell));
    field.setAttribute("aria-label", "Cell");
    const column = open.columns[picked.column].name;
    field.dataset.where = picked.row < 0 ? `the name of the column "${column}"` : `row ${picked.row + 1}, "${column}"`;
    spot.append(field);
    spot.classList.add("typed");
    field.focus();
    if (typed === undefined) field.select();
    port.typing?.(true);
    const now = field;
    let touched = typed !== undefined;
    now.addEventListener("input", () => (touched = true));
    if (at.cell === undefined) {
      const shows = () => {
        if (field !== now || touched) return;
        now.value = wordsOf(at.cell);
        now.select();
      };
      // What went wrong is said when something is to be saved.
      arrive(at).then(shows, () => {});
    }
    const done = (keep) => {
      if (field !== now) return;
      field = undefined;
      const text = now.value;
      now.remove();
      spot.classList.remove("typed");
      port.typing?.(false);
      table.focus({ preventScroll: true });
      // Whether it differs from what is there can only be said once the changes before it are done.
      if (keep && touched) put(at, text);
      if (late) place();
      else paint();
    };
    endField = () => done(true);
    now.addEventListener("blur", () => {
      if (!refused || now.value !== typed) done(true);
    });
    now.addEventListener("keydown", (event) => {
      event.stopPropagation();
      if (event.isComposing) return;
      // Whoever empties a field before its words are here means those too.
      if (event.key === "Backspace" || event.key === "Delete") touched = true;
      if (event.key === "Escape") done(false);
      else if ((event.key === "Enter" && !event.shiftKey) || event.key === "Tab") {
        event.preventDefault();
        done(true);
        if (event.key === "Tab") pick(picked.row, picked.column + (event.shiftKey ? -1 : 1));
        else pick(picked.row + 1, picked.column);
      }
    });
  }

  let last = Promise.resolve();
  /** What the file was before a change of ours, and what it is since. */
  const ours = new Map();
  /**
   * Where the row `row` of the version `from` is after our own changes, up to the version `until`. `undefined`: we removed
   * it. `rewrote`: what we wrote into its cell in `column` since.
   */
  function along(from, row, until, column) {
    let stamp = from;
    let rewrote;
    while (stamp !== until && ours.has(stamp)) {
      const { to, gone, set } = ours.get(stamp);
      if (set && set.row === row && set.column === column) rewrote = set.to;
      if (gone !== undefined && typeof row === "number") row = row === gone ? undefined : row - Number(row > gone);
      stamp = to;
    }
    return { stamp, row, rewrote };
  }

  /**
   * One change after the other. Each is made from the file as the one before it left it. `asked` can also be a function that
   * makes the change when its turn comes, or `undefined` when there is none.
   */
  function change(asked, stamp = open.stamp, seen = undefined) {
    last = last.then(async () => {
      const what = typeof asked === "function" ? await asked() : asked;
      if (!what) return;
      let refused = false;
      let told = false;
      const wanted = what.set?.row ?? what.remove_row?.row ?? what.paste?.row;
      const { stamp: from, row: now, rewrote } = along(stamp, wanted, undefined, what.set?.column);
      const place = what.remove_row ?? what.paste ?? (what.set?.row === null ? undefined : what.set);
      if (place && now === undefined) {
        // Whoever removes a row twice means it once.
        if (what.set) port.say(`The row was removed. You wrote: ${what.set.to}`);
        if (what.paste) port.say("The row was removed, so nothing was pasted.");
        return;
      }
      if (place) place.row = now;
      try {
        if (rewrote !== undefined && !place) what.set.was = { text: rewrote };
        else if (rewrote !== undefined) {
          // The person may not have seen their own last words there yet. What is in it now is theirs all the same.
          const there = await port.ask({ ask: "rows", table: open.table, first: now, count: 1 });
          // When somebody else saved the file since, the window refuses this, and that is said.
          what.set.was = there.stamp === from ? there.rows[0][what.set.column] : { text: rewrote };
        }
        if (what.set && wordsOf(what.set.was) === what.set.to) return;
        const answer = await port.ask({ ask: "change", change: what, stamp: from });
        steps(answer);
        if (answer.stamp !== from) ours.set(from, { to: answer.stamp, gone: what.remove_row?.row, set: what.set });
      } catch (problem) {
        refused = true;
        // Somebody who is typing in another cell by now isn't taken out of it.
        told = !!(field || ends);
        port.say(told && what.set ? `${problem.message} You wrote: ${what.set.to}` : problem.message);
      }
      await load();
      // Emptying a cell with Delete can simply be done again.
      if (!refused || !seen) return;
      // They can begin to type, or the file can close, at any moment until it is back in its field.
      const away = () => {
        if (!field && !ends) return false;
        if (!told) port.say(`This wasn't saved. You wrote: ${what.set.to}`);
        return true;
      };
      if (away()) return;
      let row = -1;
      for (let from; what.set.row !== null && from !== blocks; ) {
        // Again, when the file changed once more meanwhile.
        await loading;
        from = blocks;
        row = await findRow(seen.row, what.set.row);
      }
      if (away()) return;
      if (row === undefined || seen.names[what.set.column] !== columnNames()[what.set.column]) {
        // Writing it into a cell that only stands in the same place would be worse than typing it again.
        return port.say(`What you wrote has no clear place any more, because the rows changed: ${what.set.to}`);
      }
      pick(row, what.set.column);
      edit(what.set.to, true);
    });
    port.saving?.(last);
    return last;
  }

  /** How many changes can be taken back and done again. The reader has them. */
  function steps({ undo = 0, redo = 0 }) {
    button("undo").disabled = undo === 0;
    button("redo").disabled = redo === 0;
  }

  /** Takes the last change back, or does it again, after those that are still on their way. */
  function travel(back) {
    if (!open.changes) return;
    last = last.then(async () => {
      try {
        steps(await port.ask({ ask: "travel", back }));
      } catch (problem) {
        port.say(problem.message);
      }
      await load();
    });
    port.saving?.(last);
  }

  const columnNames = () => open.columns.map((column) => column.name);
  const rowAt = (row) => blocks.get(Math.floor(row / BLOCK))?.rows?.[row % BLOCK];

  /** Where the row `seen` is now, near where it was. `undefined`: it isn't there, or there are several like it. */
  async function findRow(seen, was) {
    if (!seen) return undefined;
    const wanted = JSON.stringify(seen);
    const near = [-1, 0, 1].map((step) => Math.floor(was / BLOCK) + step);
    const there = near.filter((block) => block >= 0 && block * BLOCK < open.count);
    await Promise.all(there.map((block) => rowsAt(block)));
    const found = there.flatMap((block) =>
      (blocks.get(block)?.rows ?? []).flatMap((row, at) => (JSON.stringify(row) === wanted ? [block * BLOCK + at] : [])),
    );
    return found.length === 1 ? found[0] : undefined;
  }

  function widen(event, at) {
    event.preventDefault();
    event.stopPropagation();
    const [start, width] = [event.clientX, widths[at]];
    held.add(at);
    const grip = event.target;
    grip.setPointerCapture(event.pointerId);
    grip.onpointermove = (event) => {
      widths[at] = Math.max(40, Math.min(1200, width + event.clientX - start));
      [names, ...tall.children].forEach((row) => (row.style.gridTemplateColumns = layout()));
      tall.style.width = names.style.width = `${widths.reduce((sum, width) => sum + width, number())}px`;
    };
    grip.onpointerup = () => (grip.onpointermove = null);
  }

  // The chart

  function fillControls() {
    const columns = open.columns.map((column) => column.name);
    const first = blocks.get(0)?.rows ?? [];
    const numbers = columns.filter((_, at) => first.some((row) => kindOf(row[at]) === "number"));
    const mine = kept[open.table] ?? {};
    const x = columns.includes(mine.x) ? mine.x : (columns.find((name) => !numbers.includes(name)) ?? columns[0]);
    const y = (mine.y ?? []).filter((name) => columns.includes(name));
    if (y.length === 0 && numbers.length) y.push(numbers.find((name) => name !== x) ?? numbers[0]);
    controls.x.replaceChildren(...columns.map((name) => new Option(name, name, false, name === x)));
    const dated = /^\d{4}-\d\d/.test(wordsOf(first[0]?.[columns.indexOf(x)] ?? "null"));
    controls.form.value = mine.form ?? (dated ? "line" : "bars");
    controls.how.value = mine.how ?? (y.length ? "sum" : "count");
    const ys = find(".ys");
    ys.replaceChildren(...[0, 1, 2].map((at) => {
      const one = make("select");
      one.setAttribute("aria-label", at ? `Column ${at + 1} of numbers` : "Column of numbers");
      one.replaceChildren(...(at ? [new Option("+ column", "")] : []), ...columns.map((name) => new Option(name, name, false, name === y[at])));
      return one;
    }));
    showControls();
  }

  function showControls() {
    const dots = controls.form.value === "dots";
    controls.how.hidden = dots;
    const ys = [...find(".ys").children];
    const counts = !dots && controls.how.value === "count";
    ys.forEach((one, at) => (one.hidden = counts || (at > 0 && !ys[at - 1].value)));
    find(".by").textContent = controls.form.value === "bars" ? "by" : "along";
  }

  const wanted = () => ({
    form: controls.form.value,
    x: controls.x.value,
    y: [...new Set([...find(".ys").children].map((one) => one.value).filter(Boolean))],
    how: controls.how.value,
  });

  let asked = 0;
  let answered;
  async function chart() {
    const mine = ++asked;
    const chart = wanted();
    drawn.setAttribute("aria-busy", "true");
    try {
      answered = { answer: await port.ask({ ask: "chart", table: open.table, chart }), chart };
    } catch (problem) {
      answered = { problem: problem.message };
    }
    if (mine !== asked) return;
    drawn.removeAttribute("aria-busy");
    redraw();
  }

  function redraw() {
    if (!answered || find(".chart").hidden) return;
    if (answered.problem) return drawn.replaceChildren(make("p", "none", answered.problem));
    draw(drawn, answered.answer, answered.chart, drawn.clientWidth, drawn.clientHeight);
  }

  function showChart(on) {
    find(".chart").hidden = !on;
    button("chart").setAttribute("aria-pressed", on);
    if (on) chart();
    paint();
  }

  const keep = () => {
    kept[open.table] = { ...wanted(), open: !find(".chart").hidden };
    port.keep(kept);
  };

  controls.onsubmit = (event) => event.preventDefault();
  controls.onchange = () => {
    showControls();
    keep();
    chart();
  };
  button("chart").onclick = () => {
    showChart(find(".chart").hidden);
    keep();
  };
  button("table").onchange = async (event) => {
    picked = undefined;
    table.scrollTop = table.scrollLeft = 0;
    await load(event.target.value);
    showChart(kept[open.table]?.open ?? false);
  };
  button("row").onclick = async () => {
    await change("add_row");
    pick(open.count - 1, 0);
  };
  button("column").onclick = async () => {
    const names = open.columns.map((column) => column.name);
    let at = names.length + 1;
    while (names.includes(`Column ${at}`)) at++;
    await change({ add_column: { name: `Column ${at}` } });
    if (!open.columns.length) return;
    pick(-1, open.columns.length - 1);
    edit();
  };
  button("remove").onclick = () => {
    change({ remove_row: { row: picked.row } });
    table.focus({ preventScroll: true });
  };
  // The picked cell keeps the keyboard, so that the next key goes on there.
  for (const what of ["undo", "redo"]) {
    button(what).onclick = () => {
      travel(what === "undo");
      table.focus({ preventScroll: true });
    };
  }
  // On the whole page: a button that was just pressed and is gray now has the keyboard no more, and neither has anything else.
  document.addEventListener("keydown", (event) => {
    const key = event.key.toLowerCase();
    // A field has steps of its own.
    if (!["z", "y"].includes(key) || !(event.ctrlKey || event.metaKey) || event.target.localName === "textarea") return;
    event.preventDefault();
    travel(key === "z" && !event.shiftKey);
  });
  button("comment").onclick = () => {
    const column = open.columns[picked.column].name;
    const where = picked.row < 0 ? `Column "${column}"` : `Row ${picked.row + 1}, "${column}"`;
    commented = open.table ? `${where} in "${open.table}"` : where;
    bar.hidden = false;
    bar.querySelector("textarea").focus();
  };
  /** What the comment is on that is being typed. */
  let commented;
  /** Hands it to the text box, where it waits for the person to send it. */
  function sendComment() {
    const about = commented;
    bar.hidden = true;
    handOver(bar.querySelector("textarea"), async (text) => {
      const arrived = await port.comment({ lines: undefined, about, text });
      if (!arrived) bar.hidden = false;
      return arrived;
    });
  }
  bar.onsubmit = (event) => {
    event.preventDefault();
    sendComment();
    table.focus();
  };
  bar.onkeydown = (event) => {
    event.stopPropagation();
    if (event.key === "Escape") bar.hidden = true;
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      bar.requestSubmit();
    }
  };

  const place_ = (event) => event.target.closest("[data-row]")?.dataset;
  table.addEventListener("mousedown", (event) => {
    const at = place_(event);
    if (at && event.target !== field && event.target.localName !== "i") pick(Number(at.row), Number(at.column));
  });
  table.addEventListener("dblclick", (event) => {
    if (place_(event) && !field) edit();
  });
  table.addEventListener("keydown", (event) => {
    if (field || !picked || event.isComposing) return;
    const page = Math.floor(visible() / ROW) - 1;
    const step = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1], PageUp: [-page, 0],
      PageDown: [page, 0], Tab: [0, event.shiftKey ? -1 : 1] }[event.key];
    const control = event.ctrlKey || event.metaKey;
    if (step && !(event.key === "Tab" && picked.column + step[1] !== Math.max(0, Math.min(open.columns.length - 1, picked.column + step[1])))) {
      event.preventDefault();
      pick(picked.row + step[0], picked.column + step[1]);
    } else if (control && event.key === "Home") pick(0, 0);
    else if (control && event.key === "End") pick(open.count - 1, picked.column);
    else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      pick(picked.row, event.key === "Home" ? 0 : open.columns.length - 1);
    }
    else if (control && event.key.toLowerCase() === "c") navigator.clipboard?.writeText(copied(shownText()));
    else if (control && event.key.toLowerCase() === "x") {
      navigator.clipboard?.writeText(copied(shownText())).then(empty, () => port.say("The cell couldn't be copied, so it stays."));
    }
    // It would mark the words on the buttons too. One cell is picked at a time.
    else if (control && event.key.toLowerCase() === "a") event.preventDefault();
    else if (event.key === "Enter" || event.key === "F2") {
      event.preventDefault();
      begin();
    } else if (event.key === "Delete" || event.key === "Backspace") {
      empty();
    } else if (event.key.length === 1 && !control && !event.altKey) {
      event.preventDefault();
      begin(event.key);
    }
  });
  /** Empties the picked cell. */
  function empty() {
    if (!open.changes || !picked || picked.row < 0) return;
    const at = here();
    if (at.cell === undefined || kindOf(at.cell) !== "odd") put(at, "", false);
  }
  table.addEventListener("paste", (event) => {
    // A field takes the words itself.
    if (field || !picked) return;
    event.preventDefault();
    const text = event.clipboardData.getData("text/plain");
    if (!text) return port.say("Only text and cells can be pasted into a table.");
    if (!open.changes) return port.say("This table can't be changed here. Ask the agent.");
    const rows = cellsOf(text);
    const at = here();
    if (rows.length === 1 && rows[0].length === 1) return put(at, rows[0][0]);
    if (at.row < 0) return port.say("Pick a cell below the names to paste several cells.");
    change({ paste: { row: at.row, column: at.column, rows } }, at.stamp);
  });
  const shownText = () =>
    picked.row < 0 ? open.columns[picked.column].name : wordsOf(cellAt(picked.row, picked.column) ?? "null");
  table.addEventListener("scroll", () => {
    if (field) return;
    paint();
  });
  new ResizeObserver(() => {
    paint();
    redraw();
  }).observe(root);

  const ready = load().then(() => showChart(kept[open.table]?.open ?? false));
  return {
    ready,
    /** The file may have changed. A cell that is being typed in stays open. */
    changed: () => (field ? undefined : load()),
    /** Is ready for the keyboard, in the first cell when none was picked. */
    async begin() {
      await ready;
      if (field || !bar.hidden) return;
      if (!picked && open.columns.length) pick(open.count ? 0 : -1, 0);
      table.focus({ preventScroll: true });
    },
    async finish() {
      ends = true;
      if (field) endField();
      sendComment();
      await last;
      ends = false;
    },
  };
}
