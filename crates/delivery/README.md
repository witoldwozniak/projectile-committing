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
| `files.rs` | Files that are whole at any moment |
| `tracker.rs`, `keeper.rs` | The connection to the tracker, and the tracker's own life |
| `harness.rs` | OpenCode through the adapter, also before its server is there |
| `desktop.rs`, `sounds.rs`, `awake.rs` | The desktop over D-Bus, the sounds, and `systemd-inhibit`, each behind a trait |
| `windows.rs` | The socket for windows, and `Connection` for their end of it |
| `phones.rs` | The phones that were just paired, and the socket of the program for phones |
| `plugin/` | The OpenCode plugin with the tools `message_react` and `message_reply`, the ids of messages, the rules, and the tracker's own tools |

## How each thing arrives once

A letter is a record of the tracker that an agent has to be told of.

1. The record goes into `waiting` in `delivery.json`, together with the number of the change. The file is replaced as a
   whole. Killed before that, the program hears of the change again from the tracker.
2. The letter is sent with an id made from the tracker's `history`, the record's id and its revision, so it is the same
   however often it is sent. OpenCode adds a message with an id that it has only once. Where a post to a project goes is
   written down before that too, because an id works in one conversation only.
3. The record leaves `waiting` when OpenCode said that it has the letter.

A kill between any two of these leads to the same letter being sent again. Letters to one session go one after the other,
those to others don't wait for them. One without an answer is sent until there is one. One that is refused five times is
given up. That is always said, whatever the settings are: to every window for a day, in the timeline and on standard error.
A letter about a message waits until that can be looked up: for the list of conversations, and for one that isn't on it,
such as an archived one, up to 20 seconds each. Then it goes without the message's text.
One that has had no clear answer for ten minutes is among the `problems` in every window until it has one.

When the tracker has another `history`, an older file took the place of its records. Then none of them is news, and only
what changes from then on is told.

Notifications and sounds can't have that: the desktop doesn't say what it has shown before. The file holds what the user
was told, so a restart repeats nothing, apart from what was shown in the few milliseconds before a kill. It also knows what
is still on the screen (`notifications.json`), and takes it back when it was dealt with.

A reminder counts as told when a window or the desktop showed it. A desktop that can't be reached shows it as soon as it can,
one that refuses it is asked again each minute, and a window shows it when the user looks at one before that. It stays on Home until the user ticks it off, which also takes
it back from the screen.

All waiting is counted with a clock that only goes forward. The time of day, which can be set to anything, is used for
reminders and banked resets, and a time in the file that is still to come counts as now.

A `delivery.json` that can't be understood is put aside as `delivery.damaged-<time>.json`, and the program begins a new one and
says so for a day. Without it nothing would reach an agent, and the tracker wouldn't run either.

## Agents that start each other

At most 20 letters within an hour may start an agent between the same two conversations, and 60 from one agent to all others
(`policy.rs`). Anything from the user in one of the conversations starts the count again: a message, an answer, or
something done with a message. That is in `delivery.json` too, so a restart doesn't forget it.

- The harness says who wrote a message. One without a name counts too, because the user may have written it in another app.
  In a thread it doesn't: there it can come from the agent that started the thread.
- A request that only goes away, because its run was stopped or while nobody listened, is no answer.
- Nothing is decided before the harness told of its conversations, because what the user did there isn't known until then.

Beyond the limit the letters are kept and the user is asked, with a notification that has two buttons, and with a note with
`choices` in every window, whatever the settings for notifications are. "Let them continue" sends them. "Stop them" drops them, and
all that follow until the user does something in one of the conversations.

From one agent to one conversation 20 letters are kept. Of the ones after them only the number is, and the agent gets it in
one letter after the 20. The tracker still has them all.

## Phones that were just paired

A command that an agent runs could pair a phone. So a new one sees and does nothing until the user says on this computer that
it's theirs. The program for phones (`crates/phone`) keeps it out until then, and this one asks the user: in every window and
with a notification, whatever the settings are, with "Remove it" and "It's mine". That stays until it's answered, also after a restart.

1. The program for phones says `paired` on `delivery.sock`, with an id that is never used again, the phone's name and when it
   was paired. It says it again until it reads `paired` with that id, which comes when the phone is in `delivery.json`.
2. The user's answer goes there too, and then as one line to `phone.sock` in the data folder: `keep` or `remove`. One line comes
   back, `kept`, `removed` or `problem`. `format/phone.json` has an example of each.
   Either of them also means that the `paired` with that id was heard.
3. Without a clear answer it is asked again every ten seconds, also after a restart, and the note says why it didn't work.

The note never says that a phone can do less than it may. That it may be let in is written down before `keep` is sent, and
`keep` isn't sent when that can't be written. A no is written down before `remove` is sent too, and sent also when it can't be: the note
says so then. The ids of phones that were dealt with stay for 30 days, so a `paired` that
comes again is only confirmed.

After ten minutes without an answer the pairing ends, also when nothing ran meanwhile, and the note says that nothing got in.
The program for phones counts them too and decides: a `keep` that comes too late gets `{"kept":false}`.

The limit of this: a command of an agent runs as the same user. It can say on `delivery.sock` that the user chose "It's mine", or
stop either program. Without a sandbox for such commands nothing here can prevent that.

## The tracker's life

How it is started and stopped is in `format/README.md`. When it stops by itself it is started again at the same address with
the same tokens, because OpenCode was told of them at its start. Each start that doesn't last makes the wait before the next
one longer, from half a second to half a minute. The user is told after the third in a row, with the last line of its log, and at once when it can't start at
all: when it isn't installed, or when another program has taken its address. A second program that delivers on the same data
ends with a message. When the team is killed, the system ends this program too, and with it the tracker.

`tracker.json` is removed only when this program is told to end. When it fails, also at its start, the file stays, because the
agents that run were told of what is in it. It is written only when something in it changes, so a full disk doesn't keep a
tracker that crashed from starting again. The user is told that the tracker is out of reach after two seconds.

After a crash somebody else can sit at that address. So every connection of this program begins with a challenge that only the
tracker can answer, and the call with the token follows on the same one (`tracker::http`, which the window uses too). A `tracker.json` from before that gets the secret it
needs and keeps its address and tokens. The plugin sends the agents' token without a proof, as OpenCode itself does.

`team/start.ts` starts this program before the server, and waits up to five seconds for the tracker. Without it the team
starts too, and after three seconds the window says what doesn't work until it comes. The plugin looks for it every two seconds and tells
OpenCode where it is, so agents have its tools `tracker_list`, `tracker_save` and `tracker_remove`. The token isn't in
the server's variables, because every command of an agent would inherit those.

## What an agent reads

- A letter begins with a line that says from whom it is: the user, or an agent by its id. It says what was done to which
  message, with the message's id and its first 300 characters. Everything that somebody else wrote, a title too, stands
  behind `>` on each line, so nobody can write a line like the first one.
- Some records are told to nobody: one that somebody else than its author changed, one with something else than an emoji
  or an id where these belong, and a correction by an agent of what another one said. A correction by the user of what
  they didn't write isn't told either, and they hear why.
- The plugin adds `<message-id>msg_…</message-id>` to each message of the user, in what the model gets and not in the
  conversation. So an agent can name any of them.
- To stay quiet, an agent answers `(quiet)`. An empty answer doesn't work: OpenCode asks again, and lets the run fail the
  third time. Whoever shows messages hides an answer that is only `(quiet)`.
- What a reply belongs to and that a message was deleted doesn't start an agent. It reads it in its next run, or in the
  one that is going on.
- The rules that are on stand in `rules.json` in the data folder. The plugin adds those for all projects and for the
  agent's own to its instructions with each request, so a change holds from the next one on, also in a conversation that
  was made shorter.
- A post to a project goes to its Coordinator's conversation (`format/README.md` says which one that is), and waits until
  there is one.

## Talking to it

The window's end of it is `crates/app/src/parts/projects/delivery.rs`.

Windows connect to `delivery.sock` in the data folder (`~/.local/share/projectile-committing`), which only the user can
open. With a long home folder it is reached through that folder, opened (`crates/sockets`). Each side sends lines of JSON, and skips what it doesn't know. `format/said.json` has an example of each line that a window
sends, and `format/told.json` of each that it gets. The types are in `src/windows.rs`.

- A window says whether it has the focus and which sessions are on screen, when it opens and with each change. Without
  that, everything goes to the desktop.
- When a window closes with an approval or a question that nobody answered, that becomes a notification.
- A Worker that ends its turn with a question for the user makes no request in OpenCode. The user is told of it by the event
  of its task (`Records::questions` in `crates/types/src/tracker.rs`), as with a task that starts only once they agree. It is taken
  back when the task waits no more.
- While the screen is locked, nobody looks at a window, whatever it says. Notifications say only which project and thread
  waits then, unless the setting `words_when_locked` is on.
- A note with `choices` is answered with `chose`.
- With the focus, it gets `note` instead of a notification, and `note_gone` when that was dealt with elsewhere.
- `open` says what a click on a notification is to open. Without a window one is started, and gets it as soon as it said
  where the user is.
- Every ten seconds comes the line `"alive"`, from the same place that decides everything. After 30 seconds without any line
  `Connection` takes the program for hanging and ends, as when the program is gone. Nobody who uses it sees that line.
- `problems` has a sentence for each thing that is wrong, and `wrong` right after it the same with what it is `about`:
  `agents`, `tracker`, `letters`, `held`, `notifications`, `sounds`, `sleep` or `other`. A window that knows `wrong` leaves out `problems`.
- `rests` says that nothing that can wait should be looked for. `versions` and `limits` are what was found last.
- `"limits"` asks for what is used of the limits now, and only the one that said it gets `looked`: the plans, their `age` in
  milliseconds, why some are `missing`, and why nothing could be read since (`refused`). What was read in the last five minutes is
  told at once, also when that failed. Otherwise the harness is asked again, also while `rests` holds, and all who ask meanwhile
  get the same answer. The plugin in `team/config/usage` asks this for the Coordinator. The reasons can hold words of
  Claude's or ChatGPT's program, so whoever shows them to an agent has to leave those out.
- The program for voice says `talks` while the user or an agent talks. When its connection ends, nobody does.

## Tests

```sh
cargo test -p delivery                                 # needs dbus-daemon
cargo test -p delivery --features live --test live     # with a real OpenCode server: needs bun, and `bun install` in team/
```

The second uses a stand-in for the tracker (`tests/tracker.ts`), or the program that `PROJECTILE_COMMITTING_TRACKER` names,
such as the real one. Two of its tests kill the program: again and again at odd moments, and at the two that matter the most,
right before a letter arrives and right after.

What is asked of the adapter about limits, new versions and going on after a restart is tested only with a stand-in for it.
