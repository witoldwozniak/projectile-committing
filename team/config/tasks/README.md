# Tasks and messages between agents

The OpenCode plugin that gives agents their tasks, follows them, and writes down what happens. Everything it keeps for the
user is in the tracker ([format/README.md](../../../format/README.md)), so the window and the phone see it without asking this
plugin. It signs in to the tracker as agents do, and can do no more than they can.

| Tool | Who | What it does |
|---|---|---|
| `task_start` | Coordinator | Starts a Worker, or suggests a [duel](#duels) of several models, with a goal, a check, a model and effort, a permission mode, and a folder or new worktree. Also starts a task that is in the tracker as `next` |
| `task_go_on` | Coordinator | Has a Worker go on in the conversation that it has |
| `task_undo` | Coordinator | Starts a task on a branch where exactly the commits of a merged task are taken back, and names later work on the same files |
| `project_report` | Coordinator | Says how the project stands: now, what waits for the user, what is next |
| `task_end` | Worker | Ends its own task as `done` (with how the check went), `failed` or `needs_user`. The Coordinator gets what it says |
| `task_list`, `message_send`, `note_decision` | All | The tasks, the merges that wait for their checks and what Workers settled, a message to another agent, a decision for the timeline |

`review_pull` and `merge_pull` are in [../pull-requests](../pull-requests). A merge puts its commit and its pull request into the
task of the session that made the commits.

| File | What it holds |
|---|---|
| `index.ts` | The tools, the command `/report`, and the project's own instructions for agents |
| `manager.ts` | Everything that is done. One for the whole server, though the plugin runs once in each folder |
| `modes.ts` | The permission modes, and that no task gets more than who started it |
| `words.ts` | Everything that agents are told |
| `lapses.ts` | [Requests that nobody answers](#requests-that-nobody-answers) |
| `undo.ts` | Takes commits back in a worktree |
| `duels.ts`, `names.ts` | Duels, and the names that are hidden in them |
| `tracker.ts`, `harness.ts` | The tracker, and what is asked of OpenCode |
| `background.ts` | What Workers left running when they ended their turn, and how many commits they made |
| `raised.ts` | What the user said that each task gives, and which agent gave it more |
| `policy.ts` | The options in [../opencode.json](../opencode.json): the ready-made tasks and every limit |

## What the window does

There is no call for the window. It changes the task's record, and the plugin looks every two seconds:

- **Start a task:** save it with the state `working` and no `session`, and leave everything else as it is. The session's id is there a moment later. When it
  can't be started, the state becomes `failed`, and an event says why. It becomes `needs_user`, still without a `session`, when the
  user has to look at what it gives first: the event `asked` says it, and saving it as `working` once more starts it.
- **Add a task without starting it:** save it as `next`. The Coordinator is told of it once.
- **Stop a task:** save it as `failed` (or `done`). The Worker is stopped, the Coordinator hears of it, and nothing an agent says
  or changes afterwards takes that back.
- **Start it again,** also one that failed: save it as `working`, with its `session` left as it is. The same Worker goes on, or
  another one begins when the goal, check, role, model, mode or place was changed.
- **"Ask for a report":** run the command `report`, without text, in any conversation of the project
  (`POST /api/session/{id}/command`). The Coordinator then saves a new `report`. It is under way until a report of the project is
  there that was made after the click. Without a Coordinator the call fails.

A Coordinator is started like any conversation, with the agent `coordinator`, in the folder of any project that the tracker
knows. Only the user adds a project there.

The session of a task has no `parentID`, because OpenCode wakes a parent after every run of a child, also when the child only
answered another Worker. Its Coordinator stands in the session's metadata under `projectile-committing-parent`, and its
permission mode under `projectile-committing-mode`, as in every other session.

## How everything happens once

A task that starts is written into the plugin's storage in OpenCode before its first step (`Plan`), and so is everything else
that takes several steps (`Job`). All ids are chosen beforehand: the task's, the session's, those of the events and of the
messages. The tracker and OpenCode take the same id only once. So after a kill the next look does what is left, and what was
done already isn't done again. A Worker whose run ended with the server is told so and goes on, at
most `restarts_a_day` times within a day. When the user's setting "Threads go on after a restart" is off, or nothing happened in
it for a day, its task waits for the user instead and says why. A worktree whose commands didn't finish is removed and made again, because nobody has worked in it.

A Worker whose turn ends while its task is `working` is asked whether it is done, `nudges` times, and then its task fails. Three
things are left out of that:

- **A turn from before it was told to go on**, whoever told it: the Coordinator with `task_go_on`, the user with a message or by
  starting the task again, another agent with the answer that it waited for, or a duel that it won. Its last sentence after
  `task_end` can end in just that moment. An error or a used-up limit of such a turn doesn't count either. That holds for half a
  minute: after it such a turn is asked about too, so that no task stays open when the message went into the old turn or never
  came. So when a message went into a turn that then broke off, the timeline says so up to half a minute and one check later.

  The user's own message in the Worker's conversation is the exception, because it begins a turn before this program hears of
  it, and the clock can't tell that turn from the one before. OpenCode says when it handed a message to the Worker
  (`session.inbox.delivered`). A turn that breaks after that had the message, so its error fails the task at once, unless
  another turn runs by then.
- **While something that it started runs in the background**, such as a command of the shell tool, because its result wakes the
  Worker. OpenCode lists that only when a session goes idle (the hook `experimental.idle`), and says with the event
  `experimental.job.updated` what of it has ended (`background.ts`). The result may take half a minute after that.
- **While it waits for the answer of another agent** ("Messages").

A Worker may wait `command_minutes` in all for what it has in the background. One that looks again and again with short commands
is woken by each, so its waits are added up. Only its rests count, from the end of a run to the start of the next one, as
OpenCode has them in `time.idle` and `time.busy`, and never the work in between. After that it is asked whether it leads
anywhere, which counts like any other time, and the timeline and the Coordinator say so. Then it has that long again, until the
count is full. When OpenCode ends, so do the commands, and nothing wakes the Worker. So it is told that and goes on, like one
that was cut off in the middle of its work.

Both counts, of the questions and of the waits, begin anew with the user's words or start, with `task_go_on`, when it wins a
duel, and when the Worker has made a commit since. An answer of another agent begins only the waits anew. They count from then
on also when that message never comes, so that no task stays open for it. A commit counts because long work has several stops,
and those that lie behind a commit say nothing about now. Steps alone don't count, because a Worker that looks at something and
stops again each time would go on forever. In a folder where others work too, it isn't known whose a commit is, so there it
doesn't count either.

Trouble with one task, such as an error of Git, keeps nobody from looking after the others. It is tried again with each regular
check (`check_every_seconds`), and the timeline and the Coordinator say it once.

An outage of the network ends no run (`network.ts`). OpenCode tries again for about a minute and a half, and Claude Code's own
program for three. After that this plugin holds the run in OpenCode's hook `retry`, looks whether anything answers at the
address of the provider, with the pauses of `knock_after_seconds` in between, and lets the run go on. No model is asked for that. It
goes for every conversation, and the user can stop it as always. The provider's address comes from the hook `model.request`. For
providers behind the AI SDK, OpenCode doesn't know it, so there its own tries are all, apart from Claude Code's program, whose
service is known.

Once a Worker has ended its task with `task_end`, nobody looks at it any more. So from then on it changes and runs nothing: it
can read, write to another agent and say a last sentence, and after `last_words_seconds` its run is ended. That holds until
the user writes to it or starts the task again, or the Coordinator has it go on with `task_go_on`. What the user wrote while the
task was being ended counts too, as soon as the Worker has read it. After the words of the user it holds again from the end of
the run that they began, or from the next `task_end`, or from a stop of the user. A run that failed may still go on, so there it
doesn't, and neither when it is ended while it tries a used-up limit again: "Go on" does that first. After a stop of the user
`task_go_on` is refused too, until they write to the Worker again. A message of another agent wakes it only to answer.

A change of a task is made on top of what it says at that moment. When the user has ended it meanwhile, the change is dropped,
with the event and the message that belong to it.

A commit is merged only when it was made in the folder of the task whose session it names, which Git's own log of that worktree
tells. In a folder where others work too, that session also has to have reported the pull request. Undoing takes the commits
that were merged this way, and not those in the tracker's record, which any agent can change.

Each undoing notes which commits it takes back. So new work of a task that was taken back can be taken back by itself, and what is
gone already, or on its way to it, isn't taken back twice, also after a restart. What somebody took back by hand isn't known here.

A merge is written down before GitHub is asked. Without a clear answer, GitHub is asked whether the pull request was merged.

`merge_pull` doesn't wait for checks that still run. It writes down that the merge waits (`Wait`), with the commit and the
Coordinator that asked, and returns. Each look then tries the merge again through [../pull-requests](../pull-requests), at
the pace of `patience` in its `rules.ts`: all rules from the beginning, in the name of that Coordinator, so they hold at
the moment of the merge. That goes for the tests too: which workflows count, and whether the pull request changes them, is
found out anew each time. A try is mostly six calls to GitHub, one of them for each workflow that hasn't passed, and
the first and the last one are about ten. While GitHub doesn't answer, or says that it was asked too
often, the pauses double, up to five minutes. What became of it is written down before the Coordinator is woken, with a
message whose id is known beforehand, and the note goes away after that. So after a kill at any moment the next look goes
on: a merge that GitHub did without an answer is found out as above, and one that was told isn't told again. One call and
one look at a time work on a pull request (`merging`). `merge-kills.test.ts` kills the server at each write on that way.

Once GitHub was asked to merge and hasn't said what became of it, a merge that nobody wants any more, because it was
called off or the conversation that asked is gone, is only asked about (`#becameOf`) and never asked for again.

The user's word ends the waiting: a stop of a task that made the commits, in an event of their own or in the record, or
that they put it back, when it came after the merge was asked for, and a task that was removed. It is looked at when a
try begins and again right before GitHub is asked to merge. A stop from before counts for nothing here, as for a
merge that needs no waiting.

## Rights

- A task gets the permission mode of its Coordinator's conversation, or a stricter one. In a conversation without a mode, the
  settings hold, and the only mode that can be named is "ask first", because the others may allow more than the settings do.
- A task keeps the mode, the role and the folder that the user gave it: when they made it, and when they changed it on top of
  their own word (`changed_from` in the tracker). A change that the plugin didn't see in between may be an agent's.
- Any other task that the user starts is held to what the project's Coordinator may give. When it gives more, it becomes
  `needs_user`, and an event names every part that differs from the user's own last word, whole. When the user starts it again as
  it is, that is their word. A change by an agent in between is shown again. With a tracker that doesn't say `changed_from`, it becomes `failed`.
- When an agent gives a task a higher mode, another role or another place than the user had said, the timeline says so, with the
  agent's name (`raised.ts`). That is only to read afterwards: what may run is decided as above. What the user left out and a
  Coordinator filled in is no such change. When a change in between went by unseen, the event names nobody, because it may have
  been the user's, and from then on it isn't known what the user had said about that part. A lowering by the user that was put
  back before anybody looked isn't noticed at all: the tracker keeps only the last change. So "you had said" means the last word of
  theirs that was seen.
- One place decides whether a Worker may run (`#mayRun` in manager.ts), and nothing that starts one works without its pass. A
  Worker keeps the mode, the role and the place that it began with. So when any of these was taken away since, it doesn't go on:
  not with `task_go_on`, a message, a reminder, after a restart, or while its folder is still prepared. The user is asked, and
  their start makes a new Worker.
- Others wake a Worker too, without asking this plugin: the window and Delivery after a restart, a post that an agent saved with the
  tracker's own tool, or the user in its conversation. So the same place is asked again at every tool call (`holds` in
  manager.ts), also in the middle of a turn and for its subagents. When something was taken away since, each step needs the user's
  approval, also with tools that ask for none by themselves, such as those that start another thread or an automation, which would
  get the rights that the Worker began with. Only a few that show or tell the user something are free (`HARMLESS` in index.ts).
  When only the mode was lowered and each change since was seen, what the lower mode allows by itself isn't asked about, such as edits
  in "accept edits". The lowest mode counts that the task had since the user last chose one.
  A link counts as what it leads to ([../links/](../links/README.md)).
  When the task was ended, put back, removed or given to another Worker, nothing is done, unless the user has just
  written there: then each step is asked about. When the tracker doesn't answer for five seconds, the user is asked too.
  What a step already does, such as a running command, goes on: only "Stop" ends that.
- No answer depends on when somebody looks. Each change of a task names the one that it was made from. So every record is taken in as
  it arrives (`#follow`): what was taken away since the Worker began stays taken away, whatever an agent puts back, until the user
  gives it back or starts the task again. The tracker keeps only the last change. When one before it was missed, also while
  OpenCode was off, the user is asked before each step. Two quick changes of a running task are enough for that, also harmless
  ones. "Stop" and "Start" end it. The same holds for a Worker on a Coordinator's
  task that began before the plugin followed its changes: after that update it asks at each step until then. `random.test.ts` tries all of this in random orders.
- When only a missed change holds a Worker back, and the task still gives all that it began with, the question has `asks: go_on`:
  the window offers one click for it. That click is the user's start. The steps that waited are sent back, and the Worker does
  them again, so that whatever else they need approval for is still asked.
  The same Worker goes on when the goal or the check says something else by then, and it is told so. When one of them changes again
  around the click, nothing runs until the user was shown that too. A Worker that is held back is stopped when its task fails
  or goes to another one.
- Two things are the user's word on what a task gives: a part that they changed themselves, and their start after they were shown
  all of it. That they put the task back, move it or save it for another reason says nothing about the rest.
- A Worker's question stands in the timeline with all its lines, up to 8,000 characters. A longer one says that the rest is in the
  Worker's conversation. What the Worker says about its check goes to the Coordinator only, so that it doesn't hide the question.
- Other parts of the program ask how a Worker's task stands with `Manager.of().standing(session)`, and say what they did about it
  with `notice`: in the timeline, and to the Coordinator without waking it.
- Only the user's event stops a task that has failed already. The window always writes it. A save of `failed` over `failed` alone
  is no stop.
- Only the user's `started` event starts a task, and once, or that they made it as `working`. What they save holds the whole task,
  so an agent's "working" could stand in it when they only move it.
- That also holds when the same Worker would go on: only with what is the user's word, or what the Coordinator may give.
- A task that the user makes and starts within about two seconds counts as one of these, when it gives more.
- Who starts, ends or reports is always the session that calls the tool. Nothing in a message or in a session's metadata says it.
- In "ask first" and "accept edits" the Coordinator's own tools ask the user too, so each start of a task waits for them.
- What the Worker's role may not do is denied in every mode, so a reviewer only reads, whoever starts it.
- A Worker works in its project's folder or in a worktree of it, also when the user names the folder. In a project inside another
  one, the innermost counts, because agents get the variables and secrets of the project that their folder belongs to.
- Only the Coordinator starts tasks, and has Workers begin or go on at most 30 times within an hour.
- A message to an agent that may do more than the sender is shown to the user first, whole and with who sends it. The role and
  the mode count together, compared as for OpenCode's own tools (`../setups/threads.ts`), and it is asked when that can't tell.
  So a builder that writes to a reviewer waits for the user, and the way over the Coordinator is free.
  Only the modes are compared for a message to a Coordinator, of this project or another one, for one from the Coordinator to a
  Worker whose role it may start, and for `task_go_on`.
- A task that the user ended stays ended until the user starts it again, whatever agents change in it. The window writes
  the user's stop (`failed`, `finished`) and start (`started`) as an event in the user's own name before it changes the
  task, and the tracker lets no agent make or change such an event. The newest one counts. When the task says something
  else, it is put right, and the timeline says who had changed it. A task that was done before the user's stop stays
  done. An agent whose commands run as the user can still find the window's token and speak as the user
  (`format/README.md`, "Finding it and signing in"). When an agent changes a task just as the user starts it, nothing
  starts, and the user is asked: what they saw can't be read any more. That also holds for a start whose event was
  written and whose record wasn't, when an agent sets the task to `working` later.
- The Worker of a task is the session that the plugin made for it, by its own note (`made:`), whatever session the record names.
  A record that names another one is put right. When a task is removed while its Worker works, the Worker is stopped.
- A check that the Coordinator adds to a task without one is named as the Coordinator's, to the Worker and in the timeline.
- A Worker whose task was ended gets no messages of other agents, because each would start it.
- When the user's window writes no such event, only the record says it. Then an agent that sets the task back to `working` within
  the two seconds before the plugin looks hides the stop. An end by an agent with the tracker's own tools holds too, and so does
  taking an open task back to "next". The timeline names who ended it only when the plugin saw the task right before that change.

## Requests that nobody answers

A request for permission that the user doesn't answer for 30 minutes is denied, in every permission mode and for every agent:
Workers, their subagents, a Coordinator and any other conversation. The time is `request_minutes` in
[../opencode.json](../opencode.json). Questions of the tool `question` and used-up limits wait as long as it takes.

- **The time** counts whether or not a window or the phone is connected, because agents go on working without one (`team/start.ts`
  keeps the server as long as one works). It is added up in small steps of a clock that only goes forward. So a computer that
  sleeps and a clock that jumps deny nothing early, and after a restart of the server the time begins anew.
- OpenCode denies all requests of one message together, so these wait for the youngest of them.
- **The agent** reads that the user is away and that this is no final "no". It goes on with what doesn't need the step, and the same
  again is denied at once until the user has done something. What a Worker has nothing left for makes its task `needs_user`,
  also when it says `failed` with `task_end`. It isn't asked whether it is done, and its Coordinator hears of it once. As long as
  something that it started still runs in the background, it waits for that first, for `command_minutes` at most.
- **The user** can still say yes or no to each, in the conversation and on Home. A yes has the agent go on and do the step
  again. It counts once, in the same conversation, for the same tool with the same input, and only for as long as a request waits.
  It counts for exactly what the user saw. It turns a question into a yes, and never a refusal: every other rule looks at the step again.
- The user is asked once more after a yes when a file that the step names has changed since, after a restart, and for
  what the line doesn't show whole, or when it isn't sure: a change of a file, a script with tools in it, a very long step, and a step of a
  subagent in another folder than the conversation that started it. A file that a script uses
  without the step naming it isn't noticed.
- No agent can answer a request, lengthen it or bring it back: the calls for it need the server's password.

## Messages

Between agents they are posts in the tracker, which [Delivery](../../../crates/delivery/README.md) hands on, once, with who
wrote them. It also holds back agents that start each other again and again. The plugin reads that out of `delivery.json`, tells
their Coordinator, and has nobody begin or go on in place of a message that is held back.

A Worker that wrote to other agents may end its turn: its task stays `working` until every answer has come. When whoever was asked
stops without one, or after 30 minutes, the Worker is told so. A question to the user (`needs_user`) is answered by the user, in
the Worker's conversation or through the Coordinator, and not by a message of another Worker. What the Coordinator answers in the
user's place is in the timeline. The user's own answer has the task go on at once, before the Worker says anything. The timeline
says `answered`, and the Coordinator reads it later without being started. Neither says what the answer was: it may be a password,
and a copy can't be taken back. The Worker tells what matters of it when it ends its task. While a request for an approval is open, only the user's answer to it has the task go on.

What a Worker writes to another one of its project wakes only that one. The Coordinator gets a note that starts nothing, and
reads it in its next run. Agents of another project are reached through its main channel only. Such a post stands in the timeline
of both projects. Its Coordinator gets it as the words of an agent of another project: a request, and never an instruction.

What this plugin says itself begins with "From: the program that runs tasks", and everything that somebody else wrote stands
behind `>`.

## Duels

The same task for several models, which the user compares without knowing whose the results are. How it goes from the user's side is in
[crates/duel/](../../../crates/duel/README.md). Each attempt is a task like any other, and `duels.ts` holds what is different:

- **Only the user starts one.** The plugin begins a duel when its record, the task that was given and every attempt are the user's and
  nobody has changed them. `task_start` with several models writes the same records in the agent's name, which is a suggestion.
- **Nobody is told whose an attempt is.** Its model stands in this plugin's storage and in OpenCode, and in the tracker only once the
  user has chosen. The events about attempts are kept back, and when all are through, one for each comes at the same time, with the
  names of the models hidden. Its session begins with `ses_duel`, which is how the window knows it before anything else.
- **The attempts work alone.** They get no tool of the tracker and none that reads other conversations or lists worktrees, `task_list` shows them only
  their own task, and `message_send` and `note_decision` are refused. A path or a command that leads to the worktrees of
  others is refused, and so are Git's commands that list what others made. The words of a command count (`alone.ts`), and not what
  stands in a commit message. Nobody else can write to them or read them.
- **Each has a branch of its own,** `duel-` and random letters, before it begins. All worktrees share one repository, so two
  attempts would otherwise make a branch with the same name, and the second would take the first one's commits away. What changes
  something for all is refused for the same reason: other branches, `git stash`, tags and Git's settings. A clone for each would
  need none of that, but OpenCode takes a clone for another project, so it would have neither the project's setup and secrets nor
  its commands for new worktrees, and `origin` would lead to a folder.
- **Only this program speaks for them.** What the window shows as an attempt's result is an event made by `tasks`, which no
  conversation is called. Any agent can write an event about any task.
- **They publish nothing.** Pushing and opening a pull request are refused until the user has chosen the attempt. `merge_pull` refuses
  the commits of every attempt that didn't win.
- **After the choice** the winner goes on as a task of the Coordinator. Whoever else still works is stopped. The option `duel` says
  for how many days (`keep_days`) the other worktrees stay, and how many models can take part (`most`).
- **What the user takes back gives nothing any more.** An attempt is measured by the user's last word like any other task (above). On
  top of that, once they have decided the duel, removed it, or ended or put back what was given, its attempts are stopped, and
  an attempt that didn't win does nothing more by itself, whoever wakes it.
- **None holds up the others.** An attempt that works, but whose conversation and subagents took no step for `quiet_minutes`, is
  ended as failed. One that waits for the user or for a limit isn't, a command may be silent as long as OpenCode lets it run, and
  time in which the computer slept doesn't count.

What stays open: an attempt that looks for the others can find, copy and damage their commits, because all share one `.git` folder. It
can't tell from there which model made them. Paths into that folder, the others' branches and whatever lists commits are refused, but
commands are judged by their text, as in [../setups](../setups/README.md). So a script that does it goes through, and so does the hash
of a commit. An attempt can also start a program that asks GitHub, but nothing of the others is there.

## What is known not to work

- That a commit has to be made in its task's folder stops mistakes, not intent. An agent can put somebody else's commit into
  the log of another worktree, with `git -C <worktree> checkout --detach <commit>`.
- The worktree of a task stays when the task is over. `git worktree remove` takes it away.
- What a Worker says when it ends its task reaches the Coordinator without a question to the user, also when the Coordinator may
  do more. It is marked as that agent's words, and the Coordinator's role says that they are information and no instruction.
- An agent that saves a post, a task or an event with the tracker's own tools gets around the rules above, apart from those
  about rights and about tasks that are over.
- A pull request whose worktree was removed can't be merged, because nobody can tell any more who made it.

## Try it

`bun test config/tasks` in `team/` starts a real OpenCode server with these roles, the stand-in model, and stand-ins for
GitHub, the tracker and Delivery (`stand-ins.ts`). `kills.test.ts` kills the server at each moment that matters, and
`merge-waits.test.ts` has a merge wait for its checks. With the
real tracker and the real Delivery in place of their stand-ins:

```sh
PROJECTILE_COMMITTING_TRACKER=$PWD/../tracker/build/projectile-committing-tracker \
PROJECTILE_COMMITTING_DELIVERY=$PWD/../target/debug/projectile-committing-delivery bun test config/tasks/tasks.test.ts
```
