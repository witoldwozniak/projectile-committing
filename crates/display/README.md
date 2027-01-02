# The display

The space beside the chat, with tabs and at most two sides. The user and the agent of the session both open things on it.
What is on it is kept by the plugin in `team/config/canvas/`, which also refuses what an agent must not do. This crate draws
it, asks for the content through `host::Host`, and says when the user types.

| File | What it does |
|---|---|
| `lib.rs` | `State`, `DisplayHost`, and what the window calls: `hear`, `poll`, `key`, `show`, `read`, `forget` |
| `canvas.rs` | What is on the display, as the plugin says ([format](../../format/README.md), "The display") |
| `copies.rs` | What changed of what was typed and isn't saved, for the copies that survive a crash |
| `frame.rs` | Tabs, the two sides, and the dialog |
| `offers.rs` | What can be opened and made: the page of an empty display, and what "+" shows above what is there |
| `kind.rs`, `files.rs` | Which view shows a file, and those views |
| `shared.rs`, `merge.rs` | The user and an agent change the same file |
| `folder.rs`, `changes.rs`, `comment.rs` | The tree of files, changes in the code, and comments on lines |
| `attached.rs` | Pictures, PDFs and text that came with a message, and pictures that wait in the text box |
| `links.rs` | Where a link leads |
| `web.rs`, `term.rs` | The browser and the terminal. Not in a browser build, where `elsewhere/` says so |
| `tabs.rs` | The tabs of a side: their menu, and the list of all when the row is full |
| `shortcuts.rs` | What the keys of the window do here. The list of all is `crates/host/src/keys.rs` |
| `terminals.rs` | What runs in the terminals, and what they are called |
| `share.rs` | The user shares a terminal with the agent |
| `opened.rs` | What the user opened gets the keyboard, and what they press until then |
| `gate.rs` | What a web page of the project gets, and that nothing leaves it |

## A new kind of view

A PDF and an editor's file are files, so nothing changes in the format or the plugin: an agent opens them with
`canvas_show` and `file`. The crate with the view doesn't depend on this one, and the window puts them together in
`crates/app/src/parts/display/mod.rs`, with three methods of `DisplayHost`:

- `draws(path)` says that another part has a view for files with this name. It comes before the views here.
- `draw(file)` makes the view. `file.content` is the text or the bytes of what isn't text.
  `file.version` grows with every content that came from the disk, for a view that keeps something made from it.
  `file.key` is for the view's keys, and `file.from` is the harness's version, for `Command::Write`.
- `more(session, roomy)` adds rows and tiles to what can be opened and made, such as a new document. `look` draws them
  (`entry`, `tile` and `quiet_entry`), so all look the same. To make a file, send `Command::Write` with
  `from: None`, and `host.show` it after the answer.

A view that only reads is done with that. One that changes the file:

- **Calls `display::typing(s, file.file)` with every change that the user makes.** Agents then can't change the file with
  their file tools, cover its tab or close it, until three to four minutes after the last call. Call it as often as you
  like: the plugin hears of it once a minute.
- **Saves the file itself.** The display never writes a file that `draws` names, and has no button for its source, so only
  one of the two brings changes together.

An editor that does everything with its file, from reading it to saying why it can't be opened, has seven other methods, and
they come before `draws`. The display then doesn't read the file, so an editor stays on screen with what the user typed also
when its file is deleted:

- `edits(file)` says that there is one for it.
- `edit(file)` is called before each frame while the file is on screen, and opens it.
- `editor(session, file, over)` draws it. `over`: in the dialog.
- `focus(file)` gives its editor the keyboard, when the user opened the file. It is called before each frame until the answer
  isn't `Focus::Later`. What an agent opens never gets it.
- `pressed(file, key)` hands over what the user pressed before that, in order, right after `Focus::Has`.
- `left(directory)` names the files with something unsaved that no tab shows. "+" lists them first.
- `go_to(file, lines)` has it scroll to lines that somebody named, once for each time that they are named.

All editors of `crates/editors` are connected like that, in `crates/app/src/parts/display/editors.rs`.

`other(file)` gives a button for the bar above a file that another editor can open too, such as a list in JSON as a table.
`notice(session)` is what another part has to tell the user below what is open, such as what went to the trash.

An editor that is a web page, served by its part on this computer, is drawn with `display::own_page(s, address, title)`:

- `own_pages()` lists every address that lives, with the file it belongs to. A page opens when its file is first on screen.
  When its tab closes, it is hidden and goes on working, and it ends when it's gone from the list. How long it may take is
  up to the part that serves it.
- Each has a private profile that ends with it. The address holds a secret: this crate doesn't store, send or say it.
- Ctrl+Z, Ctrl+Shift+Z and Ctrl+A reach the page as keys, and so do Ctrl+C, Ctrl+X and Ctrl+V. In every other page they are
  commands of the browser, which know only text. The page has to do the clipboard itself, with the help of its part of the
  window: `crates/editors/web/clipboard.ts`.
- **It can't be left.** A plain link, a form or `location` that leads to another server is stopped, and its address goes
  where the user's links go, like that of `window.open`. Only the web and mail are followed. Its own server's pages may
  replace each other. If a page of another server gets there all the same, such as from a frame, the user sees a note with
  "Back to the editor" in its place, which loads the page's first address again.
- A file that it saves (`<a download>`) asks the user where to.
- Its server must refuse every call without the secret, from whomever it comes, and can still be called for up to 15 seconds
  after the window is gone.
- `display::shown(s)` says which files are on which display, and `None` for a display that isn't loaded. So a lost
  connection isn't taken for a closed tab.

## The user and an agent in one file

This is for the text and code that the display edits itself. All of it is in `Shared`, which knows neither window nor
server:

1. The plugin hears that the user types, and until three minutes after the last key it refuses `edit`, `write` and `patch`
   on this file, and doesn't let an agent cover or close its tab.
2. One second after the last key the file is written, if it still is the version that the change was made from.
3. If it isn't, because a shell command or another program changed it, the file is read again and both changes are brought
   together, line by line.
4. If both changed the same lines, the user sees what is in the file, and is asked whether to keep both, their own or the
   file's. Nothing is written until then. It doesn't say who changed them, because nobody knows: an agent, another
   program, or the user with "Discard".

A deleted file is never made again by itself. The text stays, also when nothing in it was
unsaved, and the user chooses "Make it again" or "Discard" ("Don't show it").

What the user typed is never dropped. When it can't be saved (the answer is missing, the file can't be read or isn't text any
more), closing the tab says so, the text stays and is found under "+", and agents stop waiting. The window writes
what it can when it closes and keeps the rest (`quit`, `to_keep`). The next one reads the file and saves it, or asks. What
several windows left of one file comes in one after the other, each against the version it was made from.

The same survives a crash. While the window is open, it has copies written of whatever isn't in its file, and of comments that
aren't in a message, within about a second (`copies.rs` says what changed, and `crates/app/src/crash.rs` writes it).

## The tab that the user is in

The tab with the keyboard is held (`held.rs`), however long ago the last letter was: whoever waits at a prompt for a password
types nothing for a while, and must not find something else under their hands. The app calls `display::hold` before each frame
with what has the keyboard, and `display::sent` when a message leaves a text box. The plugin then lets no agent cover that tab.
One that an agent closes stays, and says so, until the user closes it. When the keyboard is elsewhere, the tab is free half a
minute after the last letter, or at once when nothing was typed or the message is sent.

An empty display has no tab to hold. While the user is in its field for an address, that stays above what an agent shows, as
if they had opened it with "+".

What an agent shows doesn't push away what is in front (`layout.ts`): it waits behind it, unless the user asked to see it. It has a dot until it was on screen once (`Canvases::is_unseen`). When the row is too
short for it, a button beside the row counts those that are out of sight, and leads to the first.

## A change that waits for an answer

Somebody decides by what they read there (`changes.rs`, `Item::Asked`), so nothing may be missed in silence:

- Lines wrap. One that Rune would still cut, at a word without a place to break it or behind 4096 bytes, gets a row of our
  own. More than 20,000 letters of one line aren't drawn, and that is said.
- Characters that nobody sees, and spaces that aren't plain ones, are spelled out: `⟨U+202E⟩`.
- Another mode, other line endings, and whatever can't be read as a change are told above it.
- So is a file that moves or replaces something that is there: the harness finds that out (`Approval::moves` and `replaces`),
  and it is kept with the change after the answer. When the harness couldn't look, or the request is gone before its change
  arrives, only the name in the heading is there to go by.

The card that asks opens it in the dialog, which needs no plugin, and says the same as this view in the same words. One
thing stands only on the card: that a file was changed after the agent asked, so that a "yes" did nothing yet.

One limit: OpenCode takes the indentation that all lines of a part share away before it asks, so a part can stand further
to the left here than in the file.

## The browser

Web pages run in OpenCode's `browser-pane`, whose engine is a program of its own around Chromium (CEF). It isn't in this
repository or in the build. The first page downloads it from OpenCode's update server (139 MB on Linux) to
`~/.local/state/projectile-committing/browser-engine`, and the user's sign-ins are beside it in `browser-profile-…`. The
end of that name comes from where the program lies: an update in the same place keeps them, and a build that runs from
`target/` has its own. OpenCode's own app has another folder, so the two share nothing.

That folder is only as safe as other files of the user. The browser keeps agents' *pages* away from the sign-ins, but an
agent whose *commands* run as the user can probably read it (nobody tried). `window.json` in
`~/.config/projectile-committing` has the addresses of the user's open pages, and text that isn't saved yet.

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
empty profile that goes with its tab, and a page of the project gets no network and no sign-ins.

The plugin, and so the agents, never learn which pages the user opens with their own sign-ins: they get a name (`page-…`), and
the window alone knows the address. The next window knows it too, and where a page went on to, but not that of a pop-up or
one with a code or a key in it (`without_secrets` in `lib.rs` has the names). Anything longer than 32 letters that is given with
an address is left out. A secret in the path itself can't be told from a name and is kept: `window.json`, which only the user can
read, has it then. In another window such a tab says that it was opened elsewhere.

**A page of the project has its files or its scripts, never both.** An agent wrote it, so whatever it reads must stay here:

- Everything that it asks for goes to a small proxy of its own on this computer (`gate.rs`), addresses of this computer
  included. It answers for `http://project.invalid/`, where the files of the project are, and sends nothing on. Other
  programs can't use it without its password.
- The plugin hands out the files (`team/config/canvas/beside.ts`): only what is in the project once every link is followed,
  only what a page without scripts can show, and nothing that looks like a secret or that the rules of an agent deny to read.
- When this computer gives the proxy no port or no thread, the page isn't shown. Its place says why, and "Try again" asks
  once more.
- **One thing goes around the proxy:** the browser looks up the names of WebRTC's TURN servers itself, whatever its settings
  say, and a name can carry what a script has read. A name server that wrote down what it was asked showed it. The engine
  removes the switch that could stop it (`host-resolver-rules`) and can't be started with others. So no script runs in a
  page that has files, and one with scripts has only itself. It can still send out what is in it and what the user types
  into it, in such names.
- A page starts with its scripts when it has any, otherwise with its files. A button over it changes that.
- Links to the web and mail aren't followed from there, because an address can carry something too.

A project whose page needs both can serve it on `localhost`. An agent opens that like any page of the web.

To try the names again after an update of the engine: run a name server on this computer that writes down what it is asked,
name it in `/etc/resolv.conf`, unset the variables for a proxy, and give the page of the test
`turn:something.example:3478?transport=tcp` as a server. An ordinary page has to show up there, or the try says nothing.

One test runs the real engine: it types, resizes the page, and checks the three profiles. It needs a display server, and
any will do:

```sh
Xvfb :77 -screen 0 1280x900x24 &
DISPLAY=:77 cargo test -p display -- --ignored
```

## The terminal

A tab goes by the terminal's id (`terminals.rs`), because a program can give its terminal any name. An agent, and a tab from
before, has only the name. The window finds the terminal for it once, when exactly one has that name, and tells the plugin.

A terminal is private until the user shares it with the agent of its conversation (`share.rs`). One click on the button
does that, and what the agent gets stands under the pointer. The line above the terminal says "Sharing…" and "Stopping…" until the
plugin has answered, because the agent may be able to read it then, and a click on "Stop sharing" counts also before the answer.
A click right after the button came, moved or got another meaning does nothing. Only the window that shared a terminal keeps it so:
how that ends by itself is in [format/](../../format/README.md#the-display).

A terminal can open before the first message of its conversation: the server takes it by the id that the conversation will
have, and it stays when the conversation begins.

OpenCode's `terminal` builds a part of Ghostty the first time, so the build downloads Zig 0.17, Ghostty 1.4 and their
packages, each checked against a hash, and keeps the result in `~/.cache/seer/ghostty-vt`. The terminal itself runs on
OpenCode's server and ends with it. When the last window closes, the team and its server end about 15 seconds later, so the
window asks before that when something runs in a terminal (`crates/app/src/closing.rs`). A shell that waits for a command asks
nothing, and what it runs in the background (`&`) isn't seen. After a lost connection the window attaches to it again. Several
lines pasted into a program that can't tell a paste from keys, and a paste that hides its own end, ask first (`judge` in
`term.rs`).

## What moves

A tab and a side come in from a little below and fade in, and the sheet and the dialog do the same. With less motion they
only fade:

```sh
cargo run -p gallery -- display/moves --script crates/display/scripts/moves.json --start 0.1 --frames 108 --every 4 --cols 5 --strip moves.png
# the same with --prefer reduce-motion
```

Whether something longer than its room can be scrolled shows only when somebody does it:

```sh
cargo run -p gallery -- display/long --script crates/display/scripts/scroll.json --at 1.5 --snap long.png
```

## Try it on a real desktop

These need a screen, a keyboard and the clipboard, which the tests don't have. They take about ten minutes after the build.

**Before.** You need [the team](../../team/README.md), "Set it up". If it isn't there yet, that is a longer job of its own, with a token
for GitHub and a sign-in for a model. When it is, on `main`:

```sh
cd team && bun install && bun run install-app
```

This builds the window and starts nothing. The first build also downloads Zig and Ghostty for the terminal. It needs the
internet and takes 10 to 30 minutes (9 minutes for a debug build with 4 processor cores), later ones a few. Then open
**Projectile Committing** from the app menu, open the project, and write "Hello" to have a conversation. The display is
the large area on the left. If it says "Nothing can show here", the server runs without the plugin of the team.

1. **A web page.** Press "+", write `https://en.wikipedia.org` behind "Browser", press Enter. The first time it
   says "Getting the browser…" for 139 MB. Then the page is there, sharp, and scrolls smoothly.
2. **Typing and the clipboard in it.** Type `żółw` and an emoji from the desktop's picker into its search field: each
   letter comes once. Copy a sentence of the page with Ctrl+C and paste it into the text box of the chat, then copy
   something there and paste it into the page. Both arrive whole.
3. **Another size.** Drag the edge of the window, then press the button at the right end of the tabs ("Show beside the
   others") with two tabs open, and drag the line between the sides. The page follows, its text is never stretched for
   longer than a moment, and it is sharp when you stop.
4. **The terminal.** Press "+", "New terminal", and run `ls --color`, then `top`. There are colors, and `top` fills the
   space also after you change the size of the window. Ctrl+C ends it. Copy two lines from somewhere, and paste them with
   Ctrl+Shift+V: the lines arrive, and a program that can't tell a paste from typing makes the window ask first. Select a
   word with a double click, copy it with Ctrl+Shift+C, and paste it into the chat. Ask the agent what stands in the terminal: it
   says that you haven't shared it. Press "Share with the agent" and ask again. After "Stop sharing" it can't.
5. **The server goes away.** Leave this window open with the terminal in front. Right-click the icon in the app menu, choose
   **Stop the team**, and open the app again, which starts the team anew. Look at the window that stayed open: it connects by
   itself, the conversation and its tabs are still there, and the terminal says that nothing runs. "Start it" gives a new
   one that takes what you type.

**When something is different,** write down the number of the step, what you saw instead (a picture helps), and any words in
red or above the text box. For the browser also the output of `ls ~/.local/state/projectile-committing/browser-engine`, and
for a window that ended by itself what `projectile-committing` prints when you start it from a terminal.
