# Projectile Committing

A desktop app for working with coding agents: programs that read, write and run code for you, driven by an AI model. You
talk to them in channels, watch what they do, and see the files, pages and changes beside the chat. You choose the model
and the company behind it, and can change both in the middle of a conversation.

![The window: projects and channels on the left, a conversation with a question to allow a command in the middle, and a
document on the right](docs/app.png)

*A real window with a made-up project, and a stand-in for the model. The Coordinator has given the work to a Worker, which asks
before it opens a pull request.*

**It is an experiment.** Expect it to break. It runs on Linux. A swarm of agents is building it from [one plan](docs/plan.md), and
it has been tried far more by programs than by people ([what nobody has tried yet](#what-nobody-has-tried-yet)).

[OpenCode](https://github.com/anomalyco/opencode) runs the agents, and [Rune](https://github.com/anomalyco/rune) draws the window.
The project isn't made by the OpenCode team and isn't affiliated with it, nor with Discord or T3 Code, whose interfaces it learns
from.

## How it goes

1. **You write what you want** to the Coordinator, an agent that leads the work of a project. Each project has one.
2. **It hands the work out.** A Worker is an agent with one task. It works in a copy of the project of its own (a Git
   worktree), so several can work at once. Each has a channel, which says what it is up to.
3. **They ask when they have to.** Depending on how you set it, an agent asks before it runs a command or changes a file. The
   request stands where you write, and on Home.
4. **You look at the result** beside the chat. Click a changed line and write a comment, and it goes to the agents.
5. **Another agent reviews it,** and the Coordinator merges it once that one agrees and the tests have passed.
6. **You were away?** Home says what needs you, what ended meanwhile and what works now, in all projects. The rest is one click away.

You can also leave the team out and only talk with one agent.

## What it does

**Talking with agents**

- Write while an agent works: the message goes into its work, or waits until it is done. Escape stops the agent.
- React to a message, reply to it, pass it on to another channel, correct it, or be reminded of it. The agents are told.
- "Rewind to here" goes back to an earlier message, with or without the files.
- `/` lists the commands, and `@` names a thread, a file or a model.
- Two chats stand side by side, such as the Coordinator's and a Worker's.
- What you typed isn't lost when the window closes or crashes. A message that didn't arrive comes back to you.
- [Talk instead of typing](crates/voice/README.md): dictate a message, or switch a conversation to voice and hear the answers. Listening and
  speaking happen on your computer. Approvals are read out and never given by voice.
- [Draw on the screen while you speak](crates/pointing/README.md), and the agent gets the pictures and the words.

**The display, beside the chat**

- You and the agents open things there: files, changes in the code, web pages, PDFs, terminals.
- [Editors](crates/editors/README.md) for documents, sheets, whiteboards, slides, designs, tables of data and 3D models. You and an agent can
  change a file at the same time. Each is an ordinary file in an open format.

**Keeping the overview**

- Tasks: start, stop and add them under "Tasks" on Home, or add one with `/task`.
- [Duels](crates/duel/README.md): several models do the same task. You choose the best without knowing whose it is.
- [The overview](crates/overview/README.md): a model writes a few sentences about how each project stands. It has no tools, so it can only write.
- Limits, tokens and cost, by model, project and thread. What a provider doesn't tell is "unknown".
- [What agents may use](team/config/setups/README.md): for each project, the command-line tools and how far agents may go with each, variables, and
  secrets by reference.
- [On an iPhone](crates/phone-server/README.md): the same conversations and requests, in the phone's browser, while the app runs on your computer.

**The window**

- It follows the size of your desktop's text, or a size that you pick. It is always dark. A setting makes the motion less.
- Ctrl+K finds commands, and Ctrl+F channels and messages. F6 goes from one area of the window to the next.

[docs/window.md](docs/window.md) goes through every area of the window.

## Before you trust it

- **What an agent runs, runs as you.** A command that you allow can read what you can read, also the password of the app's own
  server while it runs, and with that do what you can do in the app. The rules and questions keep an agent from the ordinary ways
  to do that. They don't look into a script, so one that an agent writes and runs can read and
  change all that you can, also this app's own files with its sign-ins. Its limits for agents stay as they are then: they change only in the
  window, and it asks you when something else changed their file. Only a computer, a user account or a container of its own
  does.
- **An agent can't set up this computer in the app:** the page "Set up" is no tool, and the server of the agents doesn't know of it.
  But a command of an agent runs as you, so it could start the same installers itself. What stands in between is your answer
  to the command, and the password that your desktop asks for.
- **"Always allow" allows more than the command you see,** for every agent in the project, and can't be taken back in the app. The card shows
  the rule before you confirm it. It doesn't offer it when it isn't known what the rule covers or what will run. For one file it covers all files,
  except those with secrets such as `.env`, and a change of those from which Git or OpenCode takes programs or settings, such as
  `.git/config` and `opencode.json`: these are asked about each time.
- **A secret that you give a project is in the hands of its agents.** Where a command prints it, the app hides it, also as hex, Base64 and
  other forms that programs print by themselves. That is against accidents: an agent that wants to can print it changed or in pieces.
  Only leaving the secret out, or a sandbox, prevents that.
- **What you write goes to the provider of the model** that you picked, as in any other program for agents. Who that is stands in the list
  of models.
- **A page from the web** in the built-in browser can send requests to programs on this computer. Those of this app give away nothing
  of yours without a password or a key. A program of yours that asks for none, such as a development server, may answer.
  Whether the browser asks you first, nobody has tried.

## Install it

You need Linux with an x64 processor, about 6 GB of space, and an account with a provider of models: a subscription or a key.
The way it is meant to be used is with the team: the Coordinator, the Workers and their tools.
**[team/README.md](team/README.md) has all the steps.** In short, once the programs that it names are installed:

```sh
git clone https://github.com/witoldwozniak/projectile-committing
cd projectile-committing/team
bun install
bun start connect      # once for each provider of models
bun run install-app    # 15 to 25 minutes. It says what is missing, and asks before it installs anything else
```

Then open **Projectile Committing** from the app menu.

### Without the team

The window alone works with any OpenCode server. You need [rustup](https://rustup.rs), which picks the Rust version from
`rust-toolchain.toml`, a C compiler, and [OpenCode](https://github.com/anomalyco/opencode), where providers and models are set up. Start
the server in one terminal, and it says its address and a password:

```sh
opencode serve
```

In another one, in the folder of this repository:

```sh
export OPENCODE_SERVER_PASSWORD=...        # the one that the server said
cargo run -- ~/some/project                # Home, with this project in the strip
cargo run -- --new ~/some/project          # a new conversation in this project
cargo install --path crates/app --locked   # installs the command `projectile-committing`
```

The first build takes between 5 and 15 minutes. The window looks for the OpenCode service registered on this computer, then at
`http://127.0.0.1:4096`. `OPENCODE_SERVER_URL` names another address. A server on another computer needs the directory's full path
there.

Such a server has no tasks, reports, reactions, reminders or duels. They need the [tracker](tracker/README.md) and the team's plugins.
For agents to use the display, it needs the display's plugin. Run `bun install` in `team/`, then name the plugin's folder in the server's
`opencode.json`:

```json
{ "plugins": [{ "package": "/path/to/projectile-committing/team/config/canvas", "options": { "panes": 6 } }] }
```

`panes` is the most tabs that agents may open. Without the plugin, the display says what is missing.

## What nobody has tried yet

The app is tested with a real OpenCode server, a real window and a [stand-in for the model](dev/README.md). As far as anybody has written down,
none of this was tried for real:

- a real model that finishes a task with the team, and real subscriptions;
- a desktop with KDE Plasma on Wayland, or with an AMD graphics card;
- a microphone, and Hex, the program that turns speech into text;
- an iPhone over Tailscale;
- real accounts of GitHub, Proton Pass and Cloudflare.

## Known limits

- The list of projects has only those with a conversation that isn't archived, and those that you added with "+".
- The search looks through the conversations that you opened since the window started.
- A new conversation starts with OpenCode's default model, unless the settings name another.
- A PDF can be read, searched and copied from, and not changed.
- Pictures inside a Markdown file show only their description.
- On Linux, what you draw on a recording comes without the file and line, because Hex doesn't say where the marks are.
- An OpenCode server much newer or older than the pinned code may answer in a way this app doesn't understand. Tried with
  2.1.2 and 2.6.7.

[docs/limits.md](docs/limits.md) has the rarer ones.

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
| `team/` | The [team](team/README.md) of agents, the start script and the display's plugin |
| `dev/` | A [stand-in for a model](dev/README.md), which does what a script says |
| `docs/` | The plan, the decisions, and [the words of the app](docs/words.md), for whoever writes a text that a person reads |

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
OpenCode server without a paid model, follow [dev/README.md](dev/README.md). `bun dev/hot.ts` puts what you change into the open
window (the same file, "While you change the window").

### Updating OpenCode and Rune

Both are unstable, so `Cargo.toml` pins each to one commit: those of an OpenCode release, because people use that pair
every day. The commits between releases can hold a Rune that crashes. To move:

1. Pick the commit of an [OpenCode release](https://github.com/anomalyco/opencode/releases) tagged `v<version>`, such
   as `v2.6.7`, and set it as `rev` for every OpenCode crate in
   `Cargo.toml`. Tags with another beginning, such as `cli-rs-`, don't ship
   the desktop app.
2. Set Rune's `rev` to the one in that commit's `packages/desktop/Cargo.toml`, also in `dev/hot/Cargo.toml`, and run
   `cargo build --manifest-path dev/hot/Cargo.toml`. The version of `dx` in `dev/hot.ts` is the one that Rune's `rune doctor` wants.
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
