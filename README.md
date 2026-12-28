# Projectile Committing

A desktop app for working with coding agents, without lock-in to one AI vendor. A swarm of agents is building it from
[one plan](docs/plan.md). The program still calls itself *Command center* until the first part of that plan is done.

What is here today is a desktop window for working with agents on an [OpenCode](https://github.com/anomalyco/opencode) server, drawn with
[Rune](https://github.com/anomalyco/rune). Experimental: expect it to break. This project is not made by
the OpenCode team and is not affiliated with it, nor with Discord or T3 Code, whose interfaces it learns from.

What it does today:

- **Start screen.** It opens on what waits for you in any project (approvals and questions), then lists the projects
  with what goes on in each: what's working, what stopped with an error, new replies, and what you wrote and didn't
  send.
- **Taskbar.** On the left, the start screen and one button per project. A dot marks a project where something waits for
  you. A project is a folder the OpenCode server has a conversation in, or the one the window was started in.
- **Conversations and threads.** A project opens on its latest conversation. The list in the heading switches to the
  threads it started (OpenCode's subagents), to other conversations of the project, or to a new one. A thread takes its
  work from the conversation that started it, so it has no text box, but you can answer its requests there.
- **Chat.** Messages stream in, a message can be sent while the agent works, and Escape stops it. What you typed stays
  with its conversation while you look at another, and moves to a new one if the conversation is deleted.
- **Canvas.** The middle of the window belongs to the agent: it shows files there while you talk, side by side, and each
  conversation and thread has a canvas of its own. Markdown, web pages, tables, drawings and pictures show formatted,
  code shows at the lines the agent names, and a file that changes on disk changes on screen. You can close a pane, drag
  the dividers (a double-click centers one), switch to a file's source, and follow a link to another file of the project.
  A narrow window shows the canvas or the chat, with a button to switch.
- **Agent, model and effort** are picked under the text box. A new choice goes to the server with the next message.
- **Approvals and questions** take the text box's place until they're answered. The requests of threads also show up in
  the conversation that started them.
- **When something fails,** the window says so. If the server goes away, it reconnects by itself, and a message that
  wasn't sent comes back into the text box.

A team of agents to use it with, a coordinator, a builder and a reviewer, is in [team/](team/README.md). It can be
installed with an icon in the app menu, which starts the team and opens the window.

What it should become is in [docs/plan.md](docs/plan.md).

## Run it

You need [rustup](https://rustup.rs), which picks the Rust version from `rust-toolchain.toml`, a C compiler, and a
running OpenCode server.

```sh
cargo run -- ~/some/project         # the start screen, with this project in the taskbar
cargo run -- --new ~/some/project   # a new conversation in this project
cargo install --path . --locked     # installs the `command-center` command
```

The first build compiles OpenCode's shared code and Rune, which takes several minutes. After that, a change to this
app builds in seconds.

The server is the OpenCode service registered on this computer, otherwise `http://127.0.0.1:4096`. To name another:

| Variable | Value |
|---|---|
| `OPENCODE_SERVER_URL` | Its address, such as `http://127.0.0.1:4096` |
| `OPENCODE_SERVER_PASSWORD` | The password it was started with, if it has one |

Providers and models are set up in OpenCode, not here. A server on another computer needs the directory's full path
there.

### The canvas on any OpenCode server

The [team](team/README.md) comes with the canvas. Any other OpenCode server needs its plugin (tried with OpenCode 2.6.7), which
gives the agents the tools `canvas_show`, `canvas_close` and `canvas_look`. Run `bun install` in `team/`, then name the
plugin's folder in the server's `opencode.json`:

```json
{ "plugins": [{ "package": "/path/to/projectile-committing/team/config/canvas", "options": { "panes": 6 } }] }
```

`panes` is the most a canvas may hold. Without the plugin everything else works, and the canvas says what is missing.

`command-center --problem TEXT` only shows a message. The team uses it for what goes wrong when no terminal is open.

## Known limits

- Only the newest 80 messages of a conversation are loaded, because that is what OpenCode's client asks for.
- Only the newest 500 conversations are listed, and only projects that have one of them.
- A question from a tool that belongs to no conversation, which a few MCP servers ask, is missed when it was asked
  before the window opened, in a project where no agent runs. Opening the project shows it.
- Favorite models are forgotten when the window closes, and a new conversation starts with OpenCode's default model.
- The canvas shows files and doesn't change them. It has no PDFs, web addresses or terminals, and pictures inside a
  Markdown file show only their description.
- A pane of code starts at its first line again after you looked at another conversation.
- No attachments, `@` mentions or `/` commands: those are in OpenCode's own app, which can be open on the same server.
- "Allow always" on an approval saves a wider rule than the command it shows, such as every command with the same
  beginning. That is OpenCode's design, and "Allow once" is in the menu beside it.
- A server on another computer that is reached through a tunnel to this one counts as local, so the directory has to
  exist here too.
- An OpenCode server much newer or older than the pinned code may answer in a way this app doesn't understand. Tried
  with 2.1.2 and 2.6.7.

## Work on it

```sh
cargo fmt --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked
```

| File | What it holds |
|---|---|
| `src/launch.rs` | Command line, finding the server, what the window opens on |
| `src/app.rs` | Everything the window shows: which page is open, the lists from the server and its events |
| `src/chat.rs` | One conversation: what arrives from the server and what goes back |
| `src/projects.rs`, `src/sessions.rs`, `src/runs.rs` | The projects, their conversations, and which of those are working |
| `src/flights.rs` | What was asked of the server and isn't answered yet, so nothing is asked twice at once |
| `src/requests.rs` | One list of waiting approvals and questions, from events and lists in any order |
| `src/family.rs` | Which threads belong to which conversation |
| `src/view.rs`, `src/start.rs`, `src/threads.rs` | The taskbar and shared parts, the start screen, the heading with its thread list |
| `src/canvas.rs` | Every canvas the window heard of, and what it asks of the canvas plugin in `team/config/canvas/` |
| `src/files.rs` | What OpenCode's file viewer asks of this app, and where links may lead |
| `src/panes.rs` | Draws the canvas |
| `src/catalog.rs` | The agents, models and efforts on offer |
| `src/hosts.rs` | What OpenCode's shared views ask of this app |
| `src/notice.rs` | The window that only shows a message |

A debug build can draw itself without a screen, which is how to check a change to the interface from a terminal:

```sh
cargo run -- --script steps.json --realtime --at 6 --snap window.png ~/some/project
```

`steps.json` holds timed input, such as
`[{"t":2,"type":"tap","key":"prompt"},{"t":2.2,"type":"type","text":"Hello"},{"t":3,"type":"key","name":"Enter"}]`.
`cargo run -- --help` lists Rune's other tools. They come with debug builds only. To try the window against a real
OpenCode server without a paid model, follow [dev/README.md](dev/README.md).

### Updating OpenCode and Rune

Both are unstable, so `Cargo.toml` pins each to one commit: those of an OpenCode release, because people use that pair
every day. The commits between releases can hold a Rune that crashes. To move:

1. Pick the commit of an [OpenCode release](https://github.com/anomalyco/opencode/releases) tagged `v<version>`, such
   as `v2.6.7`, and set it as `rev` for every OpenCode crate. Tags with another beginning, such as `cli-rs-`, don't ship
   the desktop app.
2. Set Rune's `rev` to the one in that commit's `packages/desktop/Cargo.toml`.
3. Replace `Cargo.lock` with that commit's `packages/desktop/Cargo.lock` and run `cargo build`, which trims it. A lock
   file made from nothing can pick library versions that OpenCode doesn't build with.
4. Copy the toolchain version from its `rust-toolchain.toml`.
5. Fix what no longer compiles, then try a message, an approval and a question against a live server.
6. Use the real window for a few minutes: move the mouse over the buttons, open and close the menus, send messages.
   Pictures drawn without a screen don't show every crash.

## License

[MIT](LICENSE). OpenCode and Rune, which this app is built with, are MIT licensed too.
