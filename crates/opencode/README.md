# The adapter for OpenCode

`Opencode` carries out the interface in `crates/types/src/agents.rs` with OpenCode's own client, `opencode-kit`. It asks
the server, takes in events and lists in any order, asks again for what wasn't answered, and tells only what is new.

| File | What it holds |
|---|---|
| `engine.rs` | Commands, what arrives, what has to be asked again, and what is news |
| `translate.rs` | OpenCode's types in ours |
| `talk.rs` | One open session: its messages, those on their way to the server, and those that wait for the agent |
| `approvals.rs` | What OpenCode's client leaves out of an approval |
| `calls.rs` | What this adapter asks of the server by itself, where OpenCode's client can't or doesn't say who asked |
| `halts.rs`, `engine/halts.rs` | Sessions that stand still: a used-up limit, a run that was cut off, and going on later |
| `permissions.rs` | The three permission modes as OpenCode's rules |
| `files.rs` | Files, changes and terminals |
| `usage.rs` | Tokens and cost, the limits of subscriptions, new versions and models |
| `computer.rs` | What only the computer of the window can tell. A browser has none |
| `sessions.rs`, `runs.rs`, `requests.rs`, `flights.rs` | One truth out of events and lists that can be out of date |
| `catalog.rs` | The agents and models of a folder |
| `display.rs` | Calls to the display's plugin |
| `terminal.rs` | Terminals for the display. It belongs to that part, and holds only its plan so far |
| `server.rs` | Finds the server and the folder on it |
| `raw.rs` | What OpenCode's own views need until they are replaced. Nothing new may use it |
| `testing.rs`, `testing/live.rs` | For tests: a server that the test plays, and a real one with the stand-in model |

## What it does

Every command but `Setups` is carried out. What the server can't do is refused with a reason:

- A message that waits can't bring another model, agent or permission mode. The server changes those at once, in the middle
  of the work before it. Such a message comes back (`NotSent`).
- `GoOn` with a time needs a session that is `halted`.
- `Setups` is left to "Tools and project setups", which brings the plugin.
- A session with a permission mode doesn't start, and a message to it isn't sent, when the server doesn't say for sure what
  its settings forbid.
- A file outside the session's folder isn't written.

What to know about the rest:

- **Messages** come in pages of 80. Whether there are older ones is exact, apart from a conversation whose length is a
  multiple of 80: its last page is empty. After a lost connection with more than 80 new ones, the older pages are dropped
  and can be read again.
- **An approval** is told only when it is known whole (`approvals.rs`). OpenCode's client hands on a command without its
  folder and what stands around it, and a file without its change, so the adapter reads the call that asks, what "always"
  would allow, and what would run by itself. When that can't be read within a second or so, the approval comes without
  `step`, and the window has to say so.
- **The queue** holds every message that the agent hasn't read, also one for the running turn. It leaves the queue and
  joins the messages when it's read. The server can only add at the end, so `Order` and `Rewrite` take messages out and add
  them again under their old ids. If one doesn't get back in, it comes back as `NotSent`.
- **`Stop`** ends the run and nothing else starts. OpenCode's own app goes on with messages for the running turn. `GoOn`
  then sends the first message that waits, or, when none does, tells the agent to go on.
- **Going back** stops the run first. The hidden messages stay in `Talk::messages`, and `Session::rewound_to` says where
  they begin. The next message removes them.
- **Permission modes:** "ask first" asks for everything, also for reading, and only the agent's own questions pass. "Accept
  edits" lets it read, search and edit inside the folder. Files with secrets (`.env`) still ask. Rules that are none of
  the three show as `None`.
- **What the settings or the agent deny stays denied in every mode.** In OpenCode a session's rules win over both, so the
  adapter repeats those denials behind the mode's rules. It brings them up to date with every message, when the agent
  changes, and when the settings change while an agent works. A thread that an agent starts gets a copy of the rules of
  who started it. What only the thread's own agent may not do is added a moment after it began, and only while a window
  is open.
- **Files with a message:** one without `data` is a file of the project, by its path. The agent gets it, but OpenCode's
  client doesn't list it with the message afterwards.
- **Shortcuts:** the server doesn't say where a command is from. One that lies in the project's `.opencode/commands` is the
  project's, four known names are OpenCode's, and the rest is the user's. A command's message appears when the agent reads
  it.
- **`Watch`** can't be taken back. The server forgets a file after 24 hours, so the adapter renews it when some watched
  file changes, and with each new connection.
- **`Write`** reads the file and compares it first, because OpenCode's call takes no version. A change in the moment between
  the two is lost. OpenCode's client has no call for it either: the bytes go through its upload, to a path that leads to
  the file.

- **`StartTerminal` with a command** runs it in `sh`, then the person's shell, so the terminal stays.

### Sessions that stand still

- **A used-up limit** is one of OpenCode's kinds of failure (`USED_UP` in `halts.rs`), or a rate limit whose words are
  those of a subscription. Which limit and when it renews is only there when the provider said it.
- **A run that was cut off** began, never ended, and isn't worked on three seconds after the connection was made.
  `opencode serve` leaves it there, and the adapter goes on with it when `GoOnAfterRestart(true)` was sent: only when
  something happened in it within a day, and ten times in a row at most. Until the command was sent, it waits.
- **A server that runs as a service** (`opencode serve --service`, OpenCode's own app) goes on by itself as it starts, and
  has no switch for it. After `GoOnAfterRestart(false)` the adapter stops such runs as soon as it's connected. What the
  agent does before that can't be prevented, and nothing stops it while no window is open.
- **Going on later** is kept in the session's metadata under `projectile-committing`, so another window knows it. Some
  window has to be open at that time. Several send the same message id, so it arrives once.

### Usage

- Use of a single session is added up from its messages. Subscriptions cost nothing in OpenCode, so what they would have
  cost comes from the public list of prices at models.dev, which OpenCode reads too. Without it the cost is unknown.
- Claude's limits come from `claude` (the request `get_usage`) and ChatGPT's from `codex app-server`
  (`account/rateLimits/read`). Both programs use their own sign-in, and no model is called. This works only when the
  window and the server run on this computer. OpenCode's own plans come from the server.
- Banked resets without a date of expiry are left out, because `BankedReset` has to have one.
- `src/usage/*.jsonl` hold the answers for the tests. Their shapes are those that both programs describe, with made-up
  numbers: neither was tried with a real subscription.
- New versions are looked up in the npm registry. The models of the last time are kept in
  `~/.local/state/projectile-committing/models.json`.

## Tests

```sh
cargo test -p opencode                               # with a server that the tests play
cargo test -p opencode --features live --test live   # with a real server: needs bun, and `bun install` in team/
```

A test that needs programs of the computer gives the adapter a `Computer` of its own (`Opencode::on_computer`).

## Recordings

`crates/types/recordings/lighthouse.jsonl` was recorded from a real server with the script
`dev/scripts/lighthouse.json`. Record it again when the types or the script change, or when OpenCode is updated:

```sh
cargo run -p opencode --example record --features testing
```

The recorder puts `/work/lighthouse` in place of the folder and fixed names in place of the two sessions' ids, so nothing
of the computer it ran on ends up in the file.
