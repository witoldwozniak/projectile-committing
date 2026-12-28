# The adapter for OpenCode

`Opencode` carries out the interface in `crates/types/src/agents.rs` with OpenCode's own client, `opencode-kit`. It asks
the server, takes in events and lists in any order, asks again for what wasn't answered, and tells only what is new.

| File | What it holds |
|---|---|
| `engine.rs` | Commands, what arrives, what has to be asked again, and what is news |
| `translate.rs` | OpenCode's types in ours |
| `talk.rs` | One open session: its messages, and those on their way to the server |
| `sessions.rs`, `runs.rs`, `requests.rs`, `flights.rs` | One truth out of events and lists that can be out of date |
| `catalog.rs` | The agents and models of a folder |
| `display.rs` | Calls to the display's plugin |
| `terminal.rs` | Terminals for the display. It belongs to that part, and holds only its plan so far |
| `server.rs` | Finds the server and the folder on it |
| `raw.rs` | What OpenCode's own views need until they are replaced. Nothing new may use it |
| `testing.rs`, `testing/live.rs` | For tests: a server that the test plays, and a real one with the stand-in model |

## What it can do

| Commands | Today |
|---|---|
| `Open`, `Close`, `Reload`, `Catalog`, `Stop`, `Answer`, `Viewed`, `Display` | Yes |
| `Start` | In an existing folder, without a parent or a permission mode |
| `Send` | Into the running turn (`When::Now`), text only, without a permission mode |
| Everything else | Refused as `NotSupported` |

`Catalog::shortcuts` and `Catalog::providers` are always empty. So is `Approval::always`, also where `can_always` is set:
the server sends the patterns as `save`, but `opencode-kit` keeps only whether there are any. `Session::halted` and
`Session::permissions` are never set, and neither is `Failure::used_up`: a used-up limit still looks like any other failure.

`Update::Messages` holds the newest 80 messages at most, with `older` saying that there may be more. `Update::Older`,
`Found`, `Listed`, `File`, `Changes`, `FileChanged`, `Forked`, `Queue`, `Context`, `Terminals`, `Written`, `Limits`,
`Versions`, `Usage`, `Setups` and `Done` for the refused commands never come yet.

OpenCode's call to write a file takes no version (`fs.write` in `packages/protocol/src/groups/fs.ts`). So `Write` has to
read the file and compare it first, and a change in the moment between the two is lost.

## Tests

```sh
cargo test -p opencode                               # with a server that the tests play
cargo test -p opencode --features live --test live   # with a real server: needs bun, and `bun install` in team/
```

## Recordings

`crates/types/recordings/lighthouse.jsonl` was recorded from a real server with the script
`dev/scripts/lighthouse.json`. Record it again when the types or the script change, or when OpenCode is updated:

```sh
cargo run -p opencode --example record --features testing
```

The recorder puts `/work/lighthouse` in place of the folder and fixed names in place of the two sessions' ids, so nothing
of the computer it ran on ends up in the file.
