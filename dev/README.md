# Trying things without a paid model

`model.ts` is a stand-in for a model. A script decides what it answers: any text, any thoughts, any tool with any input,
or a refusal, for as many models as you like. Only the coordinator changes it.

## With a script

```json
{
  "title": "Lamps",
  "rules": [
    { "said": "Check the lamp", "turns": [
      { "think": "Where is it?", "tools": [{ "name": "read", "input": { "path": "rooms.md" } }] },
      { "text": "It is lit." }
    ] },
    { "model": "small", "turns": [{ "text": "The small model says yes." }], "again": true }
  ]
}
```

A call takes the first rule that fits: the `model` that is called, words that the user `said` last, words in the
`system` text. Each call takes the rule's next turn, so a turn with tools is followed by the turn for their results.
After the last turn the rule doesn't fit any more, unless it may start `again` with the user's next message. A call that
no rule fits fails and says why. With `"otherwise": "words"` it does what the words in it ask for (below). All fields are
in `Script`, `Rule` and `Turn` in `model.ts`.

- A test in Rust takes a script as JSON: `Live::start` in `crates/opencode/src/testing/live.rs` starts the model and a
  real OpenCode server with it, with the models `standin` (efforts `low` and `high`) and `other`.
- A test in TypeScript calls `standIn(script)`, and finds what was asked in `calls`.
- By hand: `bun dev/model.ts --script dev/scripts/lighthouse.json`.

What a subagent finds comes to the agent that started it as a new message of the user, which starts with
`<background-result`. A script with subagents needs a rule for it.

## With the window

Without a script, the words of a message decide, such as `run`, `ask`, `subagent`, `slow` or
`show README.md right line 10-20`. The full list is at `byWords` in `model.ts`.

1. Give the server a home of its own, so nothing touches your OpenCode. In `$H/.config/opencode/opencode.json`:

   ```json
   {
     "update": "disable",
     "share": "disabled",
     "model": "standin/standin",
     "providers": {
       "standin": {
         "name": "Stand-in",
         "package": "@opencode/ai/providers/openai-compatible",
         "settings": { "baseURL": "http://127.0.0.1:4555/v1", "apiKey": "none" },
         "models": { "standin": { "name": "Stand-in" } }
       }
     },
     "permissions": [{ "action": "shell", "resource": "*", "effect": "ask" }],
     "plugins": [{ "package": "/path/to/this/repository/team/config/canvas", "options": { "panes": 6 } }]
   }
   ```

   For the same model through two providers, add a second entry under `providers` with another name and the same
   `baseURL`. For a limit that is used up, let a rule of a script fail with the status 429: `"fail": { "status": 429,
   "message": "Usage limit reached" }`. How OpenCode takes that wasn't tried yet.

2. Run `bun install` in `team/`, then start the model, the server and the window, each in a terminal of its own:

   ```sh
   bun dev/model.ts
   cd "$PROJECT" && env -i PATH="$PATH" HOME="$H" OPENCODE_SERVER_PASSWORD=test OPENCODE_DISABLE_FREE_MODELS=1 \
     /path/to/this/repository/team/node_modules/@opencode/cli-linux-x64/bin/opencode serve --port 4556
   OPENCODE_SERVER_URL=http://127.0.0.1:4556 OPENCODE_SERVER_PASSWORD=test cargo run -- "$PROJECT"
   ```

## While you change the window

```sh
bun dev/hot.ts              # with a server of its own and the stand-in for a model
bun dev/hot.ts ~/some/project
```

It opens the window and puts what you change in `crates/` into it while it is open. The conversation, what you typed and where you
scrolled stay. The first time it builds for as long as a first `cargo run`, later the window is there after about 10 seconds.

- **Needs:** what the README asks for, `bun install` in `team/`, and `dx` 0.7.10. When `dx` isn't there, it says how to install it.
- **Changes inside of functions** go into the open window. All others, such as a new field, a new file or `Cargo.toml`, start it
  again by themselves, and so does a change that the window can't take. Tests, a crate's README and crates that aren't in the window do nothing. Then conversations and unfinished messages come
  back, but not where you were. Rune's own check decides (`dev/hot`).
- **A build error** stands in the terminal, and the window keeps the code from before. When the linker misses a symbol
  although the code is right, change something and save, and it is built again.
- **One at a time** for each copy of the repository. When it was killed with its window still open, it says how to end that first.
- **A changed file outside of `crates/`** that is built in, such as one in `format/`, isn't noticed. Start the command again.
- **Your data isn't touched.** The window has a home of its own in `target/hot/home`, with its settings and what it keeps, and so has
  the server with its conversations. The stand-in works in `target/hot/project`, or in the project that you name: it can change files there. The app that is
  installed can run beside it. There is no tracker and no team, so tasks and duels say that they are missing.
- **With `OPENCODE_SERVER_URL`** (and `OPENCODE_SERVER_PASSWORD`) it uses that server, whose conversations and models are real. The
  window's settings are still its own.

Nothing of it is in the app: it works on a copy of the sources in `target/hot`, and only the copy's `Cargo.toml` turns on Rune's
feature `hot`. While it runs, `dx` listens on a port that only this computer reaches. `dx` tells its makers how it is used, unless
somebody forbids it, which `hot.ts` does. `cargo clean` deletes all of it.

Seconds from saving to the new picture, on 4 cores without a graphics card. The last column is a normal build and a new window:

| Changed | Into the open window | `cargo build`, new window |
|---|---|---|
| `crates/app` | 3.5 | 3.5 |
| `crates/duel` | 4 | 5 |
| `crates/projects` | 5 | 5.5 |
| `crates/look` | 12 to 15 | 6 |

`dx` builds the crates that use a changed one after the other, where Cargo builds them side by side, and from then on it builds them with every
change. So after a change in `look` each change takes as long, until the window starts again. When that is in the way, start the command again.

## The whole app once

`whole.ts` goes from a new task to a merged change in the real window, with an approval, a comment on a changed line, a
question and a report on Home. Then two models work against each other in a duel, up to the choice. It uses the real start script, OpenCode's server with the team's roles and plugins, the tracker and the
program that delivers. Only the model, GitHub and Proton Pass are stand-ins. The window is on a virtual screen, and `xdotool`
moves its pointer and presses its keys. Where a button is, the window says itself, on the inspect socket that Rune has in a
debug build (`window.ts`). It takes about half a minute, and GitHub does it for each pull request (the job `whole`).

That something is in the window means that it is in the tree of its elements. What is there and can't be seen, such as a
card that is fully transparent, passes. The pictures show it.

```sh
mkdir -p /tmp/programs && cp target/debug/projectile-committing{,-delivery} tracker/build/projectile-committing-tracker /tmp/programs
bun dev/whole.ts /tmp/programs /tmp/pictures   # a picture after each step, and the logs
STAY=600 bun dev/whole.ts /tmp/programs /tmp/pictures   # when a step fails, everything stays open for ten minutes
```

When a click leads nowhere, two logs say what happened, with the same clock, in milliseconds since 1970. The script
writes `click <time> <what> at <where>` for each click. The window, started with `PROJECTILE_COMMITTING_TRACE` in its
environment, writes `trace <time> <what it did>` into its log, which is in `windows.log`: where it went, and when a list on Home
opened or closed.
GitHub shows those logs to everybody, so the window's lines name only the kind of a place and the list, never a project,
a conversation or anything that somebody wrote (`crates/host/src/trace.rs`).

It needs `bun install` in `team/`, and `xvfb`, `xdotool`, `imagemagick`, `libxkbcommon-x11-0` and `mesa-vulkan-drivers`.

## On a computer without a screen

On a computer without a screen, such as a cloud session, let the window draw itself (`--snap`, README.md, "Work on it").
To use the real one there, start `Xvfb :7 -screen 0 1400x900x24` and run it with `DISPLAY=:7 WAYLAND_DISPLAY=`, and with
`VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json` when it has no graphics card. `xdotool` clicks and types, and
`import -window root window.png` takes a picture.
Ubuntu needs the packages `xvfb`, `xdotool`, `libxkbcommon-x11-0` and `mesa-vulkan-drivers` for it.

# Looking for what ends the app

Two tests use the app at random and fail when it ends:

- `no_scene_ends_whatever_is_pressed_before_a_frame` (`crates/gallery/src/main.rs`) presses several things at once in the
  scenes of all parts, except those of PDFs. A new scene is in it by itself. It does the same every time, so it is one of
  the normal tests.
- `nothing_ends_the_window_whatever_comes_when` (`crates/app/src/app/random.rs`) uses the whole window, with a server, a
  tracker and a delivery program that are played. It doesn't do the same every time, not even with the same number: files
  are read on threads, and some things wait by the clock. In the normal tests it could fail for a change that has nothing to
  do with it, so it only runs by hand.

A third one looks after what somebody types. `what_somebody_types_ends_up_where_they_typed_it`
(`crates/app/src/app/random/rules.rs`) plays somebody who writes, sends, renames, searches, answers, connects services with keys and
fills in the page "Set up", while agents ask and show things, conversations are deleted and the window changes its size.
Every letter is another one, and after each step these rules hold:

- A letter is in the message, the answer or the field that it was typed in, once, and in no other conversation.
- When that field goes away under whoever types, what they type next stands in the message of the chat that got the
  keyboard, whole and in order. Only the letters that came before the window was drawn without it can still be in the message
  that they were typed in. No key of the same run of typing sends it.
- No button gets the keyboard while somebody writes.
- A message goes to the conversation that it was written in, once, and only when somebody pressed Enter there. What an
  agent has read never comes back as a draft. What nobody read moves with the rest when its conversation is deleted.
- A request is answered only by a click on its button, and not within half a second of when it came into sight.
- A key for a service, typed on the page "Accounts", is in one command, the one that hands it over, once and whole. No
  letter of it is in a message, in another field or command, in the words that a screen reader finds, or in a file that the
  window keeps. Its field has the keyboard as soon as it is there, and goes only when the key is saved or somebody leaves it.
- What stands in the fields of a row on the page "Set up" goes to the program behind it when somebody presses its button,
  whole and once. For the token of GitHub, the same goes as for a key. The page gives nobody the keyboard when it opens.
  A button does nothing within half a second of when its row changed.
- When somebody clicks a button, and it goes, Tab or Shift+Tab and Enter send no message. Every window ends with this.

It says how often each thing happened, and fails when one never did. It runs only by hand, for the
same reason as the second one. It doesn't cover: taking back letters, the place of the cursor in a text, pasting, files
and chips, text files, tables and web pages on the display, what is typed while a terminal or an editor opens (`crates/display/src/tests.rs` does), terminals, dictation, more than one window, and answers given
with the keyboard. Of the page "Accounts", it doesn't cover a sign-in in the browser, its code, what else a service asks, and
what a real server keeps or logs of a key. Of the page "Set up", it plays the program behind it, with rows for Git and for the
token only.

Before a release, or after a change to how something opens and closes or to where the keyboard goes, let them run for longer:

```sh
RANDOM_SECONDS=1800 RANDOM_FROM=1000000 cargo test -p projectile-committing nothing_ends_the_window -- --ignored --nocapture
RANDOM_SECONDS=1800 RANDOM_FROM=1000000 cargo test -p projectile-committing what_somebody_types -- --ignored --nocapture
RANDOM_SECONDS=600 RANDOM_FROM=1000000 cargo test -p gallery no_scene_ends -- --nocapture
```

`RANDOM_FROM` is the number of the first window or try. Take another one each time. A failure says what was done last. Write
a test for that in the part that ended. There the state has to change between `key` and `frame`: `Runtime::update` draws
first and hides it.

All run in a process of their own with an empty home, which finds no programs and no desktop. What asks the environment for
a proxy, such as the download of the browser, gets into no network. The two for what ends the app don't cover terminals, web
pages, real PDFs, or a wrong picture.
