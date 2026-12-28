// Comments that somebody types on a page. Slides, Design, Data and 3D Builds share this.

const passing = new WeakMap();

/**
 * Hands what is typed in `field` on with `pass(text)`, and empties the field once it has arrived. Returns whether it did.
 * What the window doesn't take stays in the field.
 */
export function handOver(field, pass) {
  const text = field.value.trim();
  if (!text) return Promise.resolve(true);
  // These words are on their way: they don't go twice.
  if (passing.get(field)?.text === text) return passing.get(field).done;
  const done = (async () => {
    const arrived = await pass(text);
    passing.delete(field);
    if (arrived && field.value.trim() === text) field.value = "";
    return arrived;
  })();
  passing.set(field, { text, done });
  return done;
}
