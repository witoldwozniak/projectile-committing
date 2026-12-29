// 3D Builds: pictures of a Blender file, which Baku takes from wherever the user looks. Turning the model asks for a new
// picture. Until it comes, the frames around the objects turn with the pointer.

import { handOver } from "../slides/comment.js";

const WIDE = 35;
const LOOKS = { Front: [-90, 0], Right: [0, 0], Top: [-90, 90], Corner: [-50, 25] };
const RAD = Math.PI / 180;

const add = (a, b, by = 1) => a.map((one, at) => one + b[at] * by);
const dot = (a, b) => a.reduce((sum, one, at) => sum + one * b[at], 0);
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const long = (a) => Math.hypot(...a);
const unit = (a) => a.map((one) => one / long(a));

/** Where the picture is taken from, for `src/builds.rs`. Angles are in degrees: around, and up from the ground. */
export function viewOf({ around, up, far, target }) {
  const [a, b] = [around * RAD, up * RAD];
  const away = [Math.cos(b) * Math.cos(a), Math.cos(b) * Math.sin(a), Math.sin(b)];
  // Seen from right above, "up" is where the back of the model is.
  const top = [-Math.sin(b) * Math.cos(a), -Math.sin(b) * Math.sin(a), Math.cos(b)];
  return { location: add(target, away, far), target, up: top, fov_v: WIDE };
}

/** Where a point of the model is in a picture of `width` by `height`, or `undefined` when it is behind the viewer. */
export function project(view, point, width, height) {
  const ahead = unit(add(view.target, view.location, -1));
  const right = unit(cross(ahead, view.up));
  const up = cross(right, ahead);
  const from = add(point, view.location, -1);
  const deep = dot(from, ahead);
  if (deep <= 0.01) return undefined;
  const scale = height / 2 / Math.tan((view.fov_v / 2) * RAD) / deep;
  return [width / 2 + dot(from, right) * scale, height / 2 - dot(from, up) * scale, deep];
}

const corners = ({ min, max }) => [0, 1, 2, 3, 4, 5, 6, 7].map((at) => [0, 1, 2].map((axis) => ((at >> axis) & 1 ? max : min)[axis]));

export function builds(root, port) {
  root.innerHTML = `
    <header>
      <span class="looks" role="group" aria-label="Look from"></span>
      <button data-do="fit">Fit</button>
      <button data-do="light" aria-pressed="false">Own lights</button>
      <button data-do="undo" disabled>Undo</button>
      <span class="gap"></span><span class="where" role="status"></span>
    </header>
    <main>
      <div class="stage" tabindex="0" role="application" aria-label="The build. Drag to turn it, scroll to come closer.">
        <img alt="" draggable="false"><svg><path></path></svg></div>
      <aside>
        <ul aria-label="Objects"></ul>
        <form class="object" hidden>
          <label>Name<input name="name" autocomplete="off"></label>
          <fieldset data-of="location"><legend>Place</legend></fieldset>
          <fieldset data-of="rotation"><legend>Turn, in degrees</legend></fieldset>
          <fieldset data-of="scale"><legend>Size</legend></fieldset>
          <button type="button" data-do="remove">Remove</button>
          <label>Comment<textarea name="comment" rows="2" placeholder="What should change here?"></textarea></label>
          <button type="button" data-do="comment">Add to message</button>
          <button hidden></button>
        </form>
      </aside>
    </main>`;
  const find = (what) => root.querySelector(what);
  const button = (what) => find(`[data-do=${what}]`);
  const [stage, image, frame, list, form] = [".stage", "img", "svg path", "ul", "form.object"].map(find);

  let objects = [];
  let stamp = "";
  let picked;
  let own = port.kept?.own ?? false;
  let eye = port.kept?.eye;

  for (const [name, [around, up]] of Object.entries(LOOKS)) {
    const one = document.createElement("button");
    one.textContent = name;
    one.onclick = () => turn({ around, up });
    find(".looks").append(one);
  }
  for (const set of form.querySelectorAll("fieldset")) {
    for (const axis of ["X", "Y", "Z"]) {
      const one = document.createElement("input");
      one.type = "number";
      one.step = "any";
      one.setAttribute("aria-label", `${set.firstChild.textContent} ${axis}`);
      set.append(one);
    }
  }

  // Looking

  function fit() {
    const seen = objects.filter((one) => one.bounds && !one.hidden);
    const all = seen.flatMap((one) => [one.bounds.min, one.bounds.max]);
    if (!all.length) all.push([-1, -1, -1], [1, 1, 1]);
    const [min, max] = [Math.min, Math.max].map((pick) => [0, 1, 2].map((axis) => pick(...all.map((one) => one[axis]))));
    const target = min.map((one, axis) => (one + max[axis]) / 2);
    const size = Math.max(0.01, long(add(max, min, -1)) / 2);
    const narrow = Math.min(1, stage.clientWidth / Math.max(1, stage.clientHeight));
    const [around, up] = eye ? [eye.around, eye.up] : LOOKS.Corner;
    eye = { around, up, target, far: (size * 1.1) / Math.sin((WIDE / 2) * RAD) / narrow };
  }

  let wanted = 0;
  let busy = false;
  /** How many changes aren't saved yet. They go before pictures, which can take seconds. */
  let saving = 0;
  /** One picture at a time: while Baku draws, only the last place that was looked from is remembered. */
  async function picture() {
    const mine = ++wanted;
    outline();
    if (busy || saving || !eye) return;
    busy = true;
    stage.setAttribute("aria-busy", "true");
    const sharp = devicePixelRatio || 1;
    const [width, height] = [stage.clientWidth, stage.clientHeight];
    const view = viewOf(eye);
    try {
      const answer = await port.ask({
        ask: "picture", view, light: own ? "own" : "plain",
        width: Math.round(width * sharp), height: Math.round(height * sharp),
      });
      image.src = answer.picture;
      image.alt = `A picture of ${objects.length} objects`;
      find(".where").textContent = answer.slow ? "Drawn without a graphics card, so it takes longer" : "";
      // While the pointer goes on, the frames show where the model is by now.
      if (mine === wanted) root.classList.remove("moves");
      if (answer.stamp !== stamp) load();
    } catch (problem) {
      port.say(problem.message);
    }
    busy = false;
    stage.removeAttribute("aria-busy");
    if (mine < wanted) picture();
    else outline();
  }

  let rest;
  function turn(change) {
    eye = { ...eye, ...change };
    eye.up = Math.max(-90, Math.min(90, eye.up));
    root.classList.add("moves");
    picture();
    clearTimeout(rest);
    rest = setTimeout(keep, 500);
  }
  const keep = () => port.keep({ eye, own });

  /** A frame around the object that is picked, and around all of them while the model turns. */
  function outline() {
    if (!eye) return;
    const view = viewOf(eye);
    const [width, height] = [stage.clientWidth, stage.clientHeight];
    let d = "";
    for (const one of objects) {
      if (!one.bounds || one.hidden || (one.name !== picked && !root.classList.contains("moves"))) continue;
      const at = corners(one.bounds).map((point) => project(view, point, width, height));
      for (let from = 0; from < 8; from++) {
        for (const axis of [1, 2, 4]) {
          if (from & axis || !at[from] || !at[from | axis]) continue;
          const [a, b] = [at[from], at[from | axis]];
          d += `M${a[0].toFixed(1)},${a[1].toFixed(1)}L${b[0].toFixed(1)},${b[1].toFixed(1)}`;
        }
      }
    }
    frame.setAttribute("d", d);
  }

  /** The nearest object whose frame is under the pointer. The smaller one wins inside a larger one. */
  function under(x, y) {
    const view = viewOf(eye);
    let best;
    for (const one of objects) {
      if (!one.bounds || one.hidden) continue;
      const at = corners(one.bounds).map((point) => project(view, point, stage.clientWidth, stage.clientHeight));
      if (at.some((point) => !point)) continue;
      const [xs, ys] = [at.map((point) => point[0]), at.map((point) => point[1])];
      const [left, right, top, bottom] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
      if (x < left || x > right || y < top || y > bottom) continue;
      const size = (right - left) * (bottom - top);
      if (!best || size < best.size) best = { size, name: one.name };
    }
    return best?.name;
  }

  let hold;
  stage.addEventListener("pointerdown", (event) => {
    if (!eye) return;
    stage.setPointerCapture(event.pointerId);
    hold = { x: event.clientX, y: event.clientY, eye, moves: event.button !== 0 || event.shiftKey, far: 0 };
  });
  stage.addEventListener("pointermove", (event) => {
    if (!hold) return;
    const [x, y] = [event.clientX - hold.x, event.clientY - hold.y];
    hold.far = Math.max(hold.far, Math.hypot(x, y));
    if (hold.far < 4) return;
    if (!hold.moves) return turn({ around: hold.eye.around - x * 0.4, up: hold.eye.up + y * 0.4 });
    const view = viewOf(hold.eye);
    const right = unit(cross(add(view.target, view.location, -1), view.up));
    const step = (2 * hold.eye.far * Math.tan((WIDE / 2) * RAD)) / stage.clientHeight;
    turn({ target: add(add(hold.eye.target, right, -x * step), view.up, y * step) });
  });
  const release = (event) => {
    if (hold && hold.far < 4 && event.type === "pointerup") {
      const area = stage.getBoundingClientRect();
      pick(under(event.clientX - area.left, event.clientY - area.top));
    }
    hold = undefined;
  };
  stage.addEventListener("pointerup", release);
  stage.addEventListener("pointercancel", release);
  stage.addEventListener("contextmenu", (event) => event.preventDefault());
  stage.addEventListener("wheel", (event) => {
    event.preventDefault();
    if (eye) turn({ far: Math.max(0.01, eye.far * Math.exp(event.deltaY * 0.001)) });
  }, { passive: false });
  stage.addEventListener("keydown", (event) => {
    const step = { ArrowLeft: [-15, 0], ArrowRight: [15, 0], ArrowUp: [0, 15], ArrowDown: [0, -15] }[event.key];
    if (step && eye) turn({ around: eye.around + step[0], up: eye.up + step[1] });
    else if ((event.key === "+" || event.key === "-") && eye) turn({ far: eye.far * (event.key === "+" ? 0.85 : 1.18) });
    else if (event.key === "Escape") pick(undefined);
    else return;
    event.preventDefault();
  });
  button("fit").onclick = () => {
    fit();
    turn({});
  };
  button("light").onclick = () => {
    own = !own;
    button("light").setAttribute("aria-pressed", own);
    keep();
    picture();
  };
  button("light").setAttribute("aria-pressed", own);
  new ResizeObserver(() => eye && picture()).observe(stage);

  // Changing

  const round = (value) => Number(value.toFixed(3));

  function pick(name) {
    // A comment that isn't sent yet is on the object that it was typed for.
    if (name !== picked) sendComment();
    picked = objects.some((one) => one.name === name) ? name : undefined;
    list.querySelectorAll("button").forEach((one) => one.toggleAttribute("aria-current", one.textContent === picked));
    fill();
    outline();
  }

  function fill(all = false) {
    const one = objects.find((one) => one.name === picked);
    form.hidden = !one;
    if (!one) return;
    // What somebody is typing stays.
    const put = (field, value) => (all || field !== document.activeElement) && (field.value = value);
    put(form.name, one.name);
    for (const set of form.querySelectorAll("fieldset")) {
      const by = set.dataset.of === "rotation" ? 1 / RAD : 1;
      set.querySelectorAll("input").forEach((field, axis) => put(field, round(one[set.dataset.of][axis] * by)));
    }
  }

  let last = Promise.resolve();
  /** What an object that got another name was called before. */
  const renamed = new Map();
  function change(what) {
    const before = picked;
    saving++;
    last = last.then(async () => {
      let object = before;
      while (renamed.has(object)) object = renamed.get(object);
      try {
        // It has this name by now.
        if (what.name === object) return pick(picked);
        take(await port.ask({ ask: "change", change: { object, ...what }, stamp }));
        renamed.delete(what.name);
        if (what.name) renamed.set(object, what.name);
        if (what.name && picked === object) picked = what.name;
        pick(picked);
      } catch (problem) {
        port.say(problem.message);
        await load();
        // What was refused stays in its fields, to be sent again.
        if (form.hidden || picked !== object) return;
        // Unless somebody types there again.
        const put = (field, value) => field !== document.activeElement && (field.value = value);
        if (what.name) put(form.name, what.name);
        for (const set of form.querySelectorAll("fieldset")) {
          const by = set.dataset.of === "rotation" ? 1 / RAD : 1;
          const mine = what[set.dataset.of];
          set.querySelectorAll("input").forEach((field, axis) => {
            if (typeof mine?.[axis] === "number") put(field, round(mine[axis] * by));
          });
        }
      } finally {
        saving--;
        picture();
      }
    });
    port.saving?.(last);
    return last;
  }

  /** Puts the file back as it was before the last change. */
  function undo() {
    saving++;
    last = last.then(async () => {
      try {
        take(await port.ask({ ask: "undo", stamp }));
        // They have their earlier names again.
        const name = [...renamed].find(([, now]) => now === picked)?.[0];
        renamed.clear();
        pick(objects.some((one) => one.name === picked) ? picked : name);
      } catch (problem) {
        port.say(problem.message);
        await load();
      } finally {
        saving--;
        picture();
      }
    });
    port.saving?.(last);
  }
  button("undo").onclick = undo;
  root.addEventListener("keydown", (event) => {
    // A field has an undo of its own.
    if (event.target.closest("input, textarea") || event.shiftKey || !(event.ctrlKey || event.metaKey)) return;
    if (event.key.toLowerCase() !== "z" || button("undo").disabled) return;
    event.preventDefault();
    undo();
  });

  form.name.onchange = () => {
    const name = form.name.value.trim();
    // While a change is on its way, this can be the way back.
    if (!name || (name === picked && !saving)) return fill(true);
    if (name !== picked && objects.some((one) => one.name === name)) {
      port.say(`There is another object called "${name}".`);
      return fill(true);
    }
    change({ name });
  };
  form.querySelectorAll("fieldset").forEach((set) => {
    set.onchange = (event) => {
      const by = set.dataset.of === "rotation" ? RAD : 1;
      const axis = [...set.querySelectorAll("input")].indexOf(event.target);
      if (!Number.isFinite(event.target.valueAsNumber)) return fill(true);
      // Only this one: the others can have more digits than their fields show, or be on their way.
      const values = [null, null, null];
      values[axis] = event.target.valueAsNumber * by;
      change({ [set.dataset.of]: values });
    };
  });
  form.onsubmit = (event) => {
    event.preventDefault();
    document.activeElement?.blur();
  };
  button("remove").onclick = () => change({ remove: true });
  /** Hands what was typed as a comment to the text box, where it waits for the person to send it. */
  function sendComment() {
    const about = objects.some((one) => one.name === picked) ? seen() : commented;
    handOver(form.comment, (text) => port.comment({ lines: undefined, about, text }));
  }
  const seen = () => {
    const { around, up } = eye;
    return `Object "${picked}", seen from ${Math.round(((around % 360) + 360) % 360)}° around and ${Math.round(up)}° up`;
  };
  /** What the comment is on. An agent can take the object away while somebody types. */
  let commented;
  form.comment.oninput = () => {
    if (objects.some((one) => one.name === picked)) commented = seen();
  };
  button("comment").onclick = sendComment;

  function take(answer) {
    ({ objects, stamp } = answer);
    button("undo").disabled = !answer.undo;
    if (answer.say) port.say(answer.say);
    list.replaceChildren(...objects.map((one) => {
      const [row, name] = [document.createElement("li"), document.createElement("button")];
      name.textContent = one.name;
      name.title = one.type.toLowerCase();
      name.onclick = () => pick(one.name);
      row.append(name);
      return row;
    }));
  }

  /** The file as it is now, from the user, an agent or anyone else. */
  async function load() {
    try {
      take(await port.ask({ ask: "open" }));
    } catch (problem) {
      return port.say(problem.message);
    }
    // What is being typed stays.
    if (!form.contains(document.activeElement)) pick(picked);
    if (!eye) fit();
    await picture();
  }

  /** The page is about to go. Leaving a field saves it. */
  function finish() {
    document.activeElement?.blur();
    sendComment();
    return last;
  }

  return { ready: load(), changed: () => last.then(load), finish };
}
