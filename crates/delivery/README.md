# Delivery to agents

`projectile-committing-delivery` is a small program without a model that runs beside the window, also while no window is
open. It

- starts the tracker, and starts it again when it stops;
- tells agents what is done with their messages: reactions, replies, corrections, forwarded messages and posts;
- hands on the rules that the user made out of corrections;
- is the only one that sends system notifications, and plays the sounds;
- keeps the computer awake while an agent works, and looks for limits and new versions now and then.

```sh
cargo install --path crates/delivery --locked
projectile-committing-delivery --try    # one notification, each sound, and ten seconds of staying awake
projectile-committing-delivery --help   # the variables it reads
```

What goes wrong is written to standard error and said to every open window.

| File | What it holds |
|---|---|
| `service.rs` | Every decision. It starts no threads, so the tests play everything around it, and the clock |
| `policy.rs` | Every limit: how long, how often, how much |
| `letters.rs` | What an agent is told, and the id of it |
| `notices.rs` | Which setting lets through what, in which way, and with which sound |
| `memory.rs` | What has to survive a kill |
| `tracker.rs`, `keeper.rs` | The connection to the tracker, and the tracker's own life |
| `harness.rs`, `tell.rs` | OpenCode through the adapter. `tell.rs` goes when the adapter carries out `Command::Tell` |
| `desktop.rs`, `sounds.rs`, `awake.rs` | The desktop over D-Bus, the sounds, and `systemd-inhibit`, each behind a trait |
| `windows.rs` | The socket for windows, and `Connection` for their end of it |
| `plugin/` | The OpenCode plugin with the tools `message_react` and `message_reply`, the ids of messages and the rules |

## How each thing arrives once

A letter is a record of the tracker that an agent has to be told of.

1. The record goes into `waiting` in `delivery.json`, together with the number of the change. The file is replaced as a
   whole. Killed before that, the program hears of the change again from the tracker.
2. The letter is sent with an id made from the record's id and its revision, so it is the same however often it is sent.
   OpenCode adds a message with an id that it has only once.
3. The record leaves `waiting` when OpenCode said that it has the letter.

A kill between any two of these leads to the same letter being sent again. Letters to one session go one after the other,
those to others don't wait for them. One without an answer is sent until there is one. One that is refused five times is
given up, and the user is told.

Notifications and sounds can't have that: the desktop doesn't say what it has shown before. The file holds what the user
was told, so a restart repeats nothing, apart from what was shown in the few milliseconds before a kill.

## The tracker's life

How it is started and stopped is in `format/README.md`. When it stops by itself it is started again at the same address with
the same tokens, because OpenCode was told of them at its start. Each start that doesn't last makes the wait before the next
one longer, from half a second to half a minute. The user is told after the third in a row, and at once when it can't start at
all: when it isn't installed, or when another program has taken its address. A second program that delivers on the same data
ends with a message.

## What an agent reads

- A letter says who did what to which message, with the message's id and its first 300 characters. What others wrote is
  marked with `>` on each line.
- The plugin adds `<message-id>msg_…</message-id>` to each message of the user, in what the model gets and not in the
  conversation. So an agent can name any of them.
- To stay quiet, an agent answers `(quiet)`. An empty answer doesn't work: OpenCode asks again, and lets the run fail the
  third time. Whoever shows messages hides an answer that is only `(quiet)`.
- What a reply belongs to and that a message was deleted doesn't start an agent. It reads it in its next run, or in the
  one that is going on.
- The rules that are on stand in `rules.json` in the data folder. The plugin adds those for all projects and for the
  agent's own to its instructions with each request, so a change holds from the next one on, also in a conversation that
  was made shorter.
- A post to a project goes to its latest conversation with the agent `coordinator`, and waits until there is one.

## Talking to it

Windows connect to `delivery.sock` in the data folder (`~/.local/share/projectile-committing`), which only the user can
open. Each side sends lines of JSON, and skips what it doesn't know. `format/said.json` has an example of each line that a window
sends, and `format/told.json` of each that it gets. The types are in `src/windows.rs`.

- A window says whether it has the focus and which sessions are on screen, when it opens and with each change. Without
  that, everything goes to the desktop.
- With the focus, it gets `note` instead of a notification, and `note_gone` when that was dealt with elsewhere.
- `open` says what a click on a notification is to open. Without a window one is started, and gets it as soon as it said
  where the user is.
- `rests` says that nothing that can wait should be looked for. `versions` and `limits` are what was found last.
- The program for voice says `talks` while the user or an agent talks. When its connection ends, nobody does.

## Tests

```sh
cargo test -p delivery                                 # needs dbus-daemon
cargo test -p delivery --features live --test live     # with a real OpenCode server: needs bun, and `bun install` in team/
```

The second uses a stand-in for the tracker (`tests/tracker.ts`), or the program that `PROJECTILE_COMMITTING_TRACKER` names,
such as the real one. Two of its tests kill the program: again and again at odd moments, and at the two that matter the most,
right before a letter arrives and right after.
