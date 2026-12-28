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
- `draw(file)` makes the view. `file.content` is the text or the bytes of what isn't text.
  `file.version` grows with every content that came from the disk, for a view that keeps something made from it.
  `file.key` is for the view's keys, and `file.from` is the harness's version, for `Command::Write`.
- `more(session)` gives buttons for the sheet behind "+", such as a new document. To make a file, send `Command::Write`
  with `from: None`, and `host.show` it after the answer.

A view that only reads is done with that. One that changes the file:

- **Calls `display::typing(s, file.file)` with every change that the user makes.** Agents then can't change the file with
  their file tools, cover its tab or close it, until three to four minutes after the last call. Call it as often as you
  like: the plugin hears of it once a minute.
- **Saves the file itself.** The display never writes a file that `draws` names, and has no button for its source, so only
  one of the two brings changes together.

## The user and an agent in one file

This is for the text and code that the display edits itself. All of it is in `Shared`, which knows neither window nor
server:

1. The plugin hears that the user types, and until three minutes after the last key it refuses `edit`, `write` and `patch`
   on this file, and doesn't let an agent cover or close its tab.
2. One second after the last key the file is written, if it still is the version that the change was made from.
3. If it isn't, because a shell command or another program changed it, the file is read again and both changes are brought
   together, line by line.
4. If both changed the same lines, the user is asked whether to keep both, their own or the agent's. Nothing is written
   until then.

## The browser

Web pages run in OpenCode's `browser-pane`, whose engine is a program of its own around Chromium (CEF). It isn't in this
repository or in the build. The first page downloads it from OpenCode's update server (139 MB on Linux) to
`~/.local/state/projectile-committing/browser-engine`, and the user's sign-ins are beside it. OpenCode's own app has
another folder, so the two share nothing.

`.cargo/config.toml` names the server and the hashes of the only archives that are ever unpacked: version 158.0.7-76 for
x86-64 and ARM. When the server has a newer one, the pane looks for ours in the server's list of earlier ones, which holds
a few. When ours is no longer there, or anything else goes wrong, the pane says why, offers the page in the user's own
browser, and links open there. Everything else goes on.

The engine's version belongs to the commit of OpenCode in `Cargo.toml` (`ENGINE_REVISION` in `browser-pane`), so both move
together. Read the hashes. Those that end in `-cef` go into `OPENCODE_BROWSER_CEF_TRUST`, the other four into
`OPENCODE_BROWSER_ENGINE_TRUST`:

```sh
curl -s https://opencode.ai/update/api/latest/browser-engine/opencode |
  jq '.version, (.metadata.targets | with_entries(select(.key | startswith("linux"))) | map_values(.sha256))'
```

Then run the test below. Three kinds of pages never mix: the user's own keep their sign-ins, each page of an agent has an
empty profile that goes with its tab, and a page of the project gets nothing but itself, neither the network nor files.

**One way out of a page of the project is open:** WebRTC through a relay over TCP (TURN). The engine means to close it with
the header `Connection-Allowlist`, and switches off the part of Chromium that reads it. Until it is closed, such a page can
send out what is in it and what the user types into it. It must not get other files of the project before that. Looking up
names (`dns-prefetch`, `stun:`) was tried by hand with a name server that wrote down what it was asked, and nothing came.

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
