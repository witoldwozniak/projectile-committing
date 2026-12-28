# How the programs talk to each other

The window, the tools of agents and the tracker share this format and no code. Each file beside this one is an example
of one exchange, and the tests of every side read the same files: `crates/types/tests/format.rs` and
`crates/display/src/canvas.rs` for the window, `team/config/canvas/format.test.ts` for the display's plugin, and
`tracker/src/format_tests.blood` for the tracker. To change the format, change the example first, then both sides.

| Between | How | Described in |
|---|---|---|
| Window and OpenCode | OpenCode's own HTTP calls and events, behind our own types | `crates/types/src/agents.rs` |
| Window and the display's plugin | Calls that OpenCode passes on to the plugin | [The display](#the-display) |
| Window and tracker | HTTP and an event stream | [The tracker](#the-tracker) |
| Agents and tracker | MCP over HTTP | [The tools of agents](#the-tools-of-agents) |
| Window and the program that delivers to agents | A file with the settings | [The settings](#the-settings) |

Times are milliseconds since the start of 1970. Names are in `snake_case`. A field that isn't there and one that is
`null` mean the same, except in an edit, where `null` as the text means that the message was deleted. A reader skips
fields it doesn't know.

## The tracker

The tracker listens on `127.0.0.1` only. In an example, `request` is what it gets, and `response` what it answers, with
`body` as JSON. The examples follow each other in the order of their revisions, on top of what `tracker/list.json` holds.

### Newer and older programs

The window, the tracker and the program that delivers to agents can be of different versions. `format` in `GET /v1/health`
is the version of the format. A reader that knows another one says so and doesn't go on.

- The version stays the same when a kind of record is added, or a field that can be left out. A reader leaves out the
  records of a kind that it doesn't know, also in `/v1/changes`, and takes in the rest. A record of a known kind that it
  can't read is an error that the user is told of.
- The tracker refuses a kind that it doesn't know, and doesn't keep a field that it doesn't know.
- Any other change, such as a new word for a status, makes it the next version.

### Finding it and signing in

The program that delivers to agents starts the tracker, and starts it again when it ends by itself:

1. It picks a free port and makes three tokens, each of at least 128 random bits and all different. It writes them with the
   address to `tracker.json` in the data folder (`~/.local/share/projectile-committing`), with rights for the user only,
   `0600`: `tracker/access.json`.
2. It starts `projectile-committing-tracker`, from `PATH` or from where `PROJECTILE_COMMITTING_TRACKER` says, with the data
   folder as the only argument. It writes the tracker's standard error to `tracker.log` there, also what Blood says when it
   ends the process. The tracker never writes a token there.
3. The tracker reads `tracker.json`, listens at that address only, and keeps the records in `tracker.sqlite` in the same
   folder. If the file is missing, isn't in the format or has wider rights, if the port is taken, or if another tracker uses
   the same records, it says so and ends with status 1.
4. `SIGTERM` ends it after the call that it is answering, with status 0. Streams of changes end then, within about a second.
   After that `tracker.json` is removed. After a crash the tracker is started again with the same file, because OpenCode
   got the token for agents when it started.

A program that finds no file, or nobody at the address, looks again after a second.

Every call but `GET /v1/health` (`tracker/health.json`) needs `Authorization: Bearer <token>`. Which token it is decides
who made a change, so nobody can sign a change with somebody else's name:

| Token | Who has it | What it opens | Its changes are by |
|---|---|---|---|
| `window` | The window | Everything but `/mcp` | `"user"` |
| `delivery` | The program that delivers to agents | Everything but `/mcp` | `{"program": "delivery"}` |
| `agents` | OpenCode, for the tools of agents | `/mcp` only | `{"agent": "<session>"}` |

The tokens keep out web pages and other users of the computer. They don't keep out an agent whose commands run as the
user, because that agent can read the file. The tracker refuses any call with an `Origin` header, which only a browser
sends.

### Records

Everything the tracker keeps is a record: an `id`, a `kind` with its `fields`, who made it and last changed it and when,
and a `revision`. `tracker/list.json` has one of each kind. The fields are explained in `crates/types/src/tracker.rs`:

| Kind | What it is |
|---|---|
| `project` | A project, found by the folder of its main checkout |
| `issue` | Something to do, with a size, a priority and a status |
| `task` | Work given to an agent, with the session that does it |
| `event` | Something that happened, for the timeline: who did what in which task and why, and what a click on it opens |
| `duel` | One task given to several models, a task for each attempt, and what the user chose |
| `report` | How a project stands. The newest one counts |
| `reaction` | An emoji on a message |
| `reply` | Says that one message answers another. All that answer the same one are its reply thread |
| `bookmark`, `reminder` | On a message. A reminder is `done` when it was due and delivered |
| `edit` | What a message says now, or that it was deleted. The newest one counts |
| `forward` | A message passed on to another session |
| `post` | What an agent wrote to another agent, or to a project's main channel |
| `rule` | What agents keep to from now on, for a project or for all, and the message it came from. Agents only suggest one |

- Whoever makes a record chooses its `id`: the kind, `_`, and at least 16 random letters or digits. The ids in the
  examples are shorter, to be read. The tracker refuses other characters.
- Every change gets the next number, counted over the whole tracker. That number is the record's `revision`.
- `position` orders issues and tasks, the smallest first. One that moves between two others gets a number halfway.
- A record refers to others by their ids. The tracker refuses an issue, a task, an event, a duel, a report or
  a rule of a project that isn't there. When a project's own record is removed, the others stay.
  A rule can name one that it contradicts in `against` (`tracker/create-against.json`). That one has to be there when it is
  named, and the name stays when it is removed later. The tracker doesn't check
  sessions and messages, because it knows nothing of the harness.

### Calls

| Call | Answer | Examples |
|---|---|---|
| `GET /v1/records` | All records, with the number of the last change. `kind`, `project`, `session` and `message` narrow it down | `tracker/list.json`, `tracker/list-some.json`, `tracker/list-project.json`, `tracker/list-session.json` |
| `GET /v1/records/{id}` | One record | `tracker/get.json`, `tracker/unknown.json` |
| `PUT /v1/records/{id}` | Makes or changes a record, and answers with it | `tracker/create.json`, `tracker/change.json`, `tracker/conflict.json`, `tracker/conflict-removed.json`, `tracker/invalid.json` |
| `DELETE /v1/records/{id}` | Nothing (204) | `tracker/remove.json` |
| `GET /v1/changes?after={number}` | Changes as they happen | `tracker/changes.json` |

What narrows a list down:

- `kind` gives the records of one kind.
- `project` gives what has that id in its field `project`: issues, tasks, events, duels, reports and
  rules. The project's own record, a post to the project and a rule for all projects aren't among them.
- `session` gives what is on a message of that session, so what has it in `on`. The task that the session does, a forward
  to it and a post to it aren't among them. `message` goes with `session` and gives what is on that one message.
- Several at once give what fits all of them. The tracker refuses anything else after the `?`, and a kind that it doesn't
  know.

With `kind=issue` or `kind=task`, a list is sorted by `position`, and with `kind=event` by `at`. Every other list is sorted
by the time that the records were made, whatever kinds are in it. Two that are equal in that are sorted by `id`.

`PUT` names the `revision` that the change was made from, or 0 for a new record. When the record has changed since, the
answer is 409 with the record as it is, and nothing is saved. When it was removed since, the answer is 409 too, with
`null` as the record. Of a removed record the tracker keeps the id and
the number of the removal, for `/v1/changes` and for good. That doesn't stop a `PUT` with revision 0 from making the record
again (`tracker/create-again.json`). A `PUT` that repeats the last one (the same fields, by the
same author, from the same revision) answers like the first, so a caller that got no answer can send it again. An answer
comes only after the change is safely on disk.

What goes wrong is said with a status, a name for the program and a message for the person: 400 `invalid`, 401
`signed_out` (`tracker/signed-out.json`), 403 `not_allowed` (`tracker/not-allowed.json`), 404 `unknown`, 409 `conflict`,
and 500 `failed` when the tracker itself couldn't, such as on a full disk. A body can have at most 4 MiB.

### Changes as they happen

`GET /v1/changes?after=N` first sends every change after number N, then each new one, as
[server-sent events](https://html.spec.whatwg.org/multipage/server-sent-events.html). A reader lists the records, then
listens from the list's `revision`, and misses nothing. After a break it goes on from the last id it saw, also with the
`Last-Event-ID` header. A number that the tracker hasn't reached is `invalid`: its file is
another one, such as an older backup, and the reader lists everything again. A record that changed twice may come once, as it
is now. A removed one comes with `null`. A
comment line comes every 15 seconds, so a reader that hears nothing for 30 connects again.

The program that delivers to agents keeps the last number it is done with, and builds the id of the message for the agent
from the record's id and revision. OpenCode adds a message with the same id only once, so doing a change again after a
crash delivers nothing twice.

### The tools of agents

OpenCode reaches the tracker as an MCP server at `/mcp` ("streamable HTTP", with the protocol versions `2025-06-18` to
`2026-07-28`), with the `agents` token as a header in its settings. It puts the session that calls a tool into the call's `_meta`, under
`ai.opencode/sessionID`. That is how the tracker knows which agent it is. It refuses a call without it
(`tracker/tool-nobody.json`). It doesn't know the agent's role: whoever needs that asks the harness about the session.

| Tool | Arguments | Example |
|---|---|---|
| `list` | Those of `GET /v1/records`, `limit` and `skip` | `tracker/tool-list.json`, `tracker/tool-list-more.json` |
| `save` | `kind`, `fields`, and `id` with `revision` to change one | `tracker/tool-save.json` |
| `remove` | `id` | `tracker/tool-remove.json` |

An agent can suggest a rule, and change or remove one that is still suggested. The tracker refuses it a rule in any other
state (`tracker/tool-rule.json`), so nothing becomes a rule without the user.

The names are short, because a harness puts the server's name in front: `tracker_list` in OpenCode, with a server named
`tracker`. `list` gives at most 100 records at once. When it leaves any out, `total` says how many there are, and
`next` which `skip` gives the next ones. If `revision` is another one then, the list has changed in between.

They answer with the same JSON as the HTTP calls, as text. A refusal comes as a text with `isError`.

## The display

The display's plugin runs inside OpenCode (`team/config/canvas`). It keeps what each session shows, gives agents the
tools to change it, and answers the window. The window sends `Command::Display` with the name of the method and its
`input`, and the adapter calls `POST /api/rpc/command-center.canvas/{method}?location[directory]={folder}` with
OpenCode's sign-in. Both ends belong to the "Display" part, and nothing in between looks inside.

| Method | Input | Example |
|---|---|---|
| `read` | `session` | `display/read.json` |
| `show` | `session`, `file` | `display/show.json`, `display/show-beside.json` |
| `resize` | `session`, `split`, `ratio` | `display/resize.json` |
| `close` | `session`, `pane` | `display/close.json` |

Each answers with the whole canvas after the change, and a refusal with its reason (`display/refused.json`). The
examples follow each other in the order `read`, `show`, `show-beside`, `resize`, `close`. After every change, the event
`rpc.command-center.canvas.changed` brings `{"session", "canvas"}`. `revision` grows with each change, so an older answer
never undoes a newer event.

The name `command-center.canvas` is the program's old one. OpenCode keeps the plugin's data under it, so with another
name every canvas would be empty.

What the display will show beside files is in `display/items.json`: folders, changes, web pages, terminals and the chats
of other sessions, with the names that `types::Item` has. A web page
with the `profile` `user` gets the user's sign-ins. The plugin never gives an agent such a page: without a profile it is
the agents' own. An editor's file and a PDF are files too.

## The settings

What the user chose for the whole app is in `~/.config/projectile-committing/settings.json`, or where `XDG_CONFIG_HOME`
puts that folder: `settings.json`. The window writes the file, always whole, by putting a new one in its place. The program
that delivers to agents reads it at its start and when it changes, and never writes it. A field that isn't there has the
value it starts with, and those are in `crates/types/src/settings.rs`. A file with a mistake in it is an error that the
user is told of, because the next change would overwrite it.

Beside it, `setups.json` holds what agents have to work with: `setups.json`. A project's part has only the lines that
differ, and they win over the general ones. A secret is always a reference and never a value, and a reader refuses
anything else. `crates/types/src/setup.rs` explains the fields.

`window.json` holds what the parts of the window keep for themselves. Nothing else reads it.
