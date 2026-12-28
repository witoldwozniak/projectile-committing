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
| Data | `.csv`, `.tsv`, `.jsonl`, `.ndjson`, and `.sqlite`, `.sqlite3`, `.db` to look at. Also `.json`, when the user asks for it | Changes cells, rows and columns, draws charts, comments | `web/data/` |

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
- refuses when the file isn't the one that the user saw any more, and then their change stays on the screen. In Data it
  goes back into its own row, and when that isn't clear any more, into none.

Two changes at once are therefore not brought together there: the later one is refused, and the user sends it again.
CSV and JSON can be changed up to 8 MB. Data can't undo a change yet.

A database is opened for reading only, without trusting what it defines, and no file is made beside it. One that a crash
left with its log is read from a private copy, up to 1 GB. No value may be
larger than 64 MB. Each query has 5 seconds, because without a write-ahead log another program that writes waits that long.

## What an agent wrote can't reach out

Slides and Design show a copy of the file without scripts, frames, templates and anything that loads, in a frame that
can't run scripts, under a policy that lets nothing load. The file itself keeps all of it: a changed text goes to its exact
place in the source (`web/slides/paper.js`). Links on the page lead nowhere. Ctrl and a click hands the address to the
window, and `src/parts.rs` lets only the web, mail and files of the project through. It looks at the words of the link
only. **Whoever carries out `Host::follow` has to check that the file is in the project**, because a file there can be a
link to one elsewhere. A PDF keeps only links to the web and mail, so that it doesn't say where the page was.
`web/slides/misbehaving.js` has a file that tries everything.

## Baku

[Baku](https://github.com/anomalyco/baku) is GPL and a program of its own, which the user installs. `src/builds.rs`
calls its command `ba`, tried with 0.7.5. Tests use `src/builds/stand-in.py`, and one of them compares its answers with
those of the real Baku in `src/builds/recorded.json`. Three more tests need the real one, and `src/builds/tests.rs` says
how to run them. `PROJECTILE_BAKU` names another program than `ba`. Each build that is shown has a session of its own in
Baku, apart from those of the agents, so what an agent hasn't saved isn't shown.

Nothing that a build carries runs when it is opened with `--run_scripts false`, which is always sent. This was shown for
Baku 0.7.5: files whose Python text blocks, handlers and drivers run in Blender 5.3.0 ran none of them there. A script
in JavaScript, the only language that Baku runs, ran only with `true`. It is the same for what a build links from a
library. With another version, the page says once that it wasn't checked. Try it again with the scripts in the
description of pull request 12 before `CHECKED` in `src/builds.rs` is changed. Not tried: Freestyle and shader scripts,
and files that are broken on purpose.

A library that a build links is read from wherever its path leads, also outside the project.

Baku ends a session by itself after a while, and the next call starts one with a scene of Baku's own. That must never be
shown as the user's build or saved over it. So before a file is replaced, `Build::change` looks at things that don't
depend on each other: whether the session says that it has this file, whether its objects are those that were read from
the file, and whether the changed one stood where it was read and stands in the end where the script left it. If not,
the file is opened again and the change made once more. If that doesn't help, nothing is written, and the change is kept
as words beside the file, such as `chair (your change).txt`.

An object that an animation or a driver holds can't be changed, and the user is told so. A turn is shown and changed as
angles around X, Y and Z, whichever way the object itself says it. After the user turned it, it says it that way too.
When Baku ever lists fewer objects than there are, the build can only be looked at. It listed all of 6,000.

The last 10 versions, up to 1 GB, are kept while the build is open, and "Undo" puts them back one by one, until somebody
else has saved the file. They are in the app's cache folder on the disk (`src/builds/versions.rs`), such as
`~/.cache/projectile-committing/builds`. What a crash leaves there goes when a build is changed the next time. When a
version doesn't fit, nothing is changed.

An agent that saves a build it opened earlier writes over what the user changed since, and Baku says nothing. While the
build is open here, this is noticed: when something that the user changed is again exactly what it was before, their
version is kept beside the file, such as `chair (yours).blend`, and they are told. It isn't noticed while the build is
closed.

## Comments

A comment goes to the text box of the conversation whose display the file was last drawn on (`view`), wherever the user is
by then. The page empties its field only once the window says that the comment is there. When that conversation is gone, the
user gets a message with all of the comment's words, and they stay in the field too. While an agent rewrites the
file, a comment that is being typed stays open.

## Both changed the same

In Slides and Design, changes by the user and by somebody else come together line by line. When both changed the same lines,
the user keeps one of the two files as a whole: "Keep mine" also takes away what the other one changed elsewhere in it.

## Closing

A page is asked to finish before its file is closed (`Editor.finish` in `web/frame.ts`). It saves an open field, and a
comment that was typed and not sent goes to the text box as a draft. Data and 3D Builds get 10 seconds for that, the others
5. When something is still open after that, the file comes back, and the user decides. When its page is gone, they are told
that it is lost. When the page itself is left, there is no time for an answer, and browsers send at most 64 KB. For a
larger file the browser asks the person to stay.
