# The tracker

Keeps projects, issues, tasks, events, duels, reports, rules and what belongs to messages, such as reactions and reminders,
in one SQLite file. The window and the program that delivers to agents reach it over HTTP, and agents through its tools over
MCP. How they talk is in [format/README.md](../format/README.md), and why it is a program of its own in
[decision 0002](../docs/decisions/0002-work-tracker-as-its-own-program.md).

It is written in [Blood](https://github.com/anomalyco/blood) 0.0.25.

## Run it

```sh
blood pkg fetch
blood build tracker.main -o build/tracker
build/tracker --access ~/.local/share/projectile-committing/tracker.json --records ~/.local/share/projectile-committing/tracker.sqlite
```

Whoever starts it writes `tracker.json` first, with a free port and three new tokens
([format/README.md](../format/README.md), "Finding it and signing in"), and removes it when the tracker is stopped for good.
The tracker reads the file once, at its start. It makes the file with the records if it isn't there, for the user's eyes
only.

It runs until it is ended, and may be ended at any time: what it confirmed is on disk. It says on standard error why it
can't start, and ends with status 1. Some errors inside Blood end the whole process with status 101. Start it again then, with
the same or another port and tokens.

A backup of the running tracker is taken with SQLite's own command: `sqlite3 tracker.sqlite ".backup copy.sqlite"`. Copying the
file alone misses what is still in `tracker.sqlite-wal`.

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
blood build --dev tracker.main -o build/tracker
cargo test -p tracker --features live --test live --locked   # the window's connection against the built program: needs `sqlite3`
```

| File in `src/` | What it holds |
|---|---|
| `kinds.blood` | The kinds of records and their fields. It checks what is saved, and explains the fields to agents |
| `records.blood` | The rules for reading and changing records, whoever asks and wherever they are kept |
| `store.blood` | The interface to where records are kept |
| `sqlite.blood` | Our own store, a SQLite file |
| `server.blood` | The HTTP calls, the sign-in and the stream of changes |
| `tools.blood` | The tools of agents |
| `main.blood` | The start |
| `suite_tests.blood` | What the tracker does, through its calls and its tools, once with SQLite and once with `memory_tests.blood`, a second store for tests |
| `stores_tests.blood` | Both stores answer the same, whatever happens to them |
| `format_tests.blood` | Every example in `format/tracker/` is answered as it says |

To add a kind or a field: the example in `format/tracker/list.json` first, then `kinds.blood` and
`crates/types/src/tracker.rs`.
