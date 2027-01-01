# The crates, and whose they are

Each part of [docs/plan.md](../docs/plan.md) has a crate, and owns its files. Nobody else edits them. A builder who needs
a change elsewhere asks the coordinator.

| Files | Owner |
|---|---|
| `crates/types/`, `crates/look/`, `crates/host/`, `crates/gallery/` | The coordinator, who has changes made in a pull request of their own |
| `Cargo.toml`, `Cargo.lock`, `.github/`, `CLAUDE.md`, `docs/`, `dev/model.ts` | The coordinator |
| `crates/app/`, apart from `src/parts/` | The coordinator until "Putting it together" |
| `crates/opencode/src/terminal.rs` | Display |
| The rest of `crates/opencode/`, `dev/scripts/`, `crates/types/recordings/` | OpenCode adapter |
| `crates/conversation/`, `crates/app/src/parts/conversation.rs` | Conversation |
| `crates/text-box/`, `crates/app/src/parts/text_box.rs` | Text box |
| `crates/approvals/`, `crates/app/src/parts/approvals.rs` | Approvals and questions |
| `crates/projects/`, `crates/app/src/parts/projects/` | Projects, channels and home |
| `crates/display/`, `crates/app/src/parts/display/`, `team/config/canvas/`, `format/display/` | Display |
| `crates/tracker/`, `tracker/` (the program in Blood), `format/tracker/` | Tracker |
| `crates/delivery/`, `crates/sockets/` | Delivery to agents |
| `team/`, apart from `team/config/canvas/` | Tasks and messages between agents |
| `crates/phone/` (the entry for the browser), `crates/phone-server/` (the program that serves it) | Phone |
| `crates/tools/` | Tools and project setups |
| `crates/setup/`, `crates/app/src/setting_up.rs`, `team/setup/` apart from `accounts.ts` | Setting up |
| `crates/updates/`, `crates/app/src/updating.rs`, `team/update/` | Putting it together |
| `crates/duel/`, `crates/app/src/parts/duel.rs`, `crates/types/src/blind.rs`, `team/config/tasks/duel*.ts`, `team/config/tasks/alone.ts`, `team/config/tasks/names.ts` | Duel |
| `crates/voice/` (a program of its own), `crates/voice-view/` | Voice |
| `crates/pdf/` | PDFs |
| `crates/editors/` | Editors. With several builders, one module for each editor |
| `crates/pointing/`, `crates/app/src/parts/pointing.rs`, `crates/display/src/shown.rs` | Pointing at the display |
| `crates/overview/`, `crates/app/src/parts/overview.rs`, `team/config/compose.test.ts` | Overview assistant |
| `crates/opencode-crates.json` | Which crate uses which of OpenCode's, and why. Nobody adds anything |
| `format/README.md` | Tracker and Display, each its own section |

A program with a store of its own puts `types::Blind` in front of it and sends what `Blind::commands` wants, so that it doesn't
say whose an attempt in a duel is. A program that runs beside the window also has to be left out of the browser check in `check.yml`. A new folder with a `Cargo.toml` in `crates/` joins the workspace by
itself. The gallery and the app name the crates they use, so a new one with scenes needs a line in both from the
coordinator. The same goes for a part that adds a dependency: `Cargo.lock` changes, and the pull request says so.

## How they fit together

```mermaid
flowchart TD
  app["app: the window"] --> parts["conversation, text-box, approvals, projects, display"]
  app --> opencode["opencode: the adapter"]
  app --> tracker["tracker: the connection to it"]
  gallery --> parts
  parts --> host["host: what a part can ask of the window"]
  parts --> look["look: colors, corners, type"]
  host --> types["types: what all agree on"]
  opencode --> types
  tracker --> types
```

- **`types`** holds conversations, messages, steps, requests and models as we name them. It knows no harness and no
  interface library.
  - `agents.rs` is the interface to whatever runs the agents. The window sends a `Command` and hears `Update`s.
  - `Store` makes the current state out of updates, and everything is drawn from it.
  - `Settings` holds what the user chooses for the whole app, a field for every switch in the plan, with the value it
    starts with. The window keeps it in `~/.config/projectile-committing/settings.json`.
  - `tracker.rs` has the tracker's records and the interface to it. The format between the programs is in
    [format/](../format/README.md).
  - `recordings/` has conversations as OpenCode told them, for scenes and tests.
- **`look`** has every color, corner, size, style of text and movement (`motion.rs`), and small elements that all parts share: pictures, badges,
  buttons, marks. `Look::kit()` gives Rune's own components the same look.
  `Look::state` gives a state its color: only what needs the user and what failed has one, and `look::mark` draws the word
  of a state with it. No view picks `waits`, `failed` or `done` for the word of a state by itself. Counts and dots that
  say that something waits still take `waits`.
  What has the keyboard gets its ring with `Ringed::ring`, or `ring_inside` where the edge is cut off. Nothing else sets one: a test in `look`
  reads all crates for it.
- **`host`** is what a part can ask of the window: go somewhere, show something on the display, put words into the text
  box, send a command, save a record, read and change the settings, keep something small for the next window. `Stage` is a window without a server for scenes and tests. It writes down what was
  asked of it.
- **`opencode`** is the only crate that turns OpenCode's words into ours. [Its README](opencode/README.md) says what it
  can do and what it refuses so far.

## In a browser

The phone runs the app in its browser, so all crates but `app`, `gallery` and programs that run beside the window have to
build for one. GitHub checks it (the job `browser` in `check.yml`). What compiles can still fail there while it runs:

- `Instant::now` and `SystemTime::now` of the standard library panic. `rune_core::time` has both for everywhere.
- There are no threads and nothing can wait: use `opencode_kit::async_task` in the adapter, and nothing of it elsewhere.
- Files and processes belong behind an interface that `app` carries out, as `host::Host` does with the settings.

`crates/phone` runs all of it there. Its tests use the app in Chromium with a real OpenCode server
([crates/phone-server/README.md](phone-server/README.md), "Work on it"), so run them when you change what the phone draws.

```sh
cargo clippy --target wasm32-unknown-unknown --workspace --exclude projectile-committing --exclude gallery --exclude delivery --exclude phone-server -- -D warnings
```

## Building a part

The crate of each part has a first, plain version of its view, drawn from the recorded conversation, with the shape that
the real one gets:

- `State`, for what the view itself keeps, and a trait on top of `host::Host` that hands it out.
- `view`, which draws. The chat and a thread on the display can be on screen at once, so `view` is told the session, and
  every key in it names the session or the message.
- `hear` and `hear_tracker`, for answers to commands and changes. What the store keeps is there already.
- `poll`, before each frame, and `key`, for keys that nothing with the focus took.
- `scenes`, for the gallery.

Every text that a person reads uses the words of [docs/words.md](../docs/words.md). A test in the gallery looks in every
scene for the words that nobody should see.

The phone draws the same views with `Look::for_touch`. So whatever can be pressed gets `look.row` or `look.icon` as its
height, and nothing is reachable only by hovering or a right click.

The window calls `hear`, `hear_tracker`, `poll` and `key` of all five parts already, through their files in
`crates/app/src/parts/`, and puts what they draw together in `crates/app/src/view.rs`.

```sh
cargo run -p gallery                                       # the scenes there are
cargo run -p gallery -- conversation/messages              # one of them in a window
cargo run -p gallery -- conversation/messages --snap a.png # as a picture, without a screen
cargo test -p conversation
```

What moves is shown as a row of pictures, once as designed and once with less motion. The script says what is clicked, by
the key of an element, and when:

```sh
cargo run -p gallery -- look/motion --script crates/gallery/scripts/motion.json --start 0.1 --frames 32 --every 4 --cols 4 --strip moves.png
# the same with --prefer reduce-motion
```

The springs, times and distances are in `look::motion`. `crates/gallery/src/moves.rs` uses each of them, and its tests
show how to check that a click in the middle works and that nothing is drawn once all is still.

A test draws a view without a window and uses it like a person:

```rust
let mut drawn = host::draw(stage, (760.0, 900.0), draw);
host::click(&mut drawn, "channel-ses_first_room");
assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_first_room".into()))]);
```

Whatever shows approvals and questions calls `approvals::poll` before each frame, with the sessions that are on screen and
whether the window has the focus, as `crates/app/src/parts/approvals.rs` does. A click counts only when the card could be
read before, and without this call its buttons don't work. It draws `approvals::view` in place of the text box, and
`approvals::threads` above it: what a thread waits for never takes the text box away.

Two chats can be on screen: the main one, and that of a thread or another conversation on the display
(`crates/app/src/view.rs`, `chat_beside`). `App::chats` has both. `App::talks_in` is the one with the keyboard, which gets the
keys that nothing with the focus takes. So a part never asks `Host::place` whose chat something is in, and every key names its
session. The request of a thread whose chat is on the display stands only there. In the main chat it is a line otherwise, which
opens it.

Two windows can change what is kept at the same time: `crates/app/src/kept.rs` merges their changes key by key, and lists
entry by entry. So whatever belongs together stands under a key of its own, and an entry of a list that can be there twice
has an id. A part that keeps only the keys it knows adds the others again
(`projects::kept::with_unknown`), and `Kept::take` takes something out for one window alone.

A file of these that is broken is put aside as `<name>.broken-<time>`, and `<name>.last`, how it was before the last change,
takes its place. What can't be written stays in the window and is written later, so a part never tries again by itself.

What somebody writes in a field and hasn't sent yet, such as a reply or an answer, is in no file of the window's while it
is open. A part with such a field hands its words out as `host::Field`s and takes them back (`fields` and `take_field`), and
`crates/app/src/fields.rs` lists these parts. The window copies them to the disk, so they are there again after it closed or
crashed. A field for something secret must not be among them.

What other parts fill or connect later:

- `projects::Places` holds what other parts put on Home: the card of an update, whether an AI provider is connected, the
  overview and the duels, which the app fills in `crates/app/src/view.rs`. The timeline, tasks, reports, bookmarks and
  reminders come from the tracker's records, and this part draws them itself.
- `tracker::Nowhere` refuses every change. It stands in for the tracker in a browser and in tests.
- The settings page has a place for every setting, but the window acts on few of them yet. Each part acts on its own.
- `Command::GoOnAfterRestart` is sent once at the start and with each change of `Settings::go_on`. Before the first one the
  adapter leaves the work alone that a restart cut off.

Two things that are known:

- On Sway, a project icon that is dropped stays where it was. Sway takes the keyboard away from the window just before the
  drop, and Rune then cancels the drag. In KWin it works. On Sway the menu of an icon moves it: "Move up" and "Move down".
- After a menu of the right mouse button closes with Escape, the wheel does nothing until the pointer moves. Rune forgets where
  the pointer is when it opens such a menu (`release_pointer_for_popup` in its `popup.rs`), and a window can't tell it.

## Where to find what the plan asks for

| What | Where |
|---|---|
| Messages that wait in the queue | `Update::Queue`, kept in `Talk::waiting`. `Move`, `Order`, `Rewrite` and `Withdraw` change them |
| How full a conversation is, and how much a model holds | `Talk::context`, `Model::holds` |
| Limits, banked resets that the provider tells, tokens and cost | `Store::plans`, `Limit::pace`, `Command::Usage` |
| The one question about a used-up limit | `Store::used_up()` gives each limit with the sessions it stopped. The answer is `Command::GoOn` for each session, with `at` to wait for the limit or with another `model` |
| A session that stands still after a restart | `Session::halted`, and `Command::GoOn` |
| The timeline, and which commits a task led to | The records `event` and `task` of the tracker |
| What agents have to work with | `Setups`, with `Setups::of` for what holds in a project |
| Rules out of corrections | The record `rule` of the tracker. `tools::contradicted` says which others a rule contradicts and what becomes of them, and `tools::switched_off` gives the changes for that |
| Where a link opens | The settings `web_links` and `file_links`, the parameter `other` of `Host::follow`, and `Beside::Over` for the dialog |
| Data for scenes about usage, limits, the queue and terminals | `recordings::usage()` |
| Terminals | `Talk::terminals`, and the commands `StartTerminal` and `EndTerminal`. `Command::Running` says what runs in all of them. How the display gets one to draw is in `crates/opencode/src/terminal.rs` |
| A file that the user and an agent change at once | `Command::Write` names the version that it was made from, and is refused with `Refusal::Changed` |
| Whose sign-ins a web page gets | `Item::Web`. The display's plugin sets `profile` to `agents` for every page that an agent opens |
