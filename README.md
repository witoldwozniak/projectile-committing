# Projectile Committing

A desktop app for working with coding agents, without lock-in to one AI vendor. A swarm of agents is building it from
[one plan](docs/plan.md).

What is here today is a desktop window for working with agents on an [OpenCode](https://github.com/anomalyco/opencode) server, drawn with
[Rune](https://github.com/anomalyco/rune). Experimental: expect it to break. This project is not made by
the OpenCode team and is not affiliated with it, nor with Discord or T3 Code, whose interfaces it learns from.

What it does today:

- **Home.** It opens on what waits for you in any project (approvals and questions), then has a card for each project
  with what goes on in each: what's working, what stopped with an error, new replies, and what you wrote and didn't
  send. The overview below them says in a few sentences how each project stands. A model writes it from what the project's
  agents reported, with the model that those agents use, while you look at Home and there is something new, or only when you
  ask. It has no tools, so it can do nothing but write.
  While the [work tracker](format/README.md) runs, tasks and reports are there too. "Start" gives a task to an agent, and
  "Update now" asks a project's coordinator for a report. Both need the team's plugin for tasks, and the window says so
  when the server doesn't have it. A task that gives an agent more than the coordinator may give has to be started twice:
  the second time stands under "Waits for you" beside what it gives. "Stop" ends the work on a task at once and removes
  nothing. For a day after a task was stopped or failed, "Start again" gives it back to the same agent.
- **Projects.** The strip on the left has home and an icon for each project. Drag an icon to move it, and onto another to
  put both into a folder. A dot marks a project with something new. A project is a folder the OpenCode server has a
  conversation in, or the one the window was started in, and `+` asks for another one. Its icon is the picture that it
  has in OpenCode, or an icon file in its folder, such as `icon.png` or `public/favicon.svg`, or its first letters.
- **Duels.** One task goes to several models at once, each in a worktree of its own. You compare what they did without knowing
  whose it is, and choose one, whose work goes on to review ([more](crates/duel/README.md)).
- **Channels.** Beside the strip are the project's conversations: the one with its coordinator on top, below it the
  threads that it started (OpenCode's subagents), each with what it is up to, then the other conversations. Finished
  threads go out of sight after a day or by a click, and come back when something happens in them. A thread takes its
  work from the conversation that started it. You can answer its requests there, and it has a text box only while its task
  waits for an answer from you.
- **Chat.** Messages stream in, and a message can be sent while the agent works. A button stops the agent, and so does
  Escape while the text box is empty. What you typed stays with its conversation while you look at another, and moves to a
  new one if the conversation is deleted. Finished work folds into one line, and older messages load while you scroll up.
- **A picture, PDF or text** in a message, attached by you or made by a tool, opens with a click, where links to files
  open. The arrow keys go to the message's other pictures. A file that nothing here can show says so under the pointer.
- **With a message** you can react, reply in a thread, pass it on, bookmark it, correct or delete your own, and get
  reminded of it: in the bar under the pointer, or with a right click. "Rewind to here" goes back to it, with or without
  the files, and asks first when that would overwrite files that may hold changes of yours.
- **Canvas.** The column beside the chat belongs to the agent: it shows files there while you talk, side by side, and each
  conversation and thread has a canvas of its own. Markdown, web pages, tables, drawings and pictures show formatted,
  code shows at the lines the agent names, and a file that changes on disk changes on screen. You can close a pane, drag
  the dividers (a double-click centers one), switch to a file's source, and follow a link to another file of the project.
  Chat and canvas swap places with a button or `Ctrl+\`. In a narrow window the list of conversations folds
  behind a button, and a narrower one shows the chat or the canvas, with a button to switch.
- **Two chats at once.** A thread's card, and "+" on the canvas, open its chat there, beside the conversation that you are in.
  Both work at the same time: keys go where you clicked, and a request of the thread stands in its own chat, so you can go on
  writing in the other. A file from a thread that works in a folder of its own opens over the window, from that folder.
  A comment on a thread's changes goes into your message to the conversation that started it, with the thread's name, and a
  line under the thread says so.
- **Size.** Everything in the window is as large as the text on your desktop: by the text size of GNOME, and on KDE Plasma by the
  size of the general font, which counts from the next start of the window. You can also pick a size in the settings.
- **Editors.** Documents, sheets, whiteboards, slides, tables of data, designs and 3D builds open on the canvas and can be
  changed there, by you and by an agent at the same time. Each is an ordinary file, and `+` on the canvas makes a new one.
- **Text box.** Markdown is formatted while you type, and sent as you typed it. `@` names threads and models, and `/` lists
  the app's commands with what each does. Ctrl+S puts a draft aside for later, and the up arrow brings back earlier
  messages. What you wrote and didn't send is still there after the window was closed or crashed, and so is what you
  typed in a file that isn't saved. The microphone dictates through [Hex](https://anoma.ly/hex/), when that runs on this
  computer.
- **Voice.** Beside the microphone is a button that switches a conversation to voice: you talk, and the agent's answers are
  read out. A bar takes the text box's place, and while the microphone is on, a line over every other page says so. All of
  it runs on your computer. It needs [Hex](https://anoma.ly/hex/), PipeWire, and a voice, which the settings download when you
  ask for it, with its size and license shown before ([more](crates/voice/README.md)). Approvals are read out and never
  given by voice.
- **Pointing.** Record the screen with Hex's Annotate while you speak and draw on it. A card above the text box then shows
  the words, the marked pictures, and the file and line of each mark where that is known. You decide whether it goes into
  the message, and nothing is sent before you send that.
- **Search and commands.** Ctrl+K opens the command palette, which has the text box's commands too. Ctrl+F searches
  channels and the messages of the conversations that you opened since the window started. F6 moves the keyboard between
  the areas of the window, and Alt+Up and Alt+Down go from channel to channel.
- **Settings and usage** have pages of their own, behind the buttons at the bottom of the strip of projects and in the
  palette. The usage page shows the limits of your subscriptions, and the tokens and cost by model, project and thread.
  What nobody tells is "unknown". The settings page also shows new versions of OpenCode, Claude Code and Codex, and new
  models. The app looks for them once a day, unless you switch that off, and installs nothing.
- **Notes.** While the program that [delivers to agents](crates/delivery/README.md) runs, small notes in the window say
  what happened elsewhere, instead of the system's notifications. One that asks something has the answers as buttons, and
  waits on Home too until it is answered. When nothing is heard of that program for ten seconds, the window says that
  reactions, replies and the like reach no agent.
- **Agent, model and effort** are picked in the text box, also in the middle of a conversation, and the list keeps your
  favorite models. A new choice goes to the server with the next message.
- **Approvals and questions** take the text box's place until they're answered. The requests of threads also show up in
  the conversation that started them.
- **When something fails,** the window says so. If the server goes away, it reconnects by itself, and a message that
  wasn't sent comes back into the text box, or into a list above it while you write something else.

A team of agents to use it with, a coordinator, a builder and a reviewer, is in [team/](team/README.md). It can be
installed with an icon in the app menu, which starts the team and opens the window.

What it should become is in [docs/plan.md](docs/plan.md).

## Run it

You need [rustup](https://rustup.rs), which picks the Rust version from `rust-toolchain.toml`, a C compiler, and a
running OpenCode server.

```sh
cargo run -- ~/some/project         # home, with this project in the strip
cargo run -- --new ~/some/project   # a new conversation in this project
cargo install --path crates/app --locked   # installs the `projectile-committing` command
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

`panes` is the most tabs that agents may open on a canvas. Without the plugin everything else works, and the canvas says what is missing.

`projectile-committing --problem TEXT` only shows a message. The team uses it for what goes wrong when no terminal is open.

## Known limits

- On Linux, what you mark in a recording of Hex comes without the file and line, because Hex doesn't say which window it
  recorded or where in it the marks are. The agent gets the marked picture and the words
  ([what Hex would have to say](crates/pointing/README.md)).
- Only the newest 500 conversations are listed, and only projects that have one of them.
- A question from a tool that belongs to no conversation, which a few MCP servers ask, is missed when it was asked
  before the window opened, in a project where no agent runs. Opening the project shows it.
- A new conversation starts with OpenCode's default model, unless the settings name another.
- Pictures inside a Markdown file show only their description.
- A PDF can be read, searched and copied from, and not changed. One that needs a password isn't opened, and the text
  of a scan isn't recognized.
- Each PDF is read in a process of its own. Only on Linux is that process limited in its memory and shut in, without
  files, network or other programs. Linux needs Landlock for that (kernel 6.2 or newer), and without it no PDF is read
  here, and the display offers to open it in another program. The process finds fonts in the folders of the system and in
  the usual ones of the user, also through links there, but not in others that a file of fontconfig names. Such a file
  is ignored when a link leads to it.
- The built-in browser is downloaded from OpenCode, which keeps only a few earlier versions. When the one this app accepts
  is gone from there, a new computer has no built-in browser until the app is updated, and links open in your own.
- A web page of the project that an agent wrote has no network, and either the files beside it or its scripts, not both. A
  button over it changes that. With scripts one small way out is still open to it (names that WebRTC looks up), so don't
  type a secret into such a page.
- A page from the web that you or an agent opens in the built-in browser can send requests to programs on this computer. Those of
  this app give away nothing of yours without a password or a key. A program of yours that asks for none, such as a development server,
  may answer. Whether the browser asks you first, nobody has tried.
- A pane of code starts at its first line again after you looked at another conversation.
- `/task` and `/remind`, and all that is kept with a message, such as reactions, reply threads and corrections, need the
  [tracker](tracker/README.md). The team's start brings it. A window that is started without the team has none.
- "Always allow" on an approval saves a wider rule than the command it shows, for the whole project. The card shows the
  rule, and doesn't offer it when it isn't known what the rule covers or what will run.
- When the connection breaks while an editor saves, and somebody else changes the same file before it is back, a line can
  end up with an older text if the lines next to it say the same. It is rare, and nothing says so.
- Two windows that are open on the same question of a Worker can both send an answer when Enter is pressed in both within a
  moment. The second one then goes into the work that the first began.
- An agent that takes a task up itself right after your start can choose or replace its role, model and place without a
  warning, such as the project's own folder in place of a worktree. The same goes for a task that was taken up while no
  window was open. Its rights, its goal and its check are always said beside the buttons to start and to stop it.
- An approval shows the command and the change as OpenCode gives them. When another plugin of yours took a part out of a
  command, such as a `cd`, or a formatter changes the file after it was written, the card doesn't say so.
- What an agent runs, runs as you. A command that you allow can read what you can read, also the password of the app's own
  server while it runs, and with it do what you can do in the app. The rules and questions keep an agent from the
  ordinary ways to do that, and not a program that hides what it does. Only a computer, a user account or a container of
  its own stops that.
- A server on another computer that is reached through a tunnel to this one counts as local, so the directory has to
  exist here too.
- An OpenCode server much newer or older than the pinned code may answer in a way this app doesn't understand. Tried
  with 2.1.2 and 2.6.7.

## Work on it

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --features opencode/live,delivery/live,overview/live,pointing/live --locked -- -D warnings
cargo test --workspace --locked
cargo clippy --target wasm32-unknown-unknown --workspace --exclude projectile-committing --exclude gallery --exclude delivery --exclude phone-server --locked -- -D warnings   # the phone runs them in its browser
cargo test -p opencode --features live --test live --locked   # with a real server: needs bun, and `bun install` in team/
cargo test -p delivery --features live --test live --locked   # the same, with the program that delivers to agents
cargo test -p overview --features live --test live --locked   # the same, with the tracker too: build it first (tracker/README.md)
cargo test -p pointing --features live --test live --locked   # the same, with a capture of the screen
cd team && bun run check
```

| Folder | What it holds |
|---|---|
| `crates/` | The app, with a crate for each part. [crates/README.md](crates/README.md) says how they fit together and whose they are |
| `format/` | How the window, the tools of agents and the tracker talk to each other, with [examples](format/README.md) that all sides test against |
| `team/` | The [team](team/README.md) of agents, the start script and the canvas's plugin |
| `dev/` | A [stand-in for a model](dev/README.md), which does what a script says |
| `docs/` | The plan and the decisions |

Every part has scenes, which are pictures of it drawn from recorded conversations, without a server:

```sh
cargo run -p gallery                                # lists them
cargo run -p gallery -- look                        # opens one: all colors, corners and styles of text
cargo run -p gallery -- look --snap look.png        # draws it to a file, also without a screen
cargo run -p gallery -- --all pictures/             # draws all of them
```

A debug build of the app can draw itself without a screen too. This is how to check a change to the interface from a
terminal, against a running server:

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
   as `v2.6.7`, and set it as `rev` for every OpenCode crate in
   `Cargo.toml`. Tags with another beginning, such as `cli-rs-`, don't ship
   the desktop app.
2. Set Rune's `rev` to the one in that commit's `packages/desktop/Cargo.toml`.
3. Replace `Cargo.lock` with that commit's `packages/desktop/Cargo.lock` and run `cargo build`, which trims it. A lock
   file made from nothing can pick library versions that OpenCode doesn't build with.
4. Copy the toolchain version from its `rust-toolchain.toml`.
5. Bring the hashes of the browser engine in `.cargo/config.toml` up to date
   ([crates/display/README.md](crates/display/README.md), "The browser").
6. Fix what no longer compiles, then run the tests with a real server (above), and record the conversations again
   ([crates/opencode/README.md](crates/opencode/README.md)). The version in `team/package.json` has to be the same.
7. Use the real window for a few minutes: move the mouse over the buttons, open and close the menus, send messages.
   Pictures drawn without a screen don't show every crash.

## License

[MIT](LICENSE). OpenCode and Rune, which this app is built with, are MIT licensed too.
