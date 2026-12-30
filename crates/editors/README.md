# Editors

Files that the user and the agents make and change together on the display. `src/lib.rs` has the interface that every
editor implements, `src/frame.rs` what all have in common, and `web/` the pages of those that run in a browser.

| Editor | Its files | What the user does | Its view |
|---|---|---|---|
| Docs | `.md`, `.markdown` | Writes | Rune |
| Whiteboard | `.excalidraw`, `.excalidraw.json` | Draws | Excalidraw |
| Sheets | `.sheet.json`, `.univer.json` | Fills cells, writes formulas | Univer |
| Slides | `.slides.html`, HTML in which each `<section>` is a slide of 1280 by 720 | Changes texts, adds and removes slides, comments, presents on the whole screen, exports a PDF | `web/slides/` |
| Design | `.design.html`, one HTML page | Changes texts, comments, looks at it at three widths | `web/design/` |
| 3D Builds | `.blend` | Turns it, renames, moves, turns, resizes and removes objects, comments | `web/builds/`, with pictures from Baku |
| Data | `.csv`, `.tsv`, `.jsonl`, `.ndjson`, and `.sqlite`, `.sqlite3`, `.db` to look at. Also `.json`, when the user asks for it | Changes cells, rows and columns, draws charts, comments | `web/data/` |

An agent makes and changes all of them with its file tools alone, except builds, which it makes with Baku. Every editor
shows what an agent changed as soon as the file is written.

## On the display

`crates/app/src/parts/display/editors.rs` opens a file here when it is on screen, and closes it when no display has it any
more. A display that isn't loaded may still have it, so until it is, nothing of its folder is closed. A file that is a link
to one outside of the project isn't opened. Lines that an agent names are marked in a document until the user writes. A
`.json` file is text first, and a button above it opens a list of objects as a table.

**A new file** comes from a tile under "Make something new", on an empty display or behind "+". It goes to `.projectile/new/` in the folder of the conversation, because the
server and the display hand out nothing from outside of it. A `.gitignore` in there holds `*`, so Git sees neither the
folder nor itself: in every clone and worktree, in a folder that becomes a repository later, and without a change to
anything of the user's. Each worktree is a folder of its own and has its own. When the folder is on this computer, the system
makes the file and refuses a second one of the same name, so two windows never get the same. A server elsewhere looks first
and then writes, so there two windows could, if both ask in the same moment. Baku makes a new build by itself, in the
same folder.

**What becomes of it:** a new file goes to the trash when its conversation is deleted or put away. The display then says
which files went, where they are and for how long, until the user clicks "OK". A week after that they are deleted, and never
before anybody was told. Right before, the trash looks once more whether the conversation goes on or something needs the
file, and puts it back then. When it can't find out, the week begins anew. A file doesn't go while another conversation shows it, or while an issue or a report of its project has its
path in it: it isn't moved then, so the link goes on working, and the list under "+" says what it stays for. Only out of a
worktree it moves, to the same place in the project's main folder, because worktrees are removed. While the tracker can't be asked, nothing goes to the trash. A
conversation has a display before its first message, and OpenCode doesn't know of it until then. Such a file goes when nobody
has changed it for a week.

"Keep" above the editor moves the file into the project's folder, once its page has finished and all is saved. Its editor
is out of sight from the click until the file is there, because what is typed meanwhile would miss it. When the
server doesn't answer in time, the window looks among the new files until it knows whether it was moved. And
`canvas_keep` does it for an agent. The file opens anew in its new place, so what was done before can't be undone there any
more. "Temporary files" under "+" lists the new files of the folder, which no search finds, and what
is in the trash. A click opens one, or takes it back. The display's plugin does all of this
(`team/config/canvas/trash.ts`), and `src/temporary.rs` is the window's side. The trash is in the project's main folder, so
it outlives a worktree. It is only emptied while somebody works in the project.

**The clipboard** of a page goes through the window (`web/clipboard.ts`). The display's browser can't do it: it only knows
text, asks for a permission that pages don't get, and on Wayland its clipboard isn't the user's. `navigator.clipboard` and
the events for copying and pasting work in the page as everywhere, so an editor from outside needs no change. A page can
read the clipboard at any time, not only when the user presses Ctrl+V, so nothing that an agent wrote may ever run in one. A page stands still while
the window answers, so what is typed right behind a paste stays there. The window marks each copy, and only a paste of that
very copy gets all of it back, such as formulas.

A worktree takes the folder with it when it is removed, also before its conversation has ended. So the app refuses to
remove one that holds such files unless the user says so, and an agent that runs `git worktree remove` has to ask then
(`team/config/setups/made.ts`). When the user says so, the app first moves them to the new files of the project's main
folder. Deleting the folder in another way, such as with `rm` or `git clean -x`, isn't noticed.

**What the user makes or comes to has the keyboard** where they would write first: the title of a new document, presentation
or design is selected, a sheet starts in A1 and a table in its first cell (`focus` in `src/lib.rs`, `Editor.begin` in
`web/frame.ts`). What they type while the file is still made is kept for it (`crates/display/src/opened.rs`). What an agent
opens never takes the keyboard.

**A save that fails** leaves the file as it was. The user hears why, and it is tried again with the next change and every 15
seconds. When nobody can say what became of a save, the file is read: the beginning of what was saved, alone or over the old
text, is our own save that broke off and never somebody's change (`types::is_half_written`). The display's own text editor
goes by the same rule.

**A deleted file** is never made again by itself, also not when the user types on or closes its tab. What isn't saved then
waits under "+", first in the list, until the user picks "Try again" or "Discard".

**A large file:** 64 MB is the most that is read, so nothing larger is written either (`crates/opencode/src/files.rs`). The
user hears of it when a file passes 16 and 48 MB.

**What agents are told** is `about` and `blank` of each editor, in `team/config/canvas/kinds.json`. `canvas_look` says it
when an agent asks for a kind. A test fails when the file is out of date, and writes it with
`KINDS=write cargo test -p editors agents_are_told`.

**When the window closes**, it waits for what is on its way, and for pages to finish. What no file has then goes into
`window.json` under `editors-unsaved`, a long text in a file of its own beside it, and the next window brings it together with the file, or asks. That is only so for
files that are read whole.

**When it crashes or is killed**, the next window has the same from copies, which are at most about a second old
(`copies` in `src/lib.rs`, `crates/app/src/crash.rs`). When two windows left something in one file, the second one waits for
the window after the next. Data and 3D Builds write each finished change into the file at once.

What is still open in a page, such as a cell, a text or a comment that somebody types, is in no change yet. The page sends it
to the window half a second after it changed (`web/words.ts`), which has a copy of it too. When the page or the window is
gone before it was taken in, it stands above the file with "Copy", and "+" lists the file (`src/words.rs`). The
window first counts how often the words are in the file, and says nothing when that is once more than while they were typed:
the crash came right after they were taken in then. Nobody puts it back by itself. When
a new file is kept, what is left of it goes along to its new name, because its tab stays the same one. The
window keeps which new file is on which tab, so that holds for a file that was kept while no window was open too. A
whiteboard has a text in the file while it is typed, and a document every letter.

**What the user typed or removed** can be had back. In Slides and Design, Escape ends the typing and keeps the words, and
undoing takes them back. A cell of a table or a sheet is the other way round, as everywhere: there Escape leaves it as it was.
A table's changes are taken back by the reader beside the window (`src/data/history.rs`), because the page has only the rows
on the screen. Each step goes back to its own place also when an agent has changed other rows. It is refused when that place
isn't certain any more: it was changed itself, or rows were added or taken away among others that look the same. The steps are forgotten when the file closes.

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
A program that saves slowly leaves half a file for a moment. So when a file can't be read right after somebody wrote to it,
it is read again once it rests for a second, and only then is it called broken (`read_whole` in `src/replace.rs`).
CSV and JSON can be changed up to 8 MB. Copied cells are pasted from the picked cell on, as one step to undo: rows that
aren't there yet are added, and more columns than there are here are refused.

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

## Slides on paper and on the screen

"Export" has two ways, because the browser's own way to a PDF with exact pages (`Page.printToPDF`) is closed by a rule
of OpenCode's browser pane. "PDF, exact pages" draws each slide as a picture of three times its size and writes the PDF
itself (`web/slides/pdf.js`). The words lie over the picture, unseen, so they can be searched and copied. "Print…" opens
the system's window for printing: real text, on the paper that is chosen there.

"Present" asks the window for the whole screen (`EditorsHost::present`), which then draws nothing but this page and
hands it every key. Escape ends it, and a second one also when the page doesn't answer. In a browser of the user's own
the page does it itself.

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
