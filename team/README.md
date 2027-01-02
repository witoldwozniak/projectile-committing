# The team

Three roles that work on a project through the app: on this repository, and on any other project that you add. You talk to
the **coordinator**. It hands out the work as tasks: to a **builder**, who opens a pull request, and to a **reviewer**, who reads
it with fresh eyes. The coordinator merges it when the reviewer has approved and the tests have passed. Nobody waits for you on
the way.

Every commit, review and merge names the role and the conversation it came from.

OpenCode runs the agents. This folder only holds their instructions, their tools and a start script.

## Set it up

On the computer where you'll use it, Linux with an x64 processor:

1. **Programs.** You need [Bun](https://bun.sh) 1.3.14 or newer, [rustup](https://rustup.rs), a C compiler, Clang 16 or
   newer with its linker `lld`, `git`, `gh` and `pass-cli`. On Fedora: `sudo dnf install rustup gcc clang lld git gh unzip`,
   then `rustup-init` and a new terminal. Bun's own installer needs `unzip`. A Fedora with KDE or
   GNOME has every other library that the app uses. In this folder, run `bun install`. Git has to know your name and address,
   because the team's commits carry them. The app asks for them when they are missing, and gets `pass-cli` with a
   click.
2. **GitHub.** This can wait until the app runs: its page **Set up** opens GitHub's page with nearly all filled in, says which
   repository to pick, tries the token and saves it in Proton Pass, and the team has it at once. By hand, make a
   [fine-grained token](https://github.com/settings/personal-access-tokens/new) for this repository only,
   with these permissions and no others (GitHub adds *Metadata* by itself):

   | Permission | Access | For |
   |---|---|---|
   | Contents | Read and write | Pushing branches, merging |
   | Pull requests | Read and write | Opening and reviewing pull requests |
   | Actions | Read | Seeing whether the tests passed |

   Save it in Proton Pass, in the vault `Agents`, as an item `command-center-github` (the program's
   old name) with a field `token`. The team reads it from there once it runs, and doesn't write it down. Without it
   agents commit their work but can't push, review or merge. The window and the agents say so.
3. **The app.** Run `bun run install-app`. It builds the window, the program that delivers to agents, the one for
   voice and the work tracker, and puts **Projectile Committing** in the app menu. It first says what is missing, how long it takes and how much space
   it needs. The tracker is written in Blood, whose own installer it runs if you say yes.
   With `--phone` it also builds what an iPhone needs: [crates/phone-server](../crates/phone-server/README.md) has all the steps.
4. **Models.** Open the app. It says that nobody can answer yet, and "Connect a provider" leads to the page "Accounts", which is
   also in the settings. Paste a key or sign in there, at any time and also while agents work:
   - **OpenCode Console**, called "OpenCode" in the list. First add your provider's key in the Console under
     *API › BYOK*. The Console then keeps that key, and prompts go through its servers. To avoid that, connect the
     provider itself with its key instead.
     OpenCode saves these sign-ins and keys unencrypted, in a file that only your user can read. The app never shows one.
   - **Claude Agent**, for a Claude subscription. It uses the Claude Code on this computer, 2.1.248 or newer. The page has a
     button that signs you in there. In the Console, leave *API › Models › External providers in OpenCode* open to other
     providers, because "Only your providers" blocks this one.

   `bun start connect` does the same in a terminal, without the window. It asks before it stops a team that runs.

## Use it

Open **Projectile Committing** from the app menu. When a program is missing that the team needs, or Git doesn't know your name, the page
**Set up** comes first: it says what is missing and gets it with a click, on Fedora with your desktop asking for the password. Elsewhere
it shows the command. Later the settings have that page under **Agents**. The app starts the team and opens the start screen.
Right-click the icon for **New conversation** and **Stop the team**. In KDE, the same menu pins it to the
taskbar, and System Settings › Keyboard › Shortcuts gives it a key.

Pick a model under the text box, then write what you want done. The coordinator shows you what it talks about on the
canvas beside the chat, and each builder and reviewer has a canvas in its own thread. They use the coordinator's model, unless
you ask for another one, or for several at once to compare them. Each builder works in a Git worktree of its own. What they do
stands in the timeline, and the home screen leads to the tasks and says how the projects stand. You can add tasks yourself, start and
stop them, and ask the coordinator in plain words to take a merged task back. How all of this works is in
[config/tasks/](config/tasks/README.md). When you close the window, the team finishes what it's working on and then ends. Opening the app before that
brings you back to the same team. A team that waits for your answer hasn't finished, and neither has one with a command
that an agent left running in the background, such as a development server, so both stay. What you run yourself in a terminal
on the display doesn't keep the team: the last window asks before it closes, and names what still runs there. **Stop the
team** asks first when an agent is at work, or something runs that an agent left or that you started in a terminal, and names
it. `bun start stop` ends the agents' work without a question. What goes wrong
shows in a window, such as a Proton Pass that is signed out.

A start that can't write its data, for a full disk, a disk that is read-only or missing rights, says so before anything runs
(`room.ts`), and again when the disk gets full while it starts. From the app menu, each problem of a start can be tried again
in its window. A team that hangs is said after five seconds.

**No start waits for Proton Pass.** The window opens as soon as OpenCode's server runs, and the team's token for GitHub and the agents'
sign-in at Proton Pass are fetched beside that (`tokens.ts`). Proton Pass has two minutes for both, which is time to unlock it. Until then:

- A `git push`, a `gh` command, a review, a merge, and any command in a project with secrets wait for their token, also those of the project itself and for new worktrees. All else runs.
- After four seconds without an answer a line at the top of the window says that Proton Pass may be locked and what can't be done until
  then. "Try again" asks it once more. The line goes by itself when the tokens are there. Nobody has to answer it.
- After the two minutes, what needs a token is refused and says why. A Worker that was refused isn't asked why it stopped, its task
  stays open, and it goes on by itself when the token comes.
- `pass-cli` signs you out with each restart of the computer, because it keeps the key to its sign-in in the system's memory. The line
  says so at once, and nobody waits. What needs a token is refused as above, until you sign in on the page "Set up": the team then asks again
  by itself. After a sign-in in a terminal, press "Try again".
- When `pass-cli` isn't installed or the item isn't there, the line says so at once, with the way to "Set up". Then nobody waits either.

`pass-cli` is used only while it is the same program as when the app was opened. After an update of it, open the app again.

A start that takes longer than three seconds for something else, or asks for something, such as your name for Git, shows a small window
(`starting.ts`). Closing that window ends the start. Several clicks during a start open one window, and a click while the app is being set up
brings that window to the front. Only the first start needs the internet.

When OpenCode's server ends by itself, such as when the memory was full, the team ends what the commands of agents left
running (`left.ts`) and starts the server again with the same address and password. The windows stay and say it in one line.
A thread that was at work is told once that it was interrupted, and goes on when "Threads go on after a restart" is on. After three ends within five minutes, or when the server can't be
started again, the windows ask whether to try again, and "More" shows the end of `server.log`.

Stopping the team ends the program in front in each of its terminals, also one that ignores that it is asked to. What you put into
the background there with `nohup` stays, as in any terminal.

When the team's process is killed, everything ends with it but the window. That one stays for what you wrote in it, says so,
and can't be used with the next team.

The team ends about 15 seconds after the last window is closed, when nothing works any more. Nothing runs after that, so a
reminder that comes due later is shown at the next start.

The app is a copy in `~/.local/share/projectile-committing/app`. After a `git pull`, run `bun install` and
`bun run install-app` again. To remove it, run
`bun run uninstall-app`. It says first what goes and what stays, and does nothing without a yes. Then it ends the app, takes it and
its entry in the app menu away, and asks for each part of what you made whether it may go too: your conversations and sign-ins,
your settings, and what can be made again. Without a second yes it stays. It follows no link, and leaves each folder alone that
isn't provably the app's.
What the installation downloaded for building stays in `~/.blood` and `~/.cache/seer`.

### A new version takes its place

`bun run install-app` puts the new version in place at once when no team runs. While one runs, and always with `--next`, it
leaves the app in use as it is and puts the new one beside it, in `app.next`. That one takes its place between two starts of
the app, so a team that runs never reads the files of two versions. An app from before this has to be closed at the end of the
installation, which waits for that. `built.json` in each says which commit it was built from, in which folder, and whether
that had changes that are in no commit.

At the first start, the process of the version before watches the new one. It has started once the server ran and a
window of the team was open for three seconds; the window "Set up", which can come before, doesn't count. When it ends
with an error before that, or gives no sign of life for a minute, the version before comes back by itself (`app.old`)
and says why in its window. When you close it before that, the next start is the first one.

A computer that goes off in the middle loses no data, and the next start goes on from there: the two versions change
places in one step. Only on a disk that can't do that, such as some network folders, there is a moment without an app,
and after a cut right then the app has to be installed again.

Before that start the databases of the tracker and of OpenCode are copied to `before-first-start`, and stay there until
the next new version. Without room for them nothing changes. When the version before comes back, it gets back those
whose tables the new version had changed, because it may not know the new ones, and the window says that what agents did
in between is gone from their conversations. What was in them by then is in `from-failed-start`, until the next new
version. The settings need no copy: a version leaves in them what it doesn't know. Once the new version has started,
nothing goes back by itself.

### Updates by a click

`update/` finds a newer version, builds it with the new version's own `install.ts --next`, and leaves it for the next start.
The window starts it and shows what it says ([format/](../format/README.md#updating)).

- **What may be built.** Only a commit of main in this repository whose checks on GitHub all passed, `check.yml` among them.
  After fetching it over HTTPS, Git has to find it on main's own line, after the version in use: what only came along with a
  merge, an older version, a tag or a fork's branch called "main" is refused. The address stands in the code.
- **Where.** In `~/.local/share/projectile-committing/update/source`, a clone that nobody else uses. Each time it is made exactly
  what the commit is, and Git's settings, hooks and filters count for nothing there. Your own clone isn't touched, and neither is the
  folder that agents work in.
- **Who.** Only the window can start it, over its input. No agent has a tool or an address for it.
- **With what.** With the compilers of the system, and otherwise with its own tools in `update/home` (`tools.ts`): Rust and
  Blood, whose installers have to have the checksums that stand in the code. Nothing in your home counts for a build. Cargo and others
  read settings there that can name any program to run, and an agent may be allowed to edit files there without a question. No agent may
  write into the app's own folder. A program that an agent started with your permission can still write anywhere that you can.
- **How.** With the lowest priority for processor and disk, and with few of your variables. It ends with the window.
  `update/update.log` has what the last build wrote.

To run this folder as it is instead, install the window and the program that delivers to agents with
`cargo install --path ../crates/app --locked` and `cargo install --path ../crates/delivery --locked`, and to talk with
agents the one for voice with `cargo install --path ../crates/voice --locked`. Build the tracker
([tracker/README.md](../tracker/README.md)) into a folder of your `PATH`, and start the team in a terminal:

```sh
bun start          # the start screen
bun start --new    # a new conversation with the coordinator
bun start stop     # stops the team, also one that was started from the app menu
```

There, the team keeps running when you close the window, and the terminal shows what each conversation has cost. A
subscription shows as 0. Enter opens the window again, Ctrl+C stops the team. Each window closes first then, as with its "×", and asks when something
would be lost. When you keep one open, the team goes on. A second `bun start stop` or Ctrl+C stops it at once. When you sign
out of the desktop, nothing is asked. Only one team runs at a time: a second
start opens a window of the one that runs.

Everything the team keeps is in `~/.local/share/projectile-committing`: its own copy of the repository, its conversations,
OpenCode's sign-ins, what the tracker holds, and the logs in `server.log`,
`delivery.log` and `tracker.log`, and those of the last windows in `logs`. Only Claude Code, which Claude Agent runs, keeps its files in
its usual place. Your checkout and any other OpenCode on the computer stay as they are.
No variable that begins with `OPENCODE_` reaches the team either: a file with rules or plugins for another OpenCode would count
for the team's agents, after the rules of the team. The start names those that it left out (`apart.ts`).
Only you can get into that folder: the start closes one that others could get into, and says so. Agents' temporary files are in
`projectile-committing-` with your user's number, in the system's folder for such files, and only you can read them too.

The files with the agents' rules (`config/`, `front/`, the plugin of `crates/delivery`) and OpenCode's program mustn't change while a
team runs: the server reads them again, and without them an agent could do everything. When one changes or goes away, the
team is stopped at once and says so. Whoever runs this folder as it is meets that after a `git pull`.
Until then a rule from outside the folder holds: agents may do only what their own rules allow. The plugin for the setups takes it away as long as it runs
([config/setups/floor.ts](config/setups/floor.ts)).

The app was called Command center before, and kept everything in `~/.local/share/command-center-team`. The first start
or installation under the new name moves that folder and leaves a link in its place, because old conversations name
paths in it. The installation also replaces the old entry in the app menu. A window that was installed by itself is
removed with `cargo uninstall command-center`.

The team follows the `AGENTS.md` and `CLAUDE.md` of the project it works on, from its main checkout, and your own
`~/.config/opencode/AGENTS.md`. An `opencode.json` or `.opencode` folder in the project doesn't count for it, because a builder
could give itself more rights there.

**Another project** needs two things to have its pull requests merged: the GitHub token has to include its repository, and a
workflow on its default branch has to run for pull requests (`on: pull_request`). Its name doesn't matter.

- **Which tests count.** `check.yml` alone, if the project has it. Otherwise every workflow that ran for the pull request: each
  has to pass, and one that failed, was cancelled, was skipped or still runs stands in the way. Another one may begin a moment
  later, so they count two minutes after the last one began.
- **Who decides which count.** The branch that the pull request goes into, and never the pull request. One that adds, changes, moves or
  removes something in `.github/workflows` or `.github/actions`, or an `action.yml` in any folder, isn't merged here, whatever
  passed: you look at it and merge it on GitHub.
- **What they ran for.** A run counts for its own pull request and the base that it ran for. When that can't be told, the
  tests have to run again, and the refusal says what to do.
- **What isn't checked here.** What a workflow calls, such as scripts and `package.json`, can be changed by any pull request. The reviewer judges
  that. And nothing tells tests from other workflows: where only a linter ran, the pull request is merged on that. So name the
  tests of a project (below) when they skip some changes.
- **Without any tests** nothing is merged here either. The refusal says so, and you can merge on GitHub.

What is set for a project by its name, in the options of `./pull-requests` in `config/opencode.json`, counts before that. Use it
where only one workflow of several holds the tests, where one is always skipped, or for another branch than the default one:
`"repositories": { "owner/name": { "base": "trunk", "check": "test.yml" } }`. `"workflow_changes": "reviewed"` leaves a change of
the workflows to the reviewer, as in this repository.

## What stops a bad merge

`review_pull` and `merge_pull` are the only way the roles are meant to approve and merge, and each role sees only its own
tool. They refuse unless all of this is true:

- The reviewer approved exactly the newest commit, and that session made none of the commits.
- Every commit names the role and session that made it.
- The project's tests passed on that commit: in this repository `check.yml`, and elsewhere as said above. The answer and the
  timeline name the workflows that counted. `check.yml` skips pull requests that change only Markdown, so those come to you.

When GitHub refuses something, the tools say what is missing and who can add it. A permission that the token lacks is told
apart from a file that isn't there. For a pull request or a repository that it doesn't show, GitHub gives the same answer to both, and the
message says that.

`merge_pull` never waits. When the tests still run, it says so and the coordinator ends its turn, so it can answer you
meanwhile. The program then looks every 30 seconds, merges by itself once the tests have passed, and wakes the coordinator
with the result. All of the rules above are looked at again at that moment, and not only when the merge was asked for.
What ends the waiting without a merge, with a message that says why:

- a new commit, also one that the reviewer approved, a review that asks for changes, or a conflict;
- a test that failed. It is named, with the address of its run, as soon as it has failed, while the others still run. One
  that the workflow allows to fail (`continue-on-error`) counts as failed too;
- your word. The task that made the commits is mostly done by then, and the window has no "Stop" for a task that is done.
  So delete that task, close the pull request on GitHub, or tell the coordinator to call the merge off. A task that is
  still open can be stopped or put back, which ends the waiting too;
- the coordinator calls it off, or its conversation is gone;
- tests that didn't begin within 2 minutes or end within 45, and a GitHub that didn't answer in 15 minutes of trying. Time
  in which the computer slept doesn't count. Once GitHub was asked to merge and didn't say what became of it, it is asked
  on until it answers, because nobody can say "not merged" then.

When several conversations of the coordinator ask for the same merge, the one that asked last hears of it. Calling a merge
off after GitHub was asked for it, and before it said what became of it, asks for nothing more: the coordinator reads that
it isn't known yet, and a message tells the end. The same holds when its conversation is gone by then.

A merge that waits survives a restart, and is done once at most ([config/tasks/](config/tasks/README.md), "How everything
happens once"). `task_list` shows those that wait.

After three reviews that ask for changes, the coordinator asks you.

These are rules, not walls. All roles share one GitHub token, and the builder's commands run as you on this computer, so
a builder that ignores its instructions could get around them. Only a container and a separate GitHub sign-in for each
role would prevent that. The token does limit it to this repository, and without the *Workflows* permission it can't
change the tests' workflow file.

## Change it

| File | What it holds |
|---|---|
| `config/agents/` | What each role is told and may use. `config/roles.test.ts` tests the rights in OpenCode itself |
| `config/opencode.json` | The usual workflow, what is set for single projects and the number of rounds, the ready-made tasks and their limits, and what no role may do |
| `config/tasks/` | Tasks, messages between agents, decisions and reports ([its README](config/tasks/README.md)) |
| `config/pull-requests/` | `review_pull` and `merge_pull`. `rules.ts` decides, `github.ts` talks to GitHub, and `config/tasks/manager.ts` tries a merge again that waits for its tests |
| `config/links/` | A link inside a project counts as what it leads to, and a search gives out nothing that reading asks about, in every conversation ([its README](config/links/README.md)) |
| `config/claude-names/` | The models of a Claude subscription have their version in their names |
| `config/usage/` | `usage_look`, with which the coordinator, and no other role, sees what is used of each limit. It gets what the program that delivers to agents has read for the app (`ask.ts`), and passes on no program's own words, which may name an account (`words.ts`) |
| `config/canvas/` | `canvas_show`, `canvas_close`, `canvas_look` and `canvas_read`, and what the window asks. The calls are in [format/](../format/README.md). `layout.ts` splits the canvas, `files.ts` says which files may be shown, `shares.ts` knows which terminals the user shares with the agent, `store.ts` keeps each canvas in OpenCode's plugin storage |
| `front/` | Git for the server, which starts no program that only a repository names ([its README](front/README.md)) |
| `config/test-server.ts` | A real OpenCode server for the tests |
| `sign-ins.ts` | Keeps the tests away from the real programs that hold your sign-ins, such as `pass-cli` and `gh`. A test that would start one fails (`before-tests.ts`, which `bunfig.toml` loads first). `standIns` makes harmless ones for a test's own `PATH` |
| `test-port.ts` | A port that a test's server can have, and another one when somebody else is quicker |
| `parts.ts` | The parts that GitHub runs the tests in, side by side: one after the other they take longer than a job may. Every test file is in exactly one, also a new one. A part that comes near ten minutes gets divided there |
| `start.ts` | Starts the program that delivers to agents ([crates/delivery](../crates/delivery/README.md)), which starts the tracker, then the server and the window |
| `needs.ts` | What the installation needs to build everything |
| `control.ts` | How a second start reaches the team that runs |
| `apart.ts` | Keeps the settings of another OpenCode out |
| `rules.ts` | Stops the team when what holds its agents to their rules changes while it runs |
| `terminals.ts` | What runs in the terminals on the display |
| `home.ts` | The data folder, and the move from its old name |
| `update/` | Finds, fetches and builds a newer version |
| `versions.ts` | The version in use, the one before it and the one that waits |
| `stand-in-repository.ts` | A small repository for the tests of what installs and updates |
| `install.ts`, `desktop/` | Puts the app, its icon and its menu entry in place |

`bun run check` checks the types and runs the tests, those of the stand-in model in `../dev` too. A change works after the team is started again, in the installed app
after `bun run install-app`. One that the team merges reaches your checkout with `git pull`. The version of OpenCode in `package.json` should be the one that the
window is built with (`Cargo.toml`).
