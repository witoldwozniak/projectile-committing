# The adapter for OpenCode

`Opencode` carries out the interface in `crates/types/src/agents.rs` with OpenCode's own client, `opencode-kit`. It asks
the server, takes in events and lists in any order, asks again for what wasn't answered, and tells only what is new.

| File | What it holds |
|---|---|
| `engine.rs` | Commands, what arrives, what has to be asked again, and what is news |
| `translate.rs` | OpenCode's types in ours |
| `talk.rs` | One open session: its messages, those on their way to the server, and those that wait for the agent |
| `authors.rs` | Who wrote a message that OpenCode calls the user's |
| `kinds.rs` | Whether a step that failed was refused or stopped, or whether its tool only says so |
| `holes.rs` | Lets a reply grow that was opened while the agent wrote it |
| `accounts.rs` | Signing in to services with models and out again, as `opencode auth login` does it. A key goes to the server once and into nothing else |
| `approvals.rs` | What OpenCode's client leaves out of an approval |
| `calls.rs` | What this adapter asks of the server by itself, where OpenCode's client can't or doesn't say who asked |
| `halts.rs`, `engine/halts.rs` | Sessions that stand still: a used-up limit, a run that was cut off, and going on later |
| `outdated.rs` | Whether a file was changed since an agent asked to change it |
| `permissions.rs` | The three permission modes as OpenCode's rules |
| `guard.rs` | Keeps what is forbidden in force: whether the server has read its settings, files that it can't read, the plugin |
| `going_back.rs` | Which files a step back, or forward again, would overwrite although the person changed them |
| `files.rs` | Files, changes, terminals, and commands that agents left in the background |
| `save.rs` | Saves a file so that never half of one stands in its place |
| `running.rs` | What runs in the terminals of all conversations. Not in a browser build |
| `usage.rs` | Tokens and cost, the limits of subscriptions, new versions and models |
| `computer.rs` | What only the computer of the window can tell. A browser has none |
| `sessions.rs`, `runs.rs`, `requests.rs`, `flights.rs` | One truth out of events and lists that can be out of date |
| `catalog.rs` | The agents and models of a folder |
| `display.rs` | Calls to the plugins of the team: the display's, the one for tools and setups, and the one for tasks |
| `terminal.rs` | Attaches the display to a terminal. It belongs to that part |
| `server.rs` | Finds the server and the folder on it, and keeps its password away from programs that are started |
| `reasons.rs` | Why something failed, in words for a person |
| `raw.rs` | What OpenCode's message view needs until it is replaced. Nothing new may use it |
| `testing.rs`, `testing/live.rs` | For tests: a server that the test plays, and a real one with the stand-in model |

## What it does

Every command is carried out. What the server can't do is refused with a reason:

- A message that waits can't bring another model, agent or permission mode. The server changes those at once, in the middle
  of the work before it. Such a message comes back (`NotSent`).
- `GoOn` with a time needs a session that is `halted`.
- A session with a permission mode doesn't start, and a message to it isn't sent, when the server doesn't say for sure what
  its settings forbid.
- Nothing new gets full access while a file of the settings can't be read.
- A file outside the session's folder isn't written, and no new file whose path has a link in it.
- `Rewind` and `UndoRewind` that would overwrite what the person changed by hand (`Refusal::Overwrites`), until the command
  says `overwrite`. That covers the files named last for this step, as they were then. When another file, or other contents
  of a named one, would be overwritten by now, the command is refused again with the new list.

What to know about the rest:

- **Messages** come in pages of 80. Whether there are older ones is exact, apart from a conversation whose length is a
  multiple of 80: its last page is empty. They stand in the server's order, which isn't always that of their times: a
  reply that takes long to begin has an earlier time than what came before it. After a lost connection with more than 80
  new ones, the older pages are dropped and can be read again.
- **Events come in their order, but on a busy computer up to seconds late.** The end of an earlier run can therefore be
  told after a new message was sent and the server works on it. A run only counts as a message's own after the event
  that the message arrived (`Talk::arrived`), and what is told before that event stands before the message.
- **A reply that is opened while it's written** grows on at once. OpenCode's pieces of text don't say where they belong,
  so the adapter asks for the messages once more after the first piece and joins both (`holes.rs`). Its thoughts show
  only when that part ends, because the server doesn't have them before. When a text repeats itself, a piece can show
  twice until that part of the reply ends.
- **Who wrote a message** (`UserMessage::by`, `authors.rs`): OpenCode gives an agent everything as a message of the
  user. What this app sends carries a mark in the message's metadata (`projectile-committing-by`), which the agent
  doesn't see and can't write with OpenCode's tools for sessions. A program that prompts an agent by itself can name
  itself there: `{"projectile-committing-by": {"program": "its name"}}`. OpenCode marks what an agent sends with its
  tool for other sessions. Everything else is `Unknown`: what was written in another app of OpenCode, what an agent
  writes to its thread after the first message, and the text of a shortcut. **The mark is good for showing who wrote
  something, never for deciding what is allowed.** An agent that may run commands can set it: `opencode api post
  /api/session/<id>/prompt` finds a server that runs as a service and signs in by itself, and a skill that comes with
  OpenCode tells agents about that command. So can a plugin of OpenCode, and whoever has the server's password.
- **A step that was refused, not allowed or stopped** is told by the kind that OpenCode gives its failure, with its words
  (`kinds.rs`). The words alone don't count, because every tool writes its own. A failure whose kind isn't known is
  `Failed`.
- **The list of conversations** comes in pages of 500. The newest are told at once with `NewestSessions`, and
  `AllSessions` comes only after the last page. When a page fails, `Trouble` says so, and the list is read again.
- **A conversation that isn't on the server's list**, because it is archived, is read after `LookUp`. `Open` alone can't
  tell it from a new one. The details of threads are asked for apart from those of conversations, so many threads push no
  conversation off the list.
- **When an agent is done** (`Works` with `false`) is told after the `Session` that says how its run ended, so nobody
  takes the end of the run before for this one. Until the server has said that, the agent counts as working. After a run
  that never ended, `outcome` is `None`.
- **Where a session is shown** (`Session::parent`): under the one that started it. A program that makes a session of its
  own can name another one in the metadata, as `"projectile-committing-parent": "ses_…"`. OpenCode wakes the parent of a
  thread after each run, and not this one. An agent can write that too, so it only says where the session and its
  requests are shown, never what it may do. It counts when the named session is there, in the same project and not below
  this one. `parentID` comes first, and a copy (`Fork`) stands on its own.
- **How a request ended** (`Ended`) comes right before its `Answered`. A dismissed question is `Unanswered`, whoever
  dismissed it elsewhere. A request that is gone when a lost connection is back is `Unknown`. A refusal ends the other
  approvals of the same step too, and "always" those that it allows. Where the server says so for each, they ended the
  way the answered one did. Those that it drops without a word, as it does when the refusal ends the run, are
  `Unanswered`.
- **An approval** is told when it is known whole, and after two seconds at the latest (`approvals.rs`). OpenCode's
  client hands on a command without its folder and what stands around it, and a file without its change, so the adapter
  reads the call that asks, what "always" would allow, and what would run by itself. Without the call the approval has
  no `step`, and the window has to say so. When the call arrives later, the approval is told again (`Asked`). A change
  of more than 200,000 bytes is cut at the end of a line, and `Approval::cut` names its file. A text of the agent's that is
  as long and goes into a file is cut too, and `Approval::input_cut` says so.
  `AskedChange` reads the whole of it while the request waits. What is to be run is never cut.
- **Requests that nobody answers** are denied by the plugin for tasks. After `Attend` the adapter asks it every ten seconds
  what becomes of them, and tells that on (`Overdue`). Delivery doesn't send `Attend`, because nobody sees a request
  there. The time counts without it too. Without the plugin nothing is denied. `AnswerLate` is the user's answer after that.
- **What an approval shows can differ from what will run:** `step` is what the agent wrote, and the person's hooks
  (`tool.execute.before`, `shell.create.before`) can change the command after that. `Approval::fits` compares both, and
  `folder` is left out unless they fit for sure. A hook that changes only the folder can't be noticed, and neither can one
  that takes something out of a command, such as `cd docs &&`: OpenCode doesn't say what stood around what will run.
- **A file that was changed since the agent asked** (`outdated.rs`): OpenCode works out what `write`, `edit` and `patch`
  put into a file before it asks, and writes that whatever the file holds by then. So the adapter reads the files when it
  first hears of the request, and again right before it is allowed. When one differs, nothing is allowed
  (`Refusal::Outdated`) until the person says `Anyway`, which covers the files named last, as they were then. "Always"
  allows the other changes that wait in the same folder too, so their files are compared as well, and when one differs
  nothing is allowed (`Refusal::Changed`, with its name).
- **What that comparison can't tell** stands in `Approval::uncompared`: files that the server doesn't show, because they
  are outside the session's folder, behind a link that leads out of it, or larger than 64 MB (`files::LARGEST`), and
  every file of a request that is older than the window. A change of more than 32 MB is one of those: OpenCode's client
  doesn't take its event in, loses the connection over it, and finds the request in the list afterward. Of those, a
  change by hand is noticed only near the places that the agent changes, because OpenCode shows no more of the file, and
  of `patch` without the beginning that its lines have in common. Nothing is compared for what is allowed without a
  question (full access, a saved "always"), and between the last look and the writing there is a moment that nobody
  watches.
- **What a patch does without showing it:** of a moved file OpenCode names only the new path (`Approval::moves` has both),
  and a file that it calls new, or moves another one to, can exist already. Allowing replaces that, so
  `Approval::replaces` names it. OpenCode says "there is no such file" also of a link that leads out of the folder and of
  what is behind it, and would write there. So the adapter has the server run a command that looks whether anything is at
  the path. No word of the path stands in that command, only numbers, because an agent chose it. What is found this way
  can't be compared, so it is in `uncompared` too. When the command can't be run, or the shell isn't one that knows `[`,
  the file is in `uncompared` alone: it may exist. **A new file behind a linked folder doesn't say that it ends up
  elsewhere.**
- **Saving a file:** OpenCode writes over a file in place, so a full disk or a server that dies would leave half of it.
  So the server gets the new one beside it, as `.projectile-saving-…`, and its shell moves that into the place when it is
  whole and nobody has changed the file since. Of two windows that save it at the same moment, one waits for the other. The file keeps its rights, its owner and what else is noted on it, and a link stays one. In some
  cases it is still written in place: a file with several names (hard links), one that is mounted by itself, a folder that
  can't be written to, an owner that can't be kept, or a server whose shell can't run this. Then the shell looks for room first, if there is one, and
  a save that breaks off all the same is `Refusal::Unsure`. What a dead server leaves beside a file goes with the next save in that
  folder that comes at least ten minutes later.
- **The queue** holds every message that the agent hasn't read, also one for the running turn. It leaves the queue and
  joins the messages when it's read. The server can only add at the end, so `Order` and `Rewrite` take messages out and
  add them again under their old ids, for ten seconds when the connection breaks. If one doesn't get back in, it comes
  back as `NotSent` with its files. Until the last change is done and a new list has arrived, the queue is told as the
  person left it: a list without a message doesn't say then that the agent read it. When nothing was taken out for a
  change that failed, the queue is as before at once. When a change stops halfway, the command is refused with `Unsure`;
  any other refusal means that nothing was changed. After a Stop what goes back doesn't wake the agent. A message that
  was taken back, here or in another window, goes from the conversation when the server says so.
- **`Stop`** ends the run and nothing else starts. A message that the server didn't confirm yet is taken back and comes
  back as `NotSent`, unless the agent has read it: then it stands in the conversation, and the run it began is stopped.
  OpenCode's own app goes on with messages for the running turn. `GoOn` then sends the first message that waits, or,
  when none does, tells the agent to go on.
- **Going back** stops the run first. The hidden messages stay in `Talk::messages`, and `Session::rewound_to` says where
  they begin. The next message removes them. With files, the server puts back whole files and doesn't look at them
  first, so the adapter looks for what is the person's (`going_back.rs`). A file was changed by hand (`files`) when a
  turn doesn't find it as the turn before left it, or when it isn't as the last turn left it, by the hashes in the
  server's diffs. It is `unclear` when it changed while the agent worked and no tool that edits files named it: the
  agent may have done it with a command, or the person in the meantime. What was named is kept by this window only. For
  a file that the server doesn't let be read, such as a link that leads out of the folder, or one outside the session's
  folder, the adapter can't notice other contents. What is changed in the moment between the look and the step isn't
  noticed either.
- **Who answers when nobody picked an agent:** OpenCode takes its default agent then and doesn't write it into the
  session, so nobody could tell whose conversation it is. A new conversation of the person therefore names that agent.
  It waits until the server has loaded the folder, and then for ten seconds at most, because right after the start of a
  computer the answers are slow. One without an agent gets it just before the person's next message, unless it runs
  then; that waits for a second at most. None is named when it isn't sure: the server doesn't say in time, or it shows a
  file with settings that it couldn't read. The person hears why (`Unanswered`), also when every agent is switched off,
  in the conversations of that folder that have no agent. That ends in the whole folder when a new conversation there
  has one or the reason is gone: the adapter looks every five seconds while there is one. Another window finds the
  reason by itself when such a conversation is opened there, apart from an answer that came too late. A thread, a
  session shown under another one, and one that an agent or a program began never get one. A conversation from before
  this version that the Coordinator has answered already stays among the other channels. Begin a new one. (OpenCode
  drops a switch to the agent that gave the last whole reply. When the person picks that one, the window only knows that
  they did.)
- **A command that names an agent** gives the session to that one before it goes in, and OpenCode's list of commands
  doesn't say so. The main channel of a project is found by its agent, so after a command that was sent to the
  Coordinator the adapter gives the session back to it at once. The first step can still be the other agent's.
- **A message to an agent that isn't there**, or that the settings switch off, comes back with that reason. OpenCode
  would take it, and nobody would answer. When the server doesn't say for sure that the agent is missing, the message
  goes.
- **"The app doesn't have this conversation"** (`Session not found`) has two causes, as far as a search with three
  windows and thousands of commands found: another window acts on a conversation in the moment before it is created, or
  on one whose first message was refused, because the adapter takes an empty conversation away again. No conversation
  that was there when it was asked for was "not found". A conversation is made only when its first message can go, about
  5 ms before it, and it stays when somebody wrote in it from another window. Between that look and the deletion are
  about 5 ms more, up to 18 on a busy moment. OpenCode has no call that closes them, so a message can come in there.
- **When a conversation is deleted, what nobody read comes back** (`NotSent`) in the window that wrote it, just before
  the news that the conversation is gone, with the text it was changed to last. Only a window that is still open knows
  what it wrote. When the first message of a new conversation is refused, the window hears why before the adapter takes
  the empty conversation away. OpenCode gives a shortcut an id of its own. So one comes back too, as `Unsure`, unless
  a list from after it was sent has no message that could be it. While another window changes the order of what waits, a
  list can lack it for a moment. A shortcut that is taken for read then doesn't come back.
- **Clones of one repository** are one project for the server, which names one folder for all of them. For a conversation
  that works in another folder the adapter asks which checkout that is (`checkouts.rs`), and says it in
  `Session::checkout`. When the folder is gone, it says nothing, and the conversation stays with the project.
- **A new worktree** that no conversation came to is removed again, unless one works in it, it has new or changed files,
  or it may have a commit that is on no branch. For the last two the person hears that it is still there. Files that Git
  ignores don't count, and go with it. The agents of a new worktree of a named branch, and what its settings forbid, are
  only looked at once it is made.
- **A reason** says what happened and what to do, without the method, the address or the status of a call
  (`reasons.rs`). Those go to the terminal. When the server gives a sentence of its own, that sentence is the reason.
- **Permission modes:** "ask first" lets an agent read and search inside the folder, and asks before each command, each change and
  everything else. "Accept edits" lets it edit there too. Files with secrets (`.env`, `.envrc`) still ask in both, for looking and
  for changes, and so does a change of what Git or OpenCode takes programs, settings or skills from (`.git`, `.opencode`,
  `.claude`, `.agents`, `opencode.json`). Rules that are none of the three show as `None`. A conversation from an earlier version, whose "ask first" asked
  about reading too, gets these rules when it is looked at next.
- **"Always allow" isn't offered** when the words of an approval end as in `format/each-time.json`: the team's plugin asks
  about that file, change or link each time.
- **What the settings or the agent deny stays denied in every mode.** In OpenCode a session's rules win over both, so
  the adapter repeats those denials behind the mode's rules. It brings them up to date with everything it sends, when
  the agent changes, when the settings change, and with each connection. A session that nobody used for a week gets them
  when it's used again, because the server loads the folder of every session that is looked at. The adapter waits until
  the server has put its settings into its agents: before that, OpenCode names agents without what is denied to them.
  What the adapter writes ends with a rule about `projectile-committing`, which nothing asks for. What is denied or
  asked about behind that rule, or anywhere when it isn't there, is somebody else's and stays when the mode or the
  settings change. **For each command the stricter of ours and theirs holds: "deny" before "ask" before "allow".** So
  the adapter repeats denials behind what somebody added later and wants to be asked about, and an exception to them no
  longer counts there. One rule
  isn't kept: when somebody put others in the place of ours, "ask about everything" (`*` on `*`) among them is up to
  the mode that the user chose. The browser that OpenCode's desktop lends an agent stays
  lent, whatever denies it. A session that an earlier build wrote doesn't have the rule, so it keeps all its denials for
  good, also when the settings no longer have them.
- **The mode** stands in the session's metadata under `projectile-committing-mode`. A session without it isn't touched,
  and shows no mode. A copy (`Fork`) has the mode of its original, but shows none until it is opened. The server takes
  the metadata only as a whole, so the adapter writes it only when the mode changes: otherwise it could bring back what
  another window took out at that moment.
- **What holds without the plugin for tools and project setups:** everything above, while a window is open. **What
  doesn't:** a thread that an agent starts gets a copy of the rules of who started it, and they win over those of its
  own agent. The adapter adds what the thread's agent may not do as soon as it hears of the thread, but the agent may be
  faster: **a first call can slip through, and with no window open an agent that may only read can write for its whole
  run.** While no window is open, nothing brings the rules of any session up to date either. The same goes for a session
  that an agent makes with OpenCode's own tool `opencode.session.create`. It gets the rules of who made it and nothing
  that says so, so the adapter gives it the mode of a session that works at that moment and whose rules it has. A
  session that an agent made while no window listened gets its mode when a window connects or at its next step, because
  its first message names the maker. That needs the adapter's last rule in it, which the tool copies with the others:
  another program's rules can begin like a mode and mean something else. A session made without a message, or by an
  earlier build, gets no mode. Getting one never allows anything that was asked about or denied before, so such a
  session keeps what its maker's agent was denied for good. The plugin asks for each action what the acting agent may
  not do, so it holds both, by its code; nobody has tried it for a session made this way. While a session has full
  access on a server without the plugin, `Trouble` says so.
- **A file of the settings that can't be read** is left out by OpenCode without a word, with everything it denies. The
  adapter notices an `opencode.json` or `opencode.jsonc` that is there but not among what the server read, and a folder
  that the server doesn't let it look into. Then a session keeps the denials it has, `Trouble` names the file or folder,
  and nothing new gets full access. It notices nothing when the file is a link, an agent's Markdown file, or one that
  the server was given by `OPENCODE_CONFIG`.
- **Files with a message:** one without `data` is a file of the project, by its path. The agent gets it, but OpenCode's
  client doesn't list it with the message afterwards.
- **Shortcuts:** the server doesn't say where a command is from. One that lies in the project's `.opencode/commands` is
  the project's, four known names are OpenCode's, and the rest is the user's. A command's message appears when the agent
  reads it.
- **`Watch`** can't be taken back. The server forgets a file after 24 hours, so the adapter renews it when some watched
  file changes, and with each new connection.
- **`Write`** reads the file and compares it first, because OpenCode's call takes no version. A change in the moment
  between the two is lost. OpenCode's client has no call for it either: the bytes go through its upload, to a path that
  leads to the file. Before it makes a new file, it has the server run a command that looks for links on the path,
  because OpenCode says of a link that leads out of the project only that there is no file. A connection that may not
  run commands (`/api/shell`) can't make new files, only change those that are there.

- **`Background`** is OpenCode's list of jobs of the kind "shell" (`/api/experimental/job`), read at every connection and whenever
  a job begins or ends. A command that ended with an earlier server stays in that list as running for good, so each one counts only
  when the server also knows its shell (`/api/shell/{id}/output`). It knows that only in the folder in which the conversation was
  then, so the ones that the conversation left since are tried too. OpenCode tells the agent only that a command was "Cancelled",
  and wakes it. So `StopBackground` first leaves a message that the user stops it, which the agent reads with that.
- **`StartTerminal` with a command** runs it in `sh`, then the person's shell, so the terminal stays.

### Sessions that stand still

- **A used-up limit** is one of OpenCode's kinds of failure (`USED_UP` in `halts.rs`), or a rate limit whose words are
  those of a subscription. Which limit and when it renews is only there when the provider said it.
- **A run that was cut off** began, never ended, and isn't worked on three seconds after the connection was made.
  `opencode serve` leaves it there, and the adapter goes on with it when `GoOnAfterRestart(true)` was sent: only when
  something happened in it within a day, and ten times in a row at most. Until the command was sent, it waits.
- **A message that was left unread:** OpenCode takes a message, says so, and only then begins the run that reads it. When it
  ends in between, the session looks idle and nothing wakes it. The adapter finds such a message in OpenCode's inbox and
  treats the session like a run that was cut off, so the same rules hold. A message counts when the person wrote it, or when
  its metadata has `projectile-committing-wakes`: a notice for the next run lies in the inbox in the same way. It has to
  come after the session's last run, before the server started that runs now, and within the last day. When the server
  started is told by the computer that it runs on (`/proc`), so a browser and a window on another computer wake nobody.
  The session is woken by putting that message into the queue and out again. Several windows can do that at once, and it
  sends nothing twice.
  A message that was changed or moved after a stop is a new one for OpenCode. It is put back with
  `projectile-committing-rests` in its metadata, and nothing wakes the agent for it.
- **A run without a network** goes on for OpenCode: the plugin for tasks holds each next try back until the provider's address
  answers (`team/config/tasks/network.ts`). The adapter says so in `Session::no_network`, from OpenCode's word that it tries
  again until anything else comes of that run. A window that opens in the middle hears of it with the next try.
- **A server that runs as a service** (`opencode serve --service`, OpenCode's own app) goes on by itself as it starts,
  and has no switch for it. After `GoOnAfterRestart(false)` the adapter stops such runs as soon as it's connected. What
  the agent does before that can't be prevented, and nothing stops it while no window is open.
- **Going on later** is kept in the session's metadata under `projectile-committing`, so another window knows it. Some
  window has to be open at that time. Several send the same message id, so it arrives once. When it doesn't get through,
  it is tried again every minute for an hour, then every ten minutes, and the conversation says how many tries it took.
  After a day the work waits for the person, and `Problem` says why.
- **A "no" holds in every window.** `Stop` leaves its moment in the session's note, unless the agent just works. Whoever is
  about to tell the agent to go on, for whichever reason, reads the note as the last thing before that, and sends nothing
  when the person stopped it meanwhile, when its time was taken off, or when the note can't be read. No window writes back
  what another one took off. "Go on" that the person asks for sends when every stop that is in the note then was known in
  that window as they asked. `GoOnAfterRestart(false)` stops what waits after a restart in the window that got it. The
  server has no way to write only when nothing changed: a stop within the few milliseconds between that look and the
  message can come too late for the look, and then it stops the run only if the message arrives before it does.

### A server that has no model

A run that begins while the server has no model fails, and nothing tries it again. So the adapter asks for the model
before it sends anything.

- **While the server loads a folder**, after its start or when somebody works there for the first time, it has neither
  plugins nor models: its list of plugins stays empty until all are there. That took 0.5 seconds on a computer with
  nothing else to do, and up to 5 with twelve servers starting at once. A message waits for it, `Trouble` says so after
  a second, and after 30 seconds the message comes back (`NotSent`) with that reason.
- **Once it has loaded the folder**, a message waits up to three seconds for a model and is sent all the same: then the
  server says best what is missing. Work that goes on waits up to ten seconds, and is refused after that. When the
  options of a plugin change, the server has no model for 20 to 40 milliseconds.
- **The window's own plugins** aren't there before that either. A call to one waits while the server loads the folder
  (each folder has a line of its own), and three seconds longer, because a plugin that has to be installed first comes
  later. Only then it is said to be missing.

### A text without a session

`Compose` uses `POST /api/experimental/generate/text`. OpenCode offers the model no tools there, drops a call of one that it
makes anyway, and stores no session, so its cost isn't among what was used. A server without that address answers with
`Refusal::NotSupported`. Until the server has loaded its own settings it knows no model, and is asked again for up to
thirty seconds. So a model that doesn't exist is refused only after that.

`RanWith` reads the session's replies, the newest first, until one began in time. Nothing else is asked.

### Usage

- Use of a single session is added up from its messages. Subscriptions cost nothing in OpenCode, so what they would have
  cost comes from the public list of prices at models.dev, which OpenCode reads too. Without it the cost is unknown.
- Claude's limits come from `claude` (the request `get_usage`) and ChatGPT's from `codex app-server`
  (`account/rateLimits/read`). Both programs use their own sign-in, and no model is called. `claude` is asked without
  the person's settings, hooks and MCP servers, which it would start otherwise. Hooks that an organization set for the
  computer may still run. This works only when the window and the server run on this computer. OpenCode's own plans come
  from the server.
- When a limit renews comes from the refusal's own fields, or else from its words when a sentence ends
  with a time of the clock, so that no day or time zone follows (`halts.rs`), or else from the list of limits (`Store::apply`).
- Banked resets without a date of expiry are left out, because `BankedReset` has to have one.
- `src/usage/*.jsonl` hold the answers for the tests. Their shapes are those that both programs describe, with made-up
  numbers: neither was tried with a real subscription.
- New versions are looked up in the npm registry. The models of the last time are kept in
  `~/.local/state/projectile-committing/models.json`.

## The server's password

A program that uses the adapter calls `take_password` as the first thing in `main`. The team hands the password over as the first
line of the program's input, and says so with the variable `PROJECTILE_COMMITTING_PASSWORD_BY_INPUT`: the system shows the
variables that a program was started with (`/proc/<pid>/environ`) to other programs of the same user. A window that somebody
starts by hand takes it from `OPENCODE_SERVER_PASSWORD`. Either way it is no variable any more afterward, so nothing that the
program starts gets it. Whatever needs it is given it by name (`password`): only a window that the delivery program opens
without a team.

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
