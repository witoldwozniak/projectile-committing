# Pointing at the display

The user records the screen with [Hex](https://anoma.ly/hex/)'s Annotate while they speak and draw on it. When Hex has
finished a capture, a card above the text box shows what would go into the message: what was said, the marked pictures, and
the file and line of each mark where that is known. **Add to the message** makes it a draft, which can be changed. Nothing
goes to an agent before the user sends it.

| File | What it does |
|---|---|
| `lib.rs` | `State`, `PointingHost`, and what the window calls: `connect`, `poll`, `view`, `forget`. `take_in` takes a recording from any source |
| `pointed.rs` | A recording, whoever made it: words, marks, pictures, and what the picture shows |
| `shown.rs` | The record of what the display showed, where and when. The display writes it (`crates/display/src/shown.rs`) |
| `place.rs` | From a mark and the record to a place, or to why there is none |
| `words.rs` | The text of the message |
| `card.rs` | The card |
| `hex.rs`, `folder.rs` | Hex's description of a capture, and its folder. Only these know Hex. Not in a browser build |
| `windows.rs` | Whether another window of this app is open. Not in a browser build |

## A place is right or not named

A mark has a place only when all of this holds. Otherwise the message says why there is none:

- The recording is of one window, says that it was this app's, and there was no other window of this app.
- It has the size that the window's content had, to one point.
- It says when it began, and that isn't later than now.
- The display was the same from a second before the mark until 0.3 seconds after it: no scrolling, no other tab, and nothing
  that still glides to its place.
- At least 80 percent of the mark is on one thing, and nothing covered it.

A circle means the lines in it, a line below something the row above it, and an arrow its tip. The words of the line go
along, because the file may change before the agent looks.

## What Hex would have to say

Read in Hex's source at `02da46d`, and not tried on a desktop: on Linux, a recording of a window has none of what a place
needs. The desktop's own picker chooses the window, so Hex writes `"mode": "window"` without `app` or `windowTitle`, and as
the size a placeholder of 1920 by 1080 (`discover_target_at` in `crates/capture/src/capture/linux.rs`). Marks are drawn on a
surface over the whole screen and divided by that placeholder (`draw` in `src/capture_host/drawing.rs`), so neither
`boxNorm` nor the ink in the pictures belongs to the window. **So on Linux every mark comes without its place**, and the
message says so. For a place, `annotation.json` needs:

1. **Which window it was:** `target.app` with the program's name. The desktop's picker can't be asked, but the stream it
   hands over may carry it.
2. **Its real size:** `target.frame.width` and `height` in points, from the size of the stream and its scale, as Hex does
   for screens already (`recorded_screen_points`).
3. **Marks measured from the window's own top left corner,** as shares of that size in `marks[].boxNorm` and `to`. Hex
   draws on the screen and on Wayland isn't told where the window is. Drawing on the picture of the window would solve it.
4. **When it began.** `createdAtMs` is when Hex had finished it (`build_bundle_from_parts` in
   `crates/capture/src/pipeline.rs`). Only the name of the folder has the start, and the format calls that name a locator.

With these four, places work here without a change.

## Privacy

- The record of what was shown covers ten minutes, stays in memory, and can't be written to a file: its types have no
  `Serialize`, and printing it shows only its length. A page with the user's own sign-ins has no address in it.
- A capture is read, never changed, moved or logged. The pictures go out made anew from their pixels, without anything else
  that was in the file.
- An address loses its sign-in and everything behind `?` and `#`.

## A capture is not trusted

The folder belongs to another program. A path in a capture that leads out of it, also through a link, isn't followed.
Only ordinary files up to a size are read, and only PNG and WebP up to 8192 pixels a side with at most 10 million pixels
are decoded, one capture at a time. Words lose control characters and signs that nobody sees, quoted lines can't end
their quotation, and marks with impossible numbers are left out and counted.

## Known limits

- The record holds the last 2000 changes too. While the display scrolls, each frame is one, so that can be half a minute
  instead of ten. An older mark then has no place, never a wrong one.
- On Windows, Hex seems to measure a window with its title bar (read in its source). Then its size isn't that of the content,
  and no mark has a place.
- Hex tells nobody of a new capture, so a thread looks into its folder each second. It follows `capture.folder` in Hex's
  settings.
- Two windows of this app both offer a capture, each to the conversation that was open in it.
- When Hex sends the capture to an agent itself after the card came up, the card says so only once Hex has written it down.
- At most 4 captures wait above the text box. The next one, and words that Hex adds later to one that waits, come when one of
  them was added or thrown away.
- At most 4 pictures and 40 marks of a capture are taken. The message says when there were more.
- Menus of the desktop and small explanations beside the pointer aren't known to lie over the display. What the window draws
  itself over it is.
- In a file that another part draws, such as a PDF or a document, a mark names the file and not the page.
- A web page or a terminal scrolls without the display knowing, so a mark on one names only the page or the terminal.
- The phone has none of this.

## The captures for the scenes

`captures/` has two packages with invented content. The picture in the first is the scene `display/split`, with red ink
drawn by a script, and the second puts it onto an empty desktop. `src/scenes.rs` has the rows that the display would have written
down for it.

```sh
cargo run -p gallery -- pointing/window
cargo run -p gallery -- pointing/screen
cargo test -p pointing
cargo test -p pointing --features live --test live   # with a real server: needs bun, and `bun install` in team/
```
