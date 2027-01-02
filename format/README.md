# How the programs talk to each other

The window, the tools of agents and the tracker share this format and no code. Each file beside this one is an example
of one exchange, and the tests of every side read the same files: `crates/types/tests/format.rs` and
`crates/display/src/canvas.rs` for the window, `team/config/canvas/format.test.ts` for the display's plugin, and
`tracker/src/format_tests.blood` for the tracker. To change the format, change the example first, then both sides.

| Between | How | Described in |
|---|---|---|
| Window and OpenCode | OpenCode's own HTTP calls and events, behind our own types | `crates/types/src/agents.rs` |
| Window and the display's plugin | Calls that OpenCode passes on to the plugin | [The display](#the-display) |
| Window and the plugin for project setups | The same | [The settings](#the-settings) |
| Window and tracker | HTTP and an event stream | [The tracker](#the-tracker) |
| Agents and tracker | MCP over HTTP | [The tools of agents](#the-tools-of-agents) |
| Window and the program that delivers to agents | A file with the settings | [The settings](#the-settings) |
| Window and what sets this computer up | Lines of JSON over the input and output of a program | [Setting up](#setting-up) |
| Window and the team's start program | Lines over an input of the window, and the team's socket | [Missing tokens](#missing-tokens) |
| Window and the program that serves the phone | The same, and the colors of the projects in another | [The settings](#the-settings) |

Which conversation of a project is the one with its Coordinator, the window, the program that delivers and the tasks' plugin
each find out by themselves, and `coordinator.json` has the rule for all: the one with that role in the project's own
folder that was started last, without threads and archived ones. `coordinators` are the answers, each after the one before
was deleted.

While the tasks' plugin holds a Worker back because it missed a change, OpenCode asks the user before each step, and the words
of these approvals begin as in `held.json`. The window shows one card for all of them, and lists every other approval.
That beginning is a mark: whoever rewords it changes the file and both sides. OpenCode lets a plugin put no other mark on an
approval, and nothing that an agent writes can stand there.

What a permission mode allows is written into a session as OpenCode's rules, by the window (`crates/opencode`) and by the tasks'
plugin (`team/config/tasks`). `modes.json` has what both write for some roles.

The words of an approval end as in `each-time.json` when it comes again each time, whatever the user allowed for good: for a
file with secrets, and for a link that leads out. The window then offers no "Always allow". This is a mark too.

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

1. It picks a free port and makes three tokens and a `proof`, each of at least 128 random bits and all
   different. It writes them with the address to `tracker.json` in the data folder (`~/.local/share/projectile-committing`), with rights for the user only,
   `0600`: `tracker/access.json`.
2. It starts `projectile-committing-tracker`, from `PATH` or from where `PROJECTILE_COMMITTING_TRACKER` says, with the data
   folder as the only argument. It writes the tracker's standard error to `tracker.log` there, also what Blood says when it
   ends the process. The tracker never writes a token there.
3. The tracker reads `tracker.json`, listens at that address only, and keeps the records in `tracker.sqlite` in the same
   folder. If the file is missing, isn't in the format or has wider rights, if the port is taken, if another tracker uses
   the same records, or if the records are damaged, empty or changed by a newer tracker, it says so and ends with status 1.
4. `SIGTERM` ends it after the call that it is answering, with status 0. Streams of changes end then, within about a second.
   After that `tracker.json` is removed. After a crash the tracker is started again with the same file, because OpenCode
   got the token for agents when it started.

A program that finds no file, or nobody at the address, looks again after a second.

After a crash, another program on this computer can take the tracker's port. So nobody sends a token before the one who
answers has proved that it is the tracker:

1. On a new connection, ask `GET /v1/health?challenge=<random>`, without a token (`tracker/health-proof.json`). The challenge
   has 32 to 128 hexadecimal digits in small letters, new and random for each connection.
2. The field `proof` of the answer has to be the HMAC-SHA256 of `<port>:<challenge>`, in hexadecimal digits. The key is the
   text of `proof` as it stands in `tracker.json`, byte for byte, also when it looks like hexadecimal digits. The port is the
   one of the address in that file. The `proof` from the file itself is never sent.
3. Only then send the call with the token, **on the same connection**. The next connection needs a proof of its own.

Until the proof is there, the answer may be a stranger's. So read at most 10,000 bytes of it, with its head, and wait at most
5 seconds for all of it, not for each part. Otherwise a stranger can fill the memory or keep the program waiting for ever.

**Known limit:** OpenCode can't ask for the proof and sends the token for agents to whoever is at the address. A program that
took the port gets it that way. With it, once the tracker is back, it can read every record and act as any agent. It can't
touch projects, edits, accepted rules or the choice in a duel, or remove what the user made. Only starting OpenCode anew with a
new token ends that.

Every call but `GET /v1/health` (`tracker/health.json`) needs `Authorization: Bearer <token>`. Which token it is decides
who made a change, so nobody can sign a change with somebody else's name:

| Token | Who has it | What it opens | Its changes are by |
|---|---|---|---|
| `window` | The window | Everything but `/mcp` | `"user"` |
| `delivery` | The program that delivers to agents | Everything but `/mcp` | `{"program": "delivery"}` |
| `agents` | OpenCode, for the tools of agents | `/mcp` only | `{"agent": "<session>"}` |

The tokens keep out web pages and other users of the computer. They don't keep out an agent whose commands run as the
user, because that agent can read the file. The tracker refuses any call with an `Origin` header, which only a
browser sends, and any that is sent to another `Host` than `127.0.0.1` or `localhost`. It looks at all of this before it
reads a body.

### Records

Everything the tracker keeps is a record: an `id`, a `kind` with its `fields`, who made it and last changed it and when,
and a `revision`. `tracker/list.json` has one of each kind. The fields are explained in `crates/types/src/tracker.rs`:

| Kind | What it is |
|---|---|
| `project` | A project, found by the folder of its main checkout |
| `issue` | Something to do, with a size, a priority and a status |
| `task` | Work given to an agent, with the session that does it |
| `event` | Something that happened, for the timeline: who did what in which task and why, and what a click on it opens. The user's stop and start of a task are events by the user too |
| `duel` | One task given to several models, a task for each attempt, and what the user chose |
| `report` | How a project stands. The newest one counts |
| `reaction` | An emoji on a message |
| `reply` | Says that one message answers another. All that answer the same one are its reply thread |
| `bookmark`, `reminder` | On a message. A reminder is `done` when the user ticked it off. That it came doesn't change it |
| `edit` | What a message says now, or that it was deleted. The newest one counts |
| `forward` | A message passed on to another session |
| `post` | What an agent wrote to another agent, or to a project's main channel |
| `rule` | What agents keep to from now on, for a project or for all, and the message it came from. Agents only suggest one |

- Whoever makes a record chooses its `id`: the kind, `_`, and letters or digits, at most 128 characters in all. They
  should be at least 16 random ones, so that no two are the same. The tracker doesn't check that, and the examples are
  shorter.
- The window makes the record of every project that it shows and the tracker doesn't know, with the state `active`. Its id is
  `project_` and the first 16 hex digits of the SHA-256 of `directory`, which is the folder's real path as the harness
  gives it, without a slash at the end. So two windows make the same record. Everybody else finds a project by
  `directory`, because an older record can have another id. The window changes only its `name`, to the one in the harness.
  A folder that moved is another project. Nothing in the window removes one, so it makes a removed one again.
- `made.by` is who made the record, and `changed.by` who touched it last. The words are those of `made.by`, except in an
  issue or a task, which every agent may change. What agents may do is under
  [The tools of agents](#the-tools-of-agents).
- Every change gets the next number, counted over the whole tracker. That number is the record's `revision`.
- `changed_from` is the revision that the last change was made from: 0 for a new record, and the number of the removal for one
  that was made again. A reader that knows the record at that revision has missed no change of it. With another number, it has
  missed at least one, and `changed.by` says only who made the last one. A tracker from before this field leaves it out.
- The user's stop and start of a task are also an `event` by the user, with `who` = `"user"`: `failed` or `finished` for a stop,
  as the task's new state says, and `started` for a start. It is saved before the task. After a stop nothing runs for that task
  until a start, whatever the task says, because agents may change tasks but no event of the user.
- An `event` that is `asked` can say in `asks` what kind of answer fits, so that the window shows a button for it
  (`tracker/tool-asks.json`). `go_on`: a Worker is held back, and goes on once the user agrees to what its task gives now. It
  counts only from the Worker of the task itself. `answer`: a question that the user answers in words. It stays in sight,
  whatever the Worker is held back for after it, until an event of the task says that it is over: `answered`, `finished` or
  `failed` by the Worker or the user, the user's `started`, or what another agent `wrote` to the Worker. Whoever reads a
  word that they don't know takes it as absent, and nobody goes by `text`. It gives no rights: an agent can write it, so the
  window shows what the task's own record gives, and the user's answer is a start of exactly the revision that they saw.
- `position` orders issues and tasks, the smallest first. One that moves between two others gets a number halfway.
- A record refers to others by their ids. The tracker refuses an issue, a task, an event, a duel, a report or a rule of a
  project that isn't there. A rule can name one that it contradicts in `against` (`tracker/create-against.json`), and that
  one has to be there too. Both are checked when they are named. When what was named is removed later, the record stays and
  can still be changed. The tracker doesn't check sessions and messages, because it knows nothing of the harness.

### Calls

| Call | Answer | Examples |
|---|---|---|
| `GET /v1/records` | All records, with the number of the last change. `kind`, `project`, `session` and `message` narrow it down | `tracker/list.json`, `tracker/list-some.json`, `tracker/list-project.json`, `tracker/list-session.json` |
| `GET /v1/records/{id}` | One record | `tracker/get.json`, `tracker/unknown.json` |
| `PUT /v1/records/{id}` | Makes or changes a record, and answers with it | `tracker/create.json`, `tracker/change.json`, `tracker/conflict.json`, `tracker/conflict-removed.json`, `tracker/conflict-used.json`, `tracker/create-again.json`, `tracker/invalid.json` |
| `DELETE /v1/records/{id}?revision={number}` | Nothing (204) | `tracker/remove.json`, `tracker/conflict-remove.json` |
| `GET /v1/changes?after={number}` | Changes as they happen | `tracker/changes.json` |

What narrows a list down:

- `kind` gives the records of one kind.
- `project` gives what has that id in its field `project`: issues, tasks, events, duels, reports and
  rules. The project's own record, a post to the project and a rule for all projects aren't among them.
- `session` gives what is on a message of that session, so what has it in `on`. The task that the session does, a forward
  to it and a post to it aren't among them. `message` goes with `session` and gives what is on that one message.
- Several at once give what fits all of them. The tracker refuses anything else after the `?`, and a kind that it doesn't
  know.

With `kind=issue` or `kind=task`, a list is sorted by `position`, and with `kind=event` by `at`. Every other list is
sorted by the time that the records were made, whatever kinds are in it. Two that are equal in that are sorted by `id`.

`PUT` names the `revision` that the change was made from, or 0 for a new record, and `DELETE` the one that the removal was
made from. When the record has changed since, the answer is 409 with the record as it is, and nothing is done. So a change
that is sent late undoes nothing newer.

Of a removed record the tracker keeps the id and the number of the removal, for `/v1/changes` and for good:

- `PUT` answers 409 with `null` as the record and the number of the removal as `removed`
  (`tracker/conflict-removed.json`), also with revision 0 (`tracker/conflict-used.json`): the id was used. Whoever wants to
  make the record again names that number as the revision, and shows with it that they know of the removal
  (`tracker/create-again.json`). `/v1/changes` says the number too. An older tracker leaves `removed` out.
- `DELETE` answers 204, because it is gone. For an id that never was, the answer is 404.

Both can be sent again when the answer got lost. A `PUT` that repeats the last one (the same fields, by the same author,
from the same revision) answers like the first. An answer comes only after the change is safely on disk.

What goes wrong is said with a status, and a body with the name of the problem for a program and a message for a person:

| Status | `error` | When |
|---|---|---|
| 400 | `invalid` | The request isn't in the format (`tracker/invalid.json`) |
| 405, 411, 413 | `invalid` | The address doesn't take this method, the body doesn't say how long it is, or it is longer than 4 MiB |
| 401 | `signed_out` | No token, or a wrong one (`tracker/signed-out.json`) |
| 403 | `not_allowed` | The token isn't for this (`tracker/not-allowed.json`), or the call comes from a web page or for another host |
| 404 | `unknown` | No such record or address (`tracker/unknown.json`) |
| 409 | `conflict` | It has changed since. `record` has it as it is, or `null` when there is none, with `removed` when it was removed |
| 500 | `failed` | The tracker couldn't, and nothing is saved |
| 500 | `unsure` | It may be saved, but the disk didn't confirm it, such as when it is full. From then on every change gets this answer, until the disk has confirmed all that is there. Sending the same change again is safe |

What isn't HTTP at all, or has a head of more than 8 KiB, gets a status and no such body.

### When the records are replaced

`history` in `GET /v1/health` and in a list names the row of changes that the numbers count. It stays the same when the
tracker is started again, and becomes another one when an older file took the place of the records, such as a backup. The
same numbers are used a second time then. So a reader that keeps a number while it is away keeps `history` too, and lists
everything again when it is another one. The number of a removal doesn't count then either. A record that isn't in the
older file, and wasn't removed there, is new again: `PUT` answers 409 with `null` and without `removed` when it names another
revision than 0.

### Changes as they happen

`GET /v1/changes?after=N` first sends every change after number N, then each new one, as [server-sent
events](https://html.spec.whatwg.org/multipage/server-sent-events.html). A reader lists the records, then listens from
the list's `revision`, and misses nothing. After a break it goes on from the last id it saw, also with the
`Last-Event-ID` header. A number that the tracker hasn't reached is `invalid`, and the reader lists everything again. A
record that changed twice may come once, as it is now. A removed one comes with `null`. A comment line comes every 15
seconds, so a reader that hears nothing for 30 connects again.

The program that delivers to agents keeps the last number it is done with, and builds the id of the message for the
agent from `history` and the record's id and revision. OpenCode adds a message with the same id only once, so doing a
change again after a crash delivers nothing twice.

### The tools of agents

OpenCode reaches the tracker as an MCP server at `/mcp` ("streamable HTTP", with the protocol versions `2025-06-18` to
`2026-07-28`), with the `agents` token as a header in its settings. It puts the session that calls a tool into the
call's `_meta`, under `ai.opencode/sessionID`. That is how the tracker knows which agent it is. It refuses a call
without it (`tracker/tool-nobody.json`). It doesn't know the agent's role: whoever needs that asks the harness about the
session.

| Tool | Arguments | Example |
|---|---|---|
| `list` | Those of `GET /v1/records`, `limit` and `skip` | `tracker/tool-list.json`, `tracker/tool-list-more.json` |
| `save` | `kind`, `fields`, and `id` with `revision` to change one | `tracker/tool-save.json` |
| `remove` | `id`, and the `revision` that was read | `tracker/tool-remove.json` |

What agents may do is less than what the user may, so that nobody's words are changed under their name. The user and our
own programs may do everything.

| Kind | Make | Change | Remove |
|---|---|---|---|
| `event`, `report`, `reaction`, `reply`, `bookmark`, `reminder`, `forward`, `post` | Yes | Their own | Their own |
| `issue`, `task` | Yes | Everybody's | Their own |
| `duel` | Without a `choice` | Their own, until the user has chosen, and never the `choice` | Their own, until the user has chosen |
| `rule` | Only as `suggested` | Their own while it is suggested | Their own while it is suggested |
| `project`, `edit` | No | No | No |

Their own is what the same session made. In `who` of an event, an agent can name itself or another agent, because a
Coordinator tells what a Worker did, but never the user or a program. Edits are the user's, because the tracker doesn't know
who wrote a message. The rest is refused (`tracker/tool-rule.json`), so nothing becomes a rule without
the user.

The names are short, because a harness puts the server's name in front: `tracker_list` in OpenCode, with a server named
`tracker`. `list` gives at most 100 records at once. When it leaves any out, `total` says how many there are, and
`next` which `skip` gives the next ones. If `revision` is another one then, the list has changed in between.

`list` answers with a list and `save` with the record, in the same JSON as the HTTP calls, as text. `remove` answers
with a sentence. A refusal is a sentence too, with `isError`. After a conflict it has the record as it is now behind it.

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
| `terminal` | `session`, `tab`, `id` | `display/show-terminal.json`, `display/terminal.json` |
| `share` | `session`, `terminal`, `how` | `display/share.json`, `display/share-keep.json`, `display/share-stop.json` |
| `move` | `session`, `tab`, `side`, `before` | `display/move.json` |
| `resize` | `session`, `ratio` | `display/resize.json` |
| `typing` | `session`, `path` or `tab`, `until` | `display/typing.json`, `display/typing-tab.json` |
| `beside` | `path` | `display/beside.json` |
| `keep` | `session`, `path` | `display/keep.json` |
| `trash` | nothing | `display/trash.json` |
| `recent` | nothing | `display/recent.json` |
| `told` | `ids` | `display/told.json` |
| `folder` | `path`, `name` | `display/folder.json` |
| `rename` | `session`, `path`, `name` | `display/rename.json` |
| `delete` | `path` | `display/delete.json` |
| `discard` | `path` | `display/discard.json` |
| `back` | `session`, `id` | `display/back.json` |

Each but the last ten answers with the whole display after the call, and a refusal with its reason (`display/refused.json`). The
examples follow each other in the order `read`, `show`, `show-tab`, `show-beside`, `resize`, `open`, `typing`, `typing-tab`,
`close`, `show-terminal`, `terminal`, `share`, `share-keep`, `share-stop`, `move`. After every change, the event `rpc.command-center.canvas.changed` brings `{"session", "canvas"}`. `revision` grows with each change, so
an older answer never undoes a newer event.

A display has at most two `sides`, from left to right, and `ratio` is the left one's share of the width. Each has tabs, of
which one is `open`. `front` is the side that was used last: new tabs go there, and a window without room for two shows
all tabs as if they were on one side. A tab says what it shows (`item`), who opened it (`by`, `user` or `agent`), and at
which revision it was last asked for (`shown`), so that a window knows when to scroll to its lines again. Showing what is
there already brings its tab forward. With `beside`, a new tab goes to the other side. That goes for the window. What an agent
shows waits behind what is in front, unless the user asked to see it.

A tab of the kind `asked` has what a request that waits for the user would change in a file. The window opens it from the
request, and agents can't. The plugin keeps only the two names, and the window asks the adapter for the change.

A tab of the kind `attached` has a file that came with a message, or out of a `step` of it, where `at` is its number among
the files there, from 0. Agents can't open one either. The plugin keeps only these names, and the window has the content
from the message. The kind was called `picture` once, and both sides still understand that.

`typing` says until when the user works on a file, in milliseconds since 1970 and at most ten minutes ahead. Until then
agents can't change that file with their file tools, cover its tab or close it. With `tab` in place of `path` it says that the
user is in that tab, such as a terminal, a chat or an editor: the keyboard is there, and agents can't cover or close it. The
window says so again while it goes on, and a time that has passed ends it. The plugin forgets it when the server restarts.

A tab with a terminal goes by its `id`. An agent names only the `name`, and so does the window for one that was just started. As
soon as the window knows which one that is, it says so with `terminal`, and the tab keeps it: the programs in terminals can call
themselves what they want.

`share` lets the agent of the session read a terminal with its tool `canvas_read`, and ends that. `terminal` is OpenCode's id, and
`how` is `start`, `keep` or `stop`. Only the window calls this, after the user pressed the button: agents have no tool for it, and
the phone's server doesn't pass it on. The display then has `shared`, a list of `{"terminal", "wanted"}`, which is left out when
nothing is shared. The plugin keeps it in memory only. The window in which the user shared it says `keep` every ten seconds, and
after 30 seconds without that the terminal is private again. `keep` never shares one that isn't shared. It also ends when the tab is closed or
the session is deleted. OpenCode lets a plugin read only the terminal of a session that was used last. When the agent wants
another one, `wanted` grows, and the window uses that terminal once, as a click into it would. The plugin compares the id before
it hands out anything.

`beside` hands out a file for a web page of the project, as `data` in base64. An agent may have written the page, so it gets
only what is in the project once every link is followed, up to 32 MB, and only what a page without scripts can show: pages,
styles, pictures, fonts, sound and films. Files and folders whose names begin with a dot, folders that are named like a secret
(`env`, `secrets`, `client-secret`, …) and lists of passwords stay out too, and so does what the rules of any agent deny to
`read` or ask for. This works on a server on Linux only, and another one says so.

New files that the user makes on the display are in `.projectile/new/`, which Git doesn't see. The first session that shows
one is the one it belongs to. When that session is deleted or archived, or never got a message and nobody has changed the
file for a week, the plugin moves the file to `.projectile/trash/` in the project's main folder. The window tells the user
of what is new there, and says so with `told` once they know. The plugin deletes a file seven days after that, or as many as
its option `trash_days` says, and never one that the user doesn't know of. Before that it looks again whether
the session goes on, or anything else needs the file, and puts it back then. When it can't find out, the days begin anew. A file doesn't go to the trash as long as another
session of its folder shows it, or an issue or a report of its project has its path in it.

`trash` lists what is there, of all the project's worktrees, and in `new` what is in `.projectile/new/` of the session's
folder, each with the issue or report that it stays for (`linked`), if there is one. `back` puts a file into
`.projectile/new/` again. `folder` makes one, `rename` gives a file or folder another name in its folder, and both refuse a name that
is taken. `delete` puts a file or folder of the project into the trash. `discard` takes the file `path`, which begins in the repository, back to the last commit, also in
what Git has noted for the next one. What was there goes to the trash, and `id` is its name there, or `null` when the file had been
deleted. `back` puts that one back to where it was, unless somebody changed the file since. The user threw it away, so its days
begin at once, and no conversation brings it back. `keep` moves a new file into the session's folder, under the next free name when its own is taken,
and changes its tabs, which `changed` brings.

`recent` lists what was made in the session's folder and can be opened again, the one that was changed last first: at most 500
files, each with its `path`, its `name` without the ending, its `kind` as in `team/config/canvas/kinds.json`, and when it was
`changed`, in milliseconds since 1970. What counts is all of these kinds in `.projectile/new/`, what an agent showed or the user
wrote in on the display, and of the rest of the project the whiteboards, sheets, presentations, designs and 3D builds that
Git knows or would take, but not those in folders for tests. Other documents and tables of data don't count, because a project
is full of them. What is gone isn't there, nor what a link leads to outside of the folder. The answer comes within a moment:
with `looking`, the search goes on and the files are those of the last one, so the window asks again. `more` says that not
all of them are here.

The kinds of items are in `display/items.json`: files, folders, changes in the code, web pages, terminals, the chats of
other sessions, and the results of a duel, which only the user opens, with the names that `types::Item` has. A web page
with the `profile` `user` gets the user's sign-ins, and its `address` is only a name, `page-…`: which page it is, the
window alone knows, and the plugin refuses a real address there. Agents hear of it as "a page of the user's". The plugin
never gives an agent such a page: without a profile it is the agents' own. An editor's file and a PDF are files too.

The name `command-center.canvas` is the program's old one. OpenCode keeps the plugin's data under it, so with another
name every display would be empty. A display that an older version kept, with panes in place of tabs, is turned into this
form when it's read.

## The settings

What the user chose for the whole app is in `~/.config/projectile-committing/settings.json`, or where `XDG_CONFIG_HOME`
puts that folder: `settings.json`. The window writes the file, always whole, by putting a new one in its place. The
program that delivers to agents reads it at its start and when it changes, and never writes it. A field that isn't there
has the value it starts with, and those are in `crates/types/src/settings.rs`. A file with a mistake in it is an error
that the user is told of, because the next change would overwrite it.

Beside it, `setups.json` holds what agents have to work with: `setups.json`. A project's part has only the lines that
differ, and they win over the general ones. What it does without is in `without_variables` and `without_commands`. A secret is always a reference and never a value, and a reader refuses
anything else. `agents_token` is where the agents' own token for Proton Pass is, and without it that is
`pass://Agents/projectile-committing-agents/token`. `crates/types/src/setup.rs` explains the fields.

Only the plugin that holds agents to the setup writes that file (`team/config/setups/kept.ts`). The window tells it each
change with the method `take_setups` (`setups/take_setups.json`): the whole setup as the user wants it, and the one that they saw
when they changed it. When another one counts by now, it refuses. `setups.last.json` is what the user set last, and is another one only while an answer
is waited for. `setups.outside.json` is what something else wrote into the file, and is there only until the user answers: `take_setups` with
it takes it over, and `leave_setups` with an empty `input` drops it.

`window.json` holds what the parts of the window keep for themselves, also what the user typed and didn't send. One other
program reads it, the one that serves the phone, and only the colors of the projects: `window.json`. Each stands under the
project's folder, as the place of its color in `tints` of `crates/look`, from 0. The window puts a new file in the place
of the old one, so nobody reads half of it.

What agents really find on the computer is told by the plugin that holds them to the setup (`team/config/setups`). The
window calls `POST /api/rpc/projectile-committing.setups/look?location[directory]={folder}` with an empty `input`
(`setups/look.json`). `envrc` has the `text` of an `.envrc` that isn't allowed yet and a `mark` of just that, and neither when it is too long or no
text. The method `allow_envrc` takes the `file` and the `mark` back (`setups/allow_envrc.json`). `held` are the automations that are held back, and `mark` names the end or limit of the task that
they are held back for. The method `let_go` takes the `id` of one back with its `runs`, `to`, `when`, `why` and `mark`
as they were shown, and refuses when one is another by now. `pass` is the agents' sign-in at Proton Pass: `state` is
`works`, `no_program`, `missing`, `refused` or `ended`, `soon` says that its token ends within a week, and `opens` are the items that it opens, or `null` when it wasn't made on the
page "Set up". The method `try_key` asks an AI provider whether it knows a key, before it is saved (`setups/try_key.json`). The method
`check_sign_in` takes the token that the user has saved by now, and answers like `pass`, or refuses with what is wrong.
`problems` are sentences for the user about what doesn't work now. A setup with a mistake in it is refused with its
reason. `repository` (`setups/repository.json`) says why Git can't look at the folder. `within` (`setups/within.json`)
says what changed in a repository inside of it. `version` (`setups/version.json`) says that a server has the plugin at all. The first call for a folder can be
answered with `rpc.unavailable` while the plugin starts there.

## Requests that nobody answers

The plugin for tasks (`team/config/tasks/lapses.ts`) denies a request for permission that nobody answers. A window calls
`POST /api/rpc/projectile-committing.tasks/requests` with an empty `input` about every ten seconds while it is open. The time of a
request counts without that too. The answer is `told` in `tasks/requests.json`: `waits` has
each request with the time at which it is denied, in milliseconds since 1970, and `denied` those that were, until the user
answers. `root` is the conversation that goes on, and `session` the one that asked, which can be a subagent of it. `about` is all that
the step does, and `folder` where it would have run. Without `same`, a yes has the agent ask once more. The event `rpc.projectile-committing.tasks.requests` brings the
same whenever it changes. The method `answer` takes the `id` of one and `allow`, answers like `requests`, and refuses with a
reason when it was answered already or the agent can't go on. Agents have no way to these calls, which need the server's password.

## Setting up

The window starts `team/setup/run.ts` beside itself while its page "Set up" is open, with the command in
`PROJECTILE_COMMITTING_SETUP`, a list of words in JSON that `team/start.ts` gives to every window. They talk over its input and
output, one line of JSON each way: `setup.json`. It listens nowhere, and it ends after the step that it is at when its input
does.

- `server` comes first from the window of a team that runs, with the server's address and password. It has no answer. The
  password is in no variable of the program and not in how it is called, because others can read those.
- `check` asks for `rows`: what the app needs from this computer, and whether it is `there`, `missing` or `unknown`. Only what
  is `missing` in the group `start` keeps the team from starting. Without one in the group `needed` it starts, and no agent answers. `shows` is what the button will do, and `copy` a command for
  a terminal, where no button can do it. `steps` are what the user does first, and `link` is a page of the web that a button
  opens, only with `https`. `goes` names another page of the window, where the user does it: `accounts` or `tools`. A field that is `secret` is drawn covered, and is empty after the click and once the page is left.
- `do` does what the button of the row with this `id` says, with what was typed in its `fields`. `shown` is what
  `shows` said beside the button: when that is another by now, nothing is done, and the `problem` says so. `wrote` are the lines that
  the step writes, and `link` is a page that the user has to go to for the step to go on. At its end come the `rows` anew and then `ended`, with the `problem` when it didn't work.
- What was typed is never written to a log or into a message, also not when a line can't be read.

## Missing tokens

`team/start.ts` writes the line `tokens <JSON>` to each window when something changes about the two tokens that Proton Pass keeps, and
to a new window what holds then. `tokens.json` has an example of each. The window shows `says` above everything else, or takes it away when
it gets `null`. `trying` says that Proton Pass is being asked again, `again` that the button "Try again" makes sense, `set_up` that the
page "Set up" helps, and `hides` that the user may put the line away. A token is never in it.

The button sends `{"kind": "tokens"}` to the team's socket. Whatever else is in that request is left out, and the answer is `ok`, whether
Proton Pass gives the tokens or not: that is told by the next line.

## Updating

The window starts `team/update/run.ts` beside itself, like the program for setting up, and they talk in the same way:
`update.json`. It listens nowhere. When its input ends, it stops a build that goes on.

- `stands` asks for what is known, and `look` asks GitHub first. Both are answered with `stands`. `newer` is the newest commit of
  main whose checks all passed and that is after the version in use. `apart` says that the version in use has something that
  main doesn't have. `waits` is a version that is built and takes its place at the next start of the app. `failed` didn't
  start last time. `why` has the reasons why newer commits aren't offered, and `problem` why the last look didn't work. `lacks` says that
  programs for a build are missing, which the page "Set up" gets. Without `installed` the app runs from its code, and nothing can be updated.
- `build` builds the `commit` that the user saw. `step` says how far it is: `done` and `total` count the parts of that step, when
  they are known. At its end come `stands` anew and then `ended`, with the `problem` when it didn't work.
- `stop` ends the build. What was built is kept.
- `news` are the first lines of commits, so they are words of others and only ever shown.
