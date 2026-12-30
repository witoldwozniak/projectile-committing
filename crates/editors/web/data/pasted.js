// What was copied as text, in rows and cells.

/** `cell` as spreadsheets copy it, so that it is one cell again where it is pasted. */
export function copied(cell) {
  return /[\t\n\r]/.test(cell) ? `"${cell.replaceAll('"', '""')}"` : cell;
}

/** Spreadsheets put a tab between two cells and a line end behind each row. A cell that has one of these inside stands in
 * quotation marks, and those inside it are doubled. */
export function cellsOf(text) {
  // No file can have this sign, and it can't be seen.
  const clean = text.replaceAll("\0", "").replace(/\r\n?/g, "\n");
  // One cell, as it is: words that somebody copied elsewhere can begin with a quotation mark.
  if (!/[\t\n]/.test(clean)) return [[clean]];
  const rows = [[]];
  let at = 0;
  while (at < clean.length) {
    const quoted = /"((?:[^"]|"")*)"(?=[\t\n]|$)/y;
    quoted.lastIndex = at;
    const plain = /[^\t\n]*/y;
    plain.lastIndex = at;
    const found = quoted.exec(clean);
    rows.at(-1).push(found ? found[1].replaceAll('""', '"') : plain.exec(clean)[0]);
    at = found ? quoted.lastIndex : plain.lastIndex;
    const between = clean[at++];
    // What stands behind the last tab is a cell too.
    if (between === "\t" && at === clean.length) rows.at(-1).push("");
    if (between === "\n" && at < clean.length) rows.push([]);
  }
  return rows;
}
