# The tracker

Keeps projects, issues, tasks, events, duels, reports, rules and what belongs to messages, such as reactions and
reminders, in one SQLite file. The window and the program that delivers to agents reach it over HTTP, and agents through
its tools over MCP. How they talk is in [format/README.md](../format/README.md), and why it is a program of its own in
[decision 0002](../docs/decisions/0002-work-tracker-as-its-own-program.md).

It is written in [Blood](https://github.com/anomalyco/blood) 0.0.25.

## Run it

```sh
blood pkg fetch
blood build tracker.main -o build/projectile-committing-tracker
build/projectile-committing-tracker ~/.local/share/projectile-committing
```

The argument is the data folder. It has to hold `tracker.json` with the address, the tokens and the proof. What it looks like, who
writes it and who starts the tracker is in [format/README.md](../format/README.md), "Finding it and signing in". The
records are in `tracker.sqlite` in the same folder, made if it isn't there, for the user's eyes only. Beside it stands
`tracker.sqlite.note`, which says how far the changes had come. With it the tracker notices at its start that an older
file took the place of the records.

What the tracker confirmed is on disk, however it ends. Some errors inside Blood end the whole process with status 101.

A backup of the running tracker is taken with SQLite's own command: `sqlite3 tracker.sqlite ".backup copy.sqlite"`.
Copying the file alone misses what is still in `tracker.sqlite-wal`. To put a backup back, stop the tracker, remove
`tracker.sqlite-wal` and `tracker.sqlite-shm`, and copy the backup to `tracker.sqlite`.

## Work on it

Blood needs Clang 16 or newer. Its installer from the pinned release:

```sh
curl -fsSL https://raw.githubusercontent.com/anomalyco/blood/v0.0.25/tools/install/install.sh -o install.sh
sh install.sh --version 0.0.25
```

From this folder:

```sh
blood pkg fetch   # once, and after `package.lock` changed
blood check && blood lint
blood test
blood build --dev tracker.main -o build/projectile-committing-tracker
cargo test -p tracker --features live --test live --locked   # the window's connection against the built program: needs `sqlite3`
```

| File in `src/` | What it holds |
|---|---|
| `kinds.blood` | The kinds of records and their fields. It checks what is saved, and explains the fields to agents |
| `records.blood` | The rules for reading and changing records, whoever asks and wherever they are kept |
| `store.blood` | The interface to where records are kept |
| `sqlite.blood` | Our own store, a SQLite file |
| `note.blood` | The note beside that file |
| `server.blood` | The HTTP calls, the sign-in and the stream of changes |
| `tools.blood` | The tools of agents |
| `main.blood` | The start and the stop |
| `suite_tests.blood` | What the tracker does, through its calls and its tools, once with SQLite and once with `memory_tests.blood`, a second store for tests |
| `stores_tests.blood` | Both stores answer the same, whatever happens to them |
| `format_tests.blood` | Every example in `format/tracker/` is answered as it says |

To add a kind or a field: the example in `format/tracker/list.json` first, then `kinds.blood` and
`crates/types/src/tracker.rs`.

## Known limits

- The tracker takes at most 256 connections. Any program on this computer can hold them without a token, for 10 seconds at a
  time, and keep others out. Blood's `http` package has one limit for all connections, so none can be kept for those who
  have shown a token.
- Whoever gets the token for agents can act as any of them ([format/README.md](../format/README.md), "Finding it and signing
  in").
