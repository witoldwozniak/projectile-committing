# Duel

One task goes to several models at once. The user compares the results without knowing whose they are, and picks one, a tie or
none. The choices add up to a table.

| File | What it holds |
|---|---|
| `src/start.rs` | The dialog that says what a duel uses up, and starts it |
| `src/compare.rs` | The attempts side by side, and the choice: on the display while they work, and on the whole page to compare them |
| `src/list.rs` | "Duels" on the start screen: suggestions, those that run, those that wait for the choice |
| `src/table.rs` | Which model won how often, and the words for the list of models in the text box |
| [`../types/src/blind.rs`](../types/src/blind.rs) | What keeps a duel blind, for every program with a store: the window, Delivery, the phone and its server |
| [`../../team/config/tasks/duels.ts`](../../team/config/tasks/duels.ts) | The plugin's side: it runs the attempts, and does what follows the choice |

## How a duel goes

1. **It starts** with the button of the dialog, and with nothing else. "+" on the display opens the dialog, and so does "New duel"
   on the start screen. When an agent calls `task_start` with several models, that is only a suggestion, which the same dialog
   shows. The dialog names the providers, how many attempts each gets, and how much of their limits is left, where that is known. The rights and the role stand beside that, above the button. What has the keyboard is always in sight, and in a low window what it uses up scrolls. An
   agent's suggestion presets no more rights than the project's Coordinator has. More is the user's own choice.
2. **The window saves** the duel's record alone. Once the tracker has taken it, the window saves the task that was given, and a
   task for each model. When the tracker refuses it, nothing else is saved, so nothing starts, and the dialog says why. "Cancel"
   and Escape take back a start that the tracker hasn't answered yet. What was written stays for the next time that the dialog is
   opened, until the duel starts, the user empties it or the window ends. The attempts have random ids, and the order of those is the lot that gives them their letters. When the window ends in between,
   nothing begins either, and Home says that the duel isn't whole.
3. **The plugin begins** when all of them are there. It keeps the models to itself and takes them out of the records, because
   every agent can read those. All attempts begin with the same commit, each in a worktree of its own, and get the same rights.
4. **When all are through,** the results come at the same moment. Until then every attempt "works", so nobody sees which
   one is the fastest. One that needs the user is shown as "Attempt B" with what it needs. One from which nothing came for
   30 minutes is ended ("It stopped answering"), so that it can't hold up the choice.
5. **The user chooses,** with a second click, because it can't be changed afterwards. The question gets the keyboard, on "Back". Then the names, times and costs are shown. The
   winner pushes its work and opens a pull request, which is reviewed and merged like any other. A tie and none end the
   duel. A duel can be given up earlier, which counts as none. What each attempt took and
   cost is written down at that moment, because the winner's grows afterwards.
   The phone hides the same things, shows on Home which duels run and says when one waits, but a duel is compared and decided on the
   computer. A note that a duel waits goes on both once it doesn't any more.
6. **The others** are kept for a week. Then their worktrees are removed, unless something in them isn't committed or somebody still
   uses them. Their commits stay on a branch `duel/<duel>-<letter>` on this computer. The timeline and the duel say so.

A second choice is refused by the tracker, because it was made from an older revision of the record. Two windows that start the
same suggestion make one duel, because the id of its record follows from the suggestion, and the tracker takes each id once.
Nothing else follows from it: an agent could work it out.

Every agent can write a duel, and name any task in it. Such a record changes nothing about somebody else's task: only the user's own
duel counts, and of a suggestion only what its maker wrote for it (`is_part` in `blind.rs`, and `#with` in the plugin).

## What is hidden, and what isn't

`Blind` stands before the store, so no view has to know about duels. Until the choice it takes out of an attempt: model, provider,
cost, tokens, all times, which one is through, what its conversation says, which limit stopped it, and in every other text about it the
names of the models that take part. The usage page has the use of all attempts in one line, "A duel that runs".

Whoever has no duel open never notices the filter, and errors reach the person:

| What is told | What the filter does until the choice |
| --- | --- |
| About no conversation in particular: the connection, the server, settings, files | Tells it at once. The name of a model that takes part becomes "the model of an attempt" |
| About a conversation that is no attempt | Tells it at once and whole |
| What went wrong with an attempt | Says that something did, without the reason, which often names the provider. The reason comes with the choice |
| What an attempt asks for, or a conversation that nobody has told of yet | Says only that something waits, until it is known who asks, what each attempt runs on and what people call that. Then it is told again by itself. When that takes ten seconds, it can be refused. It can't be allowed unseen |

The filter asks for the names by itself (`Command::Catalog` from `Blind::commands`), so a program with a store has to send what it
wants. A test goes through all orders in which this can arrive.

**The limits of blindness:**

- An agent can still say who it is, in words that name no model: "my maker", a turn of phrase, a habit in its code. Only known names
  are hidden: the model's and its provider's, whole or a word of them that is no ordinary one
  ([plain-words.json](../../team/config/tasks/plain-words.json)).
- What an attempt puts on the display, and a file of it that is opened there, are shown as they are, because a file could be saved
  from there. So a picture or a file can give away who made it. The changes can't.
- The limits on the usage page are the real ones. Whoever watches them while a duel runs can guess which provider refused.
- The names stand in OpenCode's database, and another program that shows OpenCode's conversations shows them.
- In the two seconds before the plugin takes a new duel up, the models stand in the tracker, where an agent can read them.
- When the user removes a duel's record from the tracker before the choice, or ends or puts back what was given, the duel is taken
  back and its attempts are stopped. Whose they were stays hidden, because nothing says that the user has chosen.

What the attempts can't reach of each other, and what stays open, is in
[the plugin's README](../../team/config/tasks/README.md#duels).

## The table

It counts the user's choices for each model and each effort: won, tied, lost, and none was good enough. It has no ranking and is in the
order of the names. With fewer than ten duels it says that this means little. A duel isn't counted when a model isn't known any
more, and the table says how many those are. Every agent can change a task's record, so one that wants to can falsify the
table.

## Try it

```sh
cargo run -p gallery -- duel/waits     # and duel/runs, duel/decided, duel/table, duel/start, duel/narrow
cargo test -p duel
cd team && bun test config/tasks/duel  # a real OpenCode server with three names of the stand-in model
```
