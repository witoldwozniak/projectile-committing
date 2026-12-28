# The display

The space beside the chat, with tabs and at most two sides. The user and the agent of the session both open things on it.
What is on it is kept by the plugin in `team/config/canvas/`, which also refuses what an agent must not do. This crate draws
it, asks for the content through `host::Host`, and says when the user types.

| File | What it does |
|---|---|
| `lib.rs` | `State`, `DisplayHost`, and what the window calls: `hear`, `poll`, `key`, `show`, `read`, `forget` |
| `canvas.rs` | What is on the display, as the plugin says ([format](../../format/README.md), "The display") |
| `frame.rs` | Tabs, the two sides, the sheet behind "+", and the dialog |
| `kind.rs`, `files.rs` | Which view shows a file, and those views |
| `shared.rs`, `merge.rs` | The user and an agent change the same file |
| `folder.rs`, `changes.rs`, `comment.rs` | The tree of files, changes in the code, and comments on lines |
| `links.rs` | Where a link leads |
| `web.rs`, `term.rs` | The browser and the terminal. Not in a browser build, where `elsewhere/` says so |

## A new kind of view

A PDF and an editor's file are files, so nothing changes in the format or the plugin: an agent opens them with
`canvas_show` and `file`. The crate with the view doesn't depend on this one, and the window puts them together in
`crates/app/src/parts/display/mod.rs`, with three methods of `DisplayHost`:

- `draws(path)` says that another part has a view for files with this name. It comes before the views here.
- `draw(file)` makes the view. `file.content` is the text, as the user sees it, or the bytes of what isn't text.
  `file.version` grows with every content that came from the disk, for a view that keeps something made from it.
  `file.key` is for the view's keys.
- `more(session)` gives buttons for the sheet behind "+", such as a new document. To make a file, send `Command::Write`
  with `from: None`, and `host.show` it after the answer.

A file with text keeps its source behind the button "Source". A view that only reads is done with that.

## The user and an agent in one file

A view that changes a file calls `display::typed(s, &id, text)` with the whole new text after every change, and draws what
`file.content` says next. The rest is `Shared`:

1. The view has the new text at once. The plugin hears that the user types, and until three minutes after the last change
   it refuses `edit`, `write` and `patch` on this file, and doesn't let an agent cover or close its tab.
2. One second after the last change the file is written, if it still is the version that the change was made from.
3. If it isn't, because a shell command or another program changed it, the file is read again and both changes are brought
   together, line by line.
4. If both changed the same lines, the user is asked whether to keep both, their own or the agent's. Nothing is written until then.

Lines are what is compared. So a format for an editor keeps small things on lines of their own: JSON goes one field to a
line, not all on one line. Only text can be saved this way.

## The browser

Web pages run in OpenCode's `browser-pane`, whose engine is a program of its own around Chromium (CEF). It isn't in this
repository or in the build. The first page downloads it from OpenCode's update server (139 MB on Linux) to
`~/.local/state/projectile-committing/browser-engine`, and the user's sign-ins are beside it. OpenCode's own app has
another folder, so the two share nothing.

`.cargo/config.toml` names the server and the hashes of the only archives that are ever unpacked: version 158.0.7-76 for
x86-64 and ARM. The server offers the newest version, so when it moves on, a computer without the engine refuses the new
one, and says so in place of the page. To move, read the hashes. Those that end in `-cef` go into `OPENCODE_BROWSER_CEF_TRUST`, the other four into
`OPENCODE_BROWSER_ENGINE_TRUST`:

```sh
curl -s https://opencode.ai/update/api/latest/browser-engine/opencode |
  jq '.metadata.targets | with_entries(select(.key | startswith("linux"))) | map_values(.sha256)'
```

Then run the test below. Three kinds of pages never mix: the user's own keep their sign-ins, each page of an agent has an
empty profile that goes with its tab, and a page of the project gets nothing but itself, neither the network nor files.

One test runs the real engine: it types, resizes the page, and checks the three profiles. It needs a display server, and
any will do:

```sh
Xvfb :77 -screen 0 1280x900x24 &
DISPLAY=:77 cargo test -p display -- --ignored
```

## The terminal

OpenCode's `terminal` builds a part of Ghostty the first time, so the build downloads Zig 0.17, Ghostty 1.4 and their
packages, each checked against a hash, and keeps the result in `~/.cache/seer/ghostty-vt`. The terminal itself runs on
OpenCode's server, so it goes on when the window closes.

## What moves

A tab and a side come in from a little below and fade in, and the sheet and the dialog do the same. With less motion they
only fade:

```sh
cargo run -p gallery -- display/moves --script crates/display/scripts/moves.json --start 0.1 --frames 108 --every 4 --cols 5 --strip moves.png
# the same with --prefer reduce-motion
```

## Try it on a real desktop

These need a screen, a keyboard and the clipboard, which the tests don't have. Open a conversation and its display first.

1. Press "+", write `https://en.wikipedia.org` and press Enter. The page comes after a download, sharp, and scrolls smoothly.
2. Type into its search field, also `ż` and an emoji from the desktop's picker. Every letter arrives once.
3. Copy a sentence from the page with Ctrl+C and paste it into the text box, then something from there into the page.
4. Drag the window's edge and the line between two sides. The page follows without stretching, and is sharp when you stop.
5. Press "+", "New terminal", and run `ls`, then `top`. Resize the window, press Ctrl+C, copy with Ctrl+Shift+C and paste
   with Ctrl+Shift+V. Colors are right, and `top` fills the new size.
