# How the programs talk to each other

The window, the tools of agents and the tracker share this format and no code. Each file beside this one is an example
of one exchange, and the tests of every side read the same files: `crates/types/tests/format.rs` and
`crates/display/src/canvas.rs` for the window, `team/config/canvas/format.test.ts` for the display's plugin, and later
the tracker's own. To change the format, change the example first, then both sides.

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
`body` as JSON.

### Finding it and signing in

Whoever starts the tracker picks a free port and makes three tokens, each of at least 128 random bits. It gives them to
the tracker, and writes them with the address to `tracker.json` in the data folder
(`~/.local/share/projectile-committing`, with rights for the user only, `0600`): `tracker/access.json`. The file is
removed when the tracker stops. A program that finds no file, or nobody at the address, looks again after a second.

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
  examples are shorter, to be read.
- Every change gets the next number, counted over the whole tracker. That number is the record's `revision`.
- `position` orders issues and tasks, the smallest first. One that moves between two others gets a number halfway.
- A record refers to others by their ids. The tracker refuses an issue, a task, an event, a duel or a report of a
  project that isn't there. It doesn't check sessions and messages, because it knows nothing of the harness.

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
- Several at once give what fits all of them.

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
`signed_out` (`tracker/signed-out.json`), 403 `not_allowed` (`tracker/not-allowed.json`), 404 `unknown`, 409 `conflict`.

### Changes as they happen

`GET /v1/changes?after=N` first sends every change after number N, then each new one, as
[server-sent events](https://html.spec.whatwg.org/multipage/server-sent-events.html). A reader lists the records, then
listens from the list's `revision`, and misses nothing. After a break it goes on from the last id it saw, also with the
`Last-Event-ID` header. A record that changed twice may come once, as it is now. A removed one comes with `null`. A
comment line comes every 15 seconds, so a reader that hears nothing for 30 connects again.

The program that delivers to agents keeps the last number it is done with, and builds the id of the message for the agent
from the record's id and revision. OpenCode adds a message with the same id only once, so doing a change again after a
crash delivers nothing twice.

### The tools of agents

OpenCode reaches the tracker as an MCP server at `/mcp` ("streamable HTTP", protocol version `2025-06-18`), with the
`agents` token as a header in its settings. It puts the session that calls a tool into the call's `_meta`, under
`ai.opencode/sessionID`. That is how the tracker knows which agent it is. It refuses a call without it
(`tracker/tool-nobody.json`). It doesn't know the agent's role: whoever needs that asks the harness about the session.

| Tool | Arguments | Example |
|---|---|---|
| `tracker_list` | Those of `GET /v1/records` | `tracker/tool-list.json` |
| `tracker_save` | `kind`, `fields`, and `id` with `revision` to change one | `tracker/tool-save.json` |
| `tracker_remove` | `id` | `tracker/tool-remove.json` |

An agent can suggest a rule, and change or remove one that is still suggested. The tracker refuses it a rule in any other
state (`tracker/tool-rule.json`), so nothing becomes a rule without the user.

They answer with the same JSON as the HTTP calls, as text. A refusal comes as a text with `isError`.

## The display

The display's plugin runs inside OpenCode (`team/config/canvas`). It keeps what each session shows, gives agents the
tools to change it, and answers the window. The window sends `Command::Display` with the name of the method and its
`input`, and the adapter calls `POST /api/rpc/command-center.canvas/{method}?location[directory]={folder}` with
OpenCode's sign-in. Both ends belong to the "Display" part, and nothing in between looks inside.

| Method | Input | Example |
|---|---|---|
| `read` | `session` | `display/read.json` |
| `show` | `session`, `item`, `beside` | `display/show.json`, `display/show-tab.json`, `display/show-beside.json` |
| `open` | `session`, `tab` | `display/open.json` |
| `close` | `session`, `tab` | `display/close.json` |
| `resize` | `session`, `ratio` | `display/resize.json` |
| `typing` | `session`, `path`, `until` | `display/typing.json` |

Each answers with the whole display after the call, and a refusal with its reason (`display/refused.json`). The examples
follow each other in the order `read`, `show`, `show-tab`, `show-beside`, `resize`, `open`, `typing`, `close`. After every
change, the event `rpc.command-center.canvas.changed` brings `{"session", "canvas"}`. `revision` grows with each change, so
an older answer never undoes a newer event.

A display has at most two `sides`, from left to right, and `ratio` is the left one's share of the width. Each has tabs, of
which one is `open`. `front` is the side that was used last: new tabs go there, and a window without room for two shows
all tabs as if they were on one side. A tab says what it shows (`item`), who opened it (`by`, `user` or `agent`), and at
which revision it was last asked for (`shown`), so that a window knows when to scroll to its lines again. Showing what is
there already brings its tab forward. With `beside`, a new tab goes to the other side.

`typing` says until when the user works on a file, in milliseconds since 1970 and at most ten minutes ahead. Until then
agents can't change that file with their file tools, cover its tab or close it. The window says so again while it goes on,
and a time that has passed ends it. The plugin forgets it when the server restarts.

The kinds of items are in `display/items.json`: files, folders, changes in the code, web pages, terminals and the chats of
other sessions, with the names that `types::Item` has. A web page with the `profile` `user` gets the user's sign-ins. The
plugin never gives an agent such a page: without a profile it is the agents' own. An editor's file and a PDF are files too.

The name `command-center.canvas` is the program's old one. OpenCode keeps the plugin's data under it, so with another
name every display would be empty. A display that an older version kept, with panes in place of tabs, is turned into this
form when it's read.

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
