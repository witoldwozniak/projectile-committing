# The crates, and whose they are

Each part of [docs/plan.md](../docs/plan.md) has a crate, and owns its files. Nobody else edits them. A builder who needs
a change elsewhere asks the coordinator.

| Files | Owner |
|---|---|
| `crates/types/`, `crates/look/`, `crates/host/`, `crates/gallery/` | The coordinator, who has changes made in a pull request of their own |
| `Cargo.toml`, `Cargo.lock`, `.github/`, `CLAUDE.md`, `docs/`, `dev/model.ts` | The coordinator |
| `crates/app/`, apart from `src/parts/` | The coordinator until "Putting it together" |
| `crates/opencode/`, `dev/scripts/`, `crates/types/recordings/` | OpenCode adapter |
| `crates/conversation/`, `crates/app/src/parts/conversation.rs` | Conversation |
| `crates/text-box/`, `crates/app/src/parts/text_box.rs` | Text box |
| `crates/approvals/`, `crates/app/src/parts/approvals.rs` | Approvals and questions |
| `crates/projects/`, `crates/app/src/parts/projects/` | Projects, channels and home |
| `crates/display/`, `crates/app/src/parts/display/`, `team/config/canvas/`, `format/display/` | Display |
| `crates/tracker/`, `tracker/` (the program in Blood), `format/tracker/` | Tracker |
| `crates/delivery/` | Delivery to agents |
| `team/`, apart from `team/config/canvas/` | Tasks and messages between agents |
| `crates/pdf/` | PDFs |
| `crates/editors/` | Editors. With several builders, one module for each editor |
| `crates/pointing/` | Pointing at the display |
| `crates/overview/` | Overview assistant |
| `crates/opencode-crates.json` | Everybody takes off what they replaced, and nobody adds anything |
| `format/README.md` | Tracker and Display, each its own section |

The crates from `delivery` down don't exist yet. A new folder with a `Cargo.toml` in `crates/` joins the workspace by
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
  - `tracker.rs` has the tracker's records and the interface to it. The format between the programs is in
    [format/](../format/README.md).
  - `recordings/` has conversations as OpenCode told them, for scenes and tests.
- **`look`** has every color, corner, size and style of text, and small elements that all parts share: pictures, badges,
  buttons, marks. `Look::kit()` gives Rune's own components the same look.
- **`host`** is what a part can ask of the window: go somewhere, show something on the display, put words into the text
  box, send a command, save a record. `Stage` is a window without a server for scenes and tests. It writes down what was
  asked of it.
- **`opencode`** is the only crate that turns OpenCode's words into ours. [Its README](opencode/README.md) says what it
  can do and what it refuses so far.

## Building a part

The crate of each part has a first, plain version of its view, drawn from the recorded conversation, with the shape that
the real one gets:

- `State`, for what the view itself keeps, and a trait on top of `host::Host` that hands it out.
- `view`, which draws. The chat and a thread on the display can be on screen at once, so `view` is told the session, and
  every key in it names the session or the message.
- `hear` and `hear_tracker`, for answers to commands and changes. What the store keeps is there already.
- `poll`, before each frame, and `key`, for keys that nothing with the focus took.
- `scenes`, for the gallery.

The window doesn't show these yet. It shows OpenCode's views, connected in `crates/app/src/parts/`. To put yours in
their place, change the file of your part there: call your functions instead, delete what connected OpenCode's view, and
take the crates that are no longer used off `crates/app/Cargo.toml` and `opencode-crates.json`. OpenCode's text box and
approvals build on its message view (`ComposerHost` and `DockHost` need `TimelineHost`), so `session-view` can only go
with the last of the three. Until then, an implementation that another part's old view needs has to stay.

```sh
cargo run -p gallery                                       # the scenes there are
cargo run -p gallery -- conversation/messages              # one of them in a window
cargo run -p gallery -- conversation/messages --snap a.png # as a picture, without a screen
cargo test -p conversation
```

A test draws a view without a window and uses it like a person:

```rust
let mut drawn = host::draw(stage, (760.0, 900.0), draw);
host::click(&mut drawn, "channel-ses_first_room");
assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_first_room".into()))]);
```

Three things that other parts fill or connect later:

- `projects::Places` holds what stands on the start screen below the projects. The app passes an empty one so far, in
  `crates/app/src/view.rs`.
- `DisplayHost::chat` draws the chat of a thread on the display. It has a note in its place until "Putting it together"
  draws the messages, the text box and the requests there.
- `tracker::Nowhere` refuses every change, until there is a tracker to connect to.
