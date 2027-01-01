# Editors in a browser

Each folder here is the page of one editor. The app serves it on this computer only (`../src/server.rs`), and the display
or the user's own browser shows it. `frame.ts` is what all pages have in common: it fetches the file, sends what the user
changed, and shows what somebody else did. Each open file has a server of its own, at its own port: a browser has six
connections for one address, and every page keeps two of them to hear what is new.

| File | What it holds |
|---|---|
| `<editor>/index.html`, `main.tsx`, `style.css` | The page. `main.tsx` gives `connect` an `Editor` |
| `<editor>/setup.ts` | Files beside the page, packages it does without, and addresses to replace |
| `<editor>/dist/` | What the app builds in, made by `build.ts` and kept in Git, so that building the app needs neither bun nor the network. `licenses.txt` has the licenses of all packages in it |
| `<editor>/*.test.ts`, `test.ts` | Tests with the real page in Chromium, the real program and a file on disk |

```sh
bun install
bun run build                                       # after every change here
cargo build -p editors --example open               # the program that the tests run
bun run playwright install chromium                 # or set CHROMIUM to the path of one
bun run check
cargo run -p editors --example open -- ~/some/folder board.excalidraw   # says the address to open in any browser
```

The tests need Node, because Playwright runs on it: with bun it lost what the browser and the program said.

A page may load nothing but what comes with it: the policy in `server.rs` forbids the rest, and the tests fail when a page
tries.

## Whiteboard

Excalidraw keeps a small picture of each element and copies it onto the board without smoothing. `whiteboard/sharp.ts`
puts every such copy on whole pixels of the screen. Between two pixels a graphics card takes some columns of the picture
twice and leaves others out, so letters and edges were doubled or broken, in bands, until the board was zoomed: a board is
centred when it opens, which is half a pixel off about every second time, and at a scale such as 150 percent whole
numbers in the file are no whole pixels either.

Chromium's own drawing, which the tests run with, copies cleanly anywhere, so `whiteboard/sharp.test.ts` looks at where
the copies go. To see the fault itself, start a Chromium that draws with the graphics card, such as with
`--enable-gpu --use-angle=vulkan --enable-gpu-rasterization`, and open a board whose elements lie at whole numbers in a
window of an odd and of an even width.

## Slides, Design, Data and 3D Builds

They need no framework. Each has its editor as one function in `<editor>/<editor>.js`, which gets the element to draw in and
a `Port` (`slides/connect.ts`) for everything it asks of the window. `<editor>.test.js` tests that function with a
stand-in for the window, and `real.test.ts` the page with the real program. `slides/connect.ts` connects those that work on
a text, and `slides/connect-parts.ts` those that ask for parts of a file. `slides/base.css` has the colors. The
`example.json` of Data and 3D Builds has questions of the page with the answers of the Rust side, and both are tested
against it.

`frame.ts` has three calls beside `connect`: `tell` has the window do something, such as putting a comment into the text
box, and returns whether it did, `ask` asks the program that has a file that isn't read whole, and `kept` gives what the window keeps for the page.

## A new editor

1. Make the folder with `index.html`, `main.tsx` and `setup.ts`, and run the build.
2. In its Rust module, return `include!("../web/<editor>/dist/assets.rs")` from `Editor::page`, as `whiteboard.rs` does.
3. Find out what the editor does to fields that it doesn't know. When it writes the file anew, `Editor::write` with
   `merge::onto` takes over only what the user changed.
4. Give `connect` a `busy` for what is open and in no change yet, such as a cell, and a `finish` that takes it in. A file
   that is closed waits for that. Call what `connect` returns when something opens or ends, too.
5. What somebody types and `text` doesn't have yet reaches the window by itself from fields of the page (`words.ts`). Say
   where a field is with `data-where`. An editor that draws what is typed, as Sheets does, gives `connect` an `open`.
6. Call `stay()`, so that nothing in an editor from outside leads to its makers' pages. The page's address is a secret:
   look for links that name it.
