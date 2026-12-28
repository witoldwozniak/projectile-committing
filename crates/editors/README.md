# Editors

Files that the user and the agents make and change together on the display. `src/lib.rs` has the interface that every
editor implements, `src/frame.rs` what all have in common, and `web/` the pages of those that run in a browser.

| Editor | Its files | What the user does | Its view |
|---|---|---|---|
| Docs | `.md`, `.markdown` | Writes | Rune |
| Whiteboard | `.excalidraw`, `.excalidraw.json` | Draws | Excalidraw |
| Sheets | `.sheet.json`, `.univer.json` | Fills cells, writes formulas | Univer |
| Slides | `.slides.html`, HTML in which each `<section>` is a slide of 1280 by 720 | Changes texts, adds and removes slides, comments, presents, exports a PDF | `web/slides/` |
| Design | `.design.html`, one HTML page | Changes texts, comments, looks at it at three widths | `web/design/` |
| 3D Builds | `.blend` | Turns it, renames, moves, turns, resizes and removes objects, comments | `web/builds/`, with pictures from Baku |
| Data | `.csv`, `.tsv`, `.json`, `.jsonl`, `.ndjson`, and `.sqlite`, `.sqlite3`, `.db` to look at | Changes cells, rows and columns, draws charts, comments | `web/data/` |

An agent makes and changes all of them with its file tools alone, except builds, which it makes with Baku. Every editor
shows what an agent changed as soon as the file is written.

## Two ways to a file

Docs, Whiteboard, Slides and Design read the whole text of a file and write it with `types::Command::Write`. `File` brings
two changes at once together, or asks.

Data and 3D Builds don't (`Editor::answers`). A table can be larger than the memory, a database and a build aren't text,
and `Command::Write` needs the version that comes with reading all of the file, which would be once for every cell. So
their pages ask a program beside the window for just what they show, and it writes the file by itself. This works only for
files on this computer. `src/replace.rs` is the only place that writes, and it

- touches only the file that was opened, by its real path, also when that is a link;
- writes the new one beside it and puts it in place in one step, so nobody reads half of it;
- refuses when the file isn't the one that the user saw any more, and then their change stays on the screen.

Two changes at once are therefore not brought together there: the later one is refused, and the user sends it again.
CSV and JSON can be changed up to 8 MB. A database is opened for reading only, and each query has 20 seconds.

## What an agent wrote can't reach out

Slides and Design show a copy of the file without scripts, frames, templates and anything that loads, in a frame that
can't run scripts, under a policy that lets nothing load. The file itself keeps all of it: a changed text goes to its exact
place in the source (`web/slides/paper.js`). Links on the page lead nowhere. Ctrl and a click hands the address to the
window, and `src/parts.rs` lets only the web, mail and files by their place beside this one through.
`web/slides/misbehaving.js` has a file that tries everything.

## Baku

[Baku](https://github.com/anomalyco/baku) is GPL and a program of its own, which the user installs. `src/builds.rs` calls
its command `ba`, tried with 0.7.5. Tests use `src/builds/stand-in.py`. `PROJECTILE_BAKU` names another program than `ba`.
Each build that is shown has a session of its own in Baku, apart from those of the agents, so what an agent hasn't saved
isn't shown, and an agent that saves a build it opened earlier writes over what the user changed since.
