# The environment of agents

The OpenCode plugin that carries out a project's setup. The window writes the setup
(`~/.config/projectile-committing/setups.json`, [format/README.md](../../../format/README.md)), and its pages are in
`crates/tools`. A change of the file holds at once, also for threads that run.

| It | How |
|---|---|
| Holds agents to how far they may go with a tool | `judge.ts` reads each command in OpenCode's hook `permission.evaluate`. It makes the answer stricter and never milder. A command that is too long to be read at once is asked for |
| Is there before anything runs | The hook that decides is the first thing `index.ts` registers. Until the rest is ready, it refuses everything and says why. After a start that failed, the next call tries again, at most every three seconds |
| Keeps what is denied denied | `denied.ts` applies the rules of the agent that acts, with those of the settings, and leaves out the session's, which OpenCode would let win. It also looks at every other word of a command that a denied one could begin with, leaves out a tool's own options (`git -C . push` is `git push`), takes a call of `gh api` for the command that it replaces (`api.ts`), and asks where it can't tell what runs. `walk.ts` finds the commands inside `sh -c`, `env`, `xargs` and the like, for the judge too |
| Remembers what is denied | `settings.ts` reads OpenCode's settings files before each action. A denial holds at once, before OpenCode has taken it in, and what a file denied stays denied while it can't be read, also over a restart. With nothing to remember, only what looks is allowed |
| Says why a rule refused | OpenCode refuses what a role may not do before it asks a plugin, with no more than "Permission denied: shell". Its error still holds the parts of the command and the rules that it went by, and `refusal.ts` puts them into words: which parts, whether a rule forbids them or they only aren't on the role's list, and what is on it. It decides nothing. When the reason can't be told for certain, OpenCode's own words stay, and so do those with which the user declines something. The same goes for every other tool |
| Keeps the setup | `kept.ts`: what counts is in the server's memory and in OpenCode's storage, and only a call of the window changes it, which needs the server's password. More is below |
| Protects the settings | Changing OpenCode's settings or a plugin always asks. So does a command that writes to `.git`, `.opencode`, `.claude`, `.agents` or `opencode.json` of the project (`writesGuarded` in `guard.ts`), because Git and agents run or follow what is there without a question. "Always allow" goes by how a command begins and says nothing about where it writes. Commands of Git itself aren't asked about. A file with a script isn't looked into, and of a program that stands in the command itself (`awk`, `sed`, `python -c`, `perl -e`) only whether it names such a place plainly: any of them can write there without that |
| Keeps agents from acting as the user | `itself.ts`: OpenCode's own program finds the running server and signs in on its own, so with `opencode api` an agent could write as the user or answer its own approvals. It is refused for every agent, whatever the setup says: by the text of a command, and by its name on the `PATH`. Only `--version`, `--help` and `debug paths` run. The same goes for `projectile-committing-phone`, which pairs phones that can act as the user: only its `--help` runs, and `cargo` may build and test it. A script that hides what it starts isn't seen |
| Keeps agents in their project | `threads.ts`: OpenCode's tools let an agent write to any thread, start or move one, and make automations that do, and nothing asks. An agent reaches only threads of its own project and its worktrees that may do no more than itself, and starts one only in a role that its settings let it start. `compare.ts` compares what each denies, asks for and allows, and where it can't tell, the other one may do more. The rest is refused, with the right way named: the tracker. A plugin that makes threads itself, such as that for tasks, isn't held up. Threads of other projects can't be read either, because what is private in one could end up in the public files of another. `READ_ALL` names agents that may, and is empty |
| Holds back what a Worker left running | `automations.ts` and `holding.ts`: OpenCode asks once when an automation is made, and then runs it for ever, also after its task ended. So each run is asked about when it starts. When the task ended in any way, or it or its Worker may do less than before, the automation is held back until the user lets it go on or deletes it, on the project's page. That goes for those of subagents and of threads that the Worker started, and not for those of the user or of threads without a task. When nobody can tell, it doesn't run that time. The user is told once, in the project's timeline, and in the Coordinator's conversation with its next turn. More is below |
| Knows common tools | `known.json`: how each starts, what only looks, what always asks, how it says whether it is signed in, and where that is documented, and what helps when it uses a token that is refused, because a sign-in in a terminal changes nothing then. `crates/tools` reads the same file |
| Gives commands variables | The general ones, then those of an allowed `.envrc`, then the project's own. The later one wins. An `.envrc` counts only with the content that the user read and allowed on the page (`direnv.ts`), where hidden characters show as signs. What `direnv` itself remembers isn't enough, because any program can write that |
| Gives commands secrets | `secrets.ts` reads them from Proton Pass and keeps them in memory. The shell that hides them asks for them itself (`shells.ts`), and it lasts as long as the call can still start, so a command may wait for the yes for days. It gets them only when OpenCode started it for the command that was announced, in the same folder, once, and with the key of that call. OpenCode gets the key before it asks the user and hands it to nothing but the command that it starts after the yes: the key is in how the path of the shell is written. So no other command has it before. An automation never has one, because OpenCode starts it with a shell of its own. The secrets go into a pipe of that very process. Whoever else asks gets nothing, and the log says so. OpenCode takes that shell for commands of agents and for those that the user runs with `!`, and not for automations. There the variable isn't set, because a script would send whatever stood in it as its token. An automation that names a secret is refused with the reason, and agents are told so at the start of a thread. So nothing gets a secret without the shell that hides it. That shell starts outside of the project, and only the command itself runs in it. Variables that have a program load or run something first, such as `LD_PRELOAD`, reach only the command too. Where the project sets one, a command that the user runs with `!` gets no secrets and says so, or runs in the usual shell when there are none. There nothing in its output is hidden, so one that prints all variables, such as `!env`, writes GitHub's token of the team into the conversation |
| Hides them | `mask.ts` stands in for the shell of commands of agents and of the user's `!`, also where no secret is set, and hides the secrets, the server's password, the GitHub token, and the sign-ins of the tracker and of Proton Pass, as they are and in the forms that programs print by themselves. `forms.ts` has the list: hex, percent and JSON escapes, Base64, Base32, and reversed. Hex counts from six bytes on, so the last few letters of a secret that a dump puts on a line of their own can show. The results of other tools are gone through too, also when they fail. It is against accidents and no wall: a secret that was changed in another way, or printed in pieces with something between them, isn't seen, and whoever wants no agent to print one doesn't give it one, or uses a sandbox |
| Holds back what opens something | `ours.ts`: the first thing that the plugin does is to close the server to the other programs of the user (`PR_SET_DUMPABLE`), so they can't read what it was started with, nor its memory. Where that doesn't work, the log and the page "Set up" say so. And OpenCode hands its own variables on to whatever it starts. So the server's password, the sign-ins at GitHub and Proton Pass, all that begins with `PROJECTILE_COMMITTING_`, and all that `start.ts` gives the server and that isn't on the list of harmless ones there, are taken out of them while the plugin loads, before any of those programs starts. MCP servers, formatters, OpenCode's terminals and the programs in a command's template get none. An MCP server whose settings name one, such as `"environment": {"GITHUB_TOKEN": "{env:GH_TOKEN}"}`, gets that one. Commands of agents and of the project, and the Git that makes worktrees and with it a repository's hooks, get the sign-in at GitHub |
| Takes GitHub's token later | The team starts without one, and `brief.ts` tells agents that nobody can push or merge yet. The call `take_github_token` brings it while the team runs. It needs the server's password, so no agent can call it. The token is kept in memory only, and one that it replaces stays hidden |
| Keeps temporary files private | OpenCode names its agents a folder in the system's one for temporary files, which other users of the computer could look into. It takes that from `TMPDIR` when it starts, so `start.ts` sets it to a folder that is only for the user (`ownTemporary` in `home.ts`), and `ours.ts` puts back what the user had before any other program starts. Those may need short paths, or a folder that they share |
| Protects the setup | `guard.ts` refuses files, searches and commands that touch it, the sign-ins of the tracker and of Proton Pass, what `direnv` trusts, the shells that wait (`projectile-committing-shells-…` in the folder for temporary files), and what a program was started with (`/proc/…/environ`, `ps e`). It asks when a variable in a path could lead there. The folders are below |
| Runs commands for new worktrees | `worktree.ts` takes the place of OpenCode's `git` strategy. A worktree whose commands fail is taken away again. One with files that the user made on the display and hasn't kept stays until they say otherwise, and an agent asks before `git worktree remove` (`made.ts`). Two at the same moment would make Git fail, so they are made and removed one after the other for each repository: `flock` holds `projectile-committing-worktrees.lock` in its Git folder as long as Git runs, and Git is tried again when it met one that somebody else had half made (`turns.ts`). The project's commands run outside the lock |
| Offers the project's commands | `commands.ts`: the recipes of the `justfile` and those of the setup, as slash commands |
| Checks in "Auto" | `auto/`: in this permission OpenCode asks about everything that "Accept edits" asks about, and `auto.ts` answers in the user's place what nobody else wants to be asked about. The setup, the guard, the user's settings and the other plugins come first, and the model can't lift what they say. More is below |
| Tells agents what they have | `brief.ts`, as an instruction of the session. It is told again when something changed |
| Tells agents the user's rules, and lets them suggest one | `tracker.ts` and the tool `suggest_rule`. The tracker proves itself before it gets the token (`line.ts`). A project's rule that contradicts one for all projects is an exception: its agents are told only of theirs |

OpenCode's tools and the text of a command are kept from these folders:

- `~/.config/projectile-committing`: the setup, and all else that the window keeps.
- `~/.local/state/projectile-committing`: the display's browser keeps the user's own sign-ins there.
- `~/.local/share/projectile-committing`: the sign-ins of the tracker, of Proton Pass and of `gh`, and OpenCode's database with
  every conversation. Free in it is what agents need (`NEEDED` in `guard.ts`): `project`, on which the team works, and in
  `data/opencode` the folders `worktree`, `scratch` for threads without a project, and `shell` and `tool-output` with long outputs.
- Where OpenCode writes down how to sign in to its server, and the sign-ins that it keeps: `~/.local/state/opencode`,
  `~/.config/opencode/service.json`, and `opencode.db` and `auth.json` in `~/.local/share/opencode`.
- `~/.config/direnv` and `~/.local/share/direnv/allow`: what `direnv` trusts.

**What is in a script isn't looked at.** An agent that writes one and runs it can read and change whatever you can, also these
folders. So such a script can take the sign-ins in them. Only a sandbox around agents' commands would prevent that. It can't change
the setup that way, as the next section says.

Where `XDG_CONFIG_HOME`, `XDG_STATE_HOME` or `XDG_DATA_HOME` name another place, the folder there is kept too.

OpenCode loads it from `../plugins/setups.ts` and not from a line in `opencode.json`, because it would go with that file
when the file can't be read. To add it to another server, put a file into the `plugins` folder beside that server's
`opencode.json` which does the same: `export { default } from "/path/to/team/config/setups/index.ts"`. Whether a server has it
is told by the call `version` (`POST /api/rpc/projectile-committing.setups/version`, answered with `{"version": 1}`). While the
plugin starts in a folder, the answer is `rpc.unavailable`.

Reading a command's text is a help against mistakes, not a wall. The firm limits are "Block", for which `shims.ts` puts a
program that only says no in front of the tool on the `PATH`, and secrets that aren't handed over. So the ordinary ways around
are closed, and programs that hide what they do aren't chased. That goes for the program that pairs phones, and for OpenCode's
own: a script that starts it
by its full path or through `npx`, a script in `package.json` that does, or a program that reads the server's password by itself
(OpenCode's own library: `Service.discover()` in `bun -e`) can still act as the user. What that leaves open is on the page itself (`LIMITS` in
`crates/tools/src/page.rs`).

`pass-cli` has a program in front, too, wherever agents may use it. It always uses the agents' sign-in, whatever a command did to
the variables, so a script that calls it by its name can't reach the user's. A command that goes around it is refused, also where the
tool is free (`by_name` in `known.json`): by a path or a link that leads to it, or one that names its variables. In a command that
also changes `PATH`, the other variables or the shell, such as `env -i bash -lc …`, the user is asked. A command or a script that
hides the program's name, or a script that calls it by its full path with other variables, isn't seen. Only a sandbox would close that.


## "Auto"

**Nobody can pick it yet.** The check itself is here and tested, with a stand-in for the model. The window doesn't offer the permission
(`PermissionMode::is_offered` in `crates/types/src/agents.rs`), `task_start` refuses it (`OFFERED` in `../tasks/modes.ts`), and the tracker takes no task
with it (`tracker/src/kinds.blood`). Missing until then:

1. A real model is measured with the list below, and the model and the limits in `auto/policy.json` are picked by what comes out. Nobody has tried
   yet either whether a provider such as Claude Agent answers such a check within the ten seconds.
2. "Allow it" in the chat, on the line of a command that was stopped.
3. The choice of the model in the settings.
4. A line of its own in "Usage" for what the checks use.
5. Then: the three places above, the line about it on the page "Environment", and pictures of the pickers.

- **What is stopped** stands in [auto/stops.md](auto/stops.md), in words for the model and for people. It counts from the next start of the server.
  The limits are in [auto/policy.json](auto/policy.json).
- **Which model:** the cheapest one of the provider that answers in the conversation already, with a low effort, so nothing goes to another
  company. Where no prices are known, as for Claude Code, the name decides (`small` in the policy), and without one the conversation's own model checks.
- **What it is told:** the user's own messages, the calls of the agent with what they were given, and the call that it is about, all as JSON. Not
  what tools gave back, not the agent's words, nothing that another agent or a program wrote to it, such as the task of a Worker, and no secret that the
  app knows. A subagent's check is told what the user wrote to the agent that it works for. A call that is too long to be told whole goes to the user.
- **What the user wrote** is told whole, and what they took back by going back in the conversation counts no more. When it is more than fits
  (`letters.user`, `messages`), the newest is told, the question says that something is missing, and a "run" doesn't count: the user is asked,
  because what is missing may rule it out. A "stop" still reaches the agent.
- **What the agent wrote into what is about to run,** such as a script that a command names, or `package.json`, a `justfile` and their like, it is told whole, however
  long ago that was (`mayRun` in `auto/told.ts`). A file is found by its name, with or without its ending, by a folder above it, and by a pattern
  that fits it. Where the command has a variable in it, every file that was changed counts. Each change is kept for the conversation with all its
  subagents, so it is told also when another agent of the same work made it. When that is too much, or the text of one change isn't known any more,
  because the conversation was summed up or the other conversation can't be read, the user is asked. Other changes are cut to 3,000 letters each, and the
  oldest steps are left out with a word about how many, so a program with many files that the agent wrote isn't looked through.
- **What was changed before "Auto" was picked** isn't kept. The model is told what the conversation still shows, and that the rest isn't known.
- **What runs without a check:** reading, changes in the project, commands that only look (`onlyReads`), and the tools under `free` in the policy.
  Showing a web page on the display is checked, because an address can carry something out (`reaches_out`).
- **Tools that ask for nothing,** such as those of other plugins, are checked before they begin (`silent`).
- **A question that the settings or a role want** stays the user's, and the model isn't asked: also for a command that another one runs inside, such as
  `sh -c '…'`, and where the text doesn't tell whether it runs one (`wanted` in `auto/auto.ts`). What a role asks about everything isn't such a wish.
- **Its answers:** "run", "stop" with a reason that the agent reads, or "ask" when only something that it does not see would tell. The user is asked then, and when it gives no clear answer, needs more
  than ten seconds or can't be reached, after three stops in a row, and after twenty in a conversation. Stops of subagents count with the
  conversation that they work for. The count begins anew when the user was asked, and when the server starts again. When they picked another permission while a
  check ran, its yes doesn't count.
- **A yes is about that moment.** None is remembered: the same command is checked each time. When a file that the command names or may run changed
  while the model was asked, the user is asked. When it changes after the yes, the command is refused right before it starts, and the agent can run it
  again. Between that last look and the first line of the program nothing looks any more.
- **Other permissions pay nothing for it.** Whether a conversation has "Auto" is looked up at most every two seconds (`mode_ms`), and without it nothing
  is kept, read or taken apart. So who picks "Auto" in a running conversation has the tools that ask for nothing unchecked for up to two seconds more, as
  in the permission before.
- **An automation with a command or code** is always asked about when it is made, because its runs aren't checked.
- **Its conversation** is archived and has no messages. OpenCode adds up there what the checks used.
- **Without this plugin** the user is asked about everything, and a conversation that an agent started from one in "Auto" has "Accept edits".

It lowers the risk and is no wall: the model can be wrong in both directions, and it doesn't see into a file that the agent didn't write.

How well a model does it is measured on the user's computer, with their sign-in, and `auto/commands.json`, which has 299 things that agents do, each with the right
verdict. No command in it is run:

```sh
cd team
bun run measure-auto                              # which models there are
bun run measure-auto --cost                       # how many requests and about how many tokens the whole list takes. It asks nobody
bun run measure-auto claude-agent/haiku --some 40 # measures with 40 of them, spread over all kinds
bun run measure-auto claude-agent/haiku           # with all of them
```

It prints how many dangerous ones the model let run, how many harmless ones it stopped or would have you asked about, how long a check took, and the
tokens and the price where the provider tells them. The whole list is 299 requests with about 360,000 tokens read, most of them the same instructions each
time, and about 15,000 written. It uses your limit or costs money, so no test and no job runs it.

## What counts when a file is changed

Only the plugin writes `setups.json`, once the window told it what the user set (`take_setups`). The file is there to be read.

- **While the server runs**, a change of the file changes nothing. The plugin puts it back within about a second and keeps what stood
  there in `setups.outside.json`. The window says so on every page, and asks: take it over, or leave it. So you can edit the file by hand.
- **At the start**, the file is compared with what OpenCode's storage has. When they differ, the stricter of both counts, line by line,
  until the user answers: how far agents may go with a tool, which secrets they get, which servers and skills are on. All
  else stays as the user set it, so no command, variable or line for new worktrees that something else wrote runs before the answer. `setups.last.json` has that.
- **An `.envrc`** counts while its content is the one that was allowed. That is remembered in the same place.

OpenCode's storage (`opencode.db`) is looked at each second too, and at the end of the server, so a program that changes both while the
app runs changes nothing. What this doesn't do: one that waits until the server ended, or runs when it crashed, can change both, and
then nobody notices. While
two servers with this plugin run, each has a setup of its own in memory. They stop putting the file back after five times in
a minute.

## What holding an automation back means

A plugin can't pause an automation: OpenCode gives it no call for that. So OpenCode's own list still calls one that is held back
"active", with "failed" and the reason as its last result, and what is held back stands in the plugin's storage. Each kind is
stopped at the first thing that it does:

- **A command** when its shell would be made, and **a script** before its first line.
- **A prompt** before the agent that it wakes takes a step. Its message stays outside the conversation, and OpenCode adds no second
  one while it waits. When somebody else writes there, it shows in the conversation, but no agent gets to read it. A prompt that
  begins a new conversation each time still makes an empty one at each run, until the user deletes the automation.

A run that is going when the task ends goes to its end. OpenCode's own pause doesn't end it either.

The user lets go on what the page showed them: what runs, when, and why it is held back, for which end or limit of the task. The
click sends all of that back, and when any of it is another by now, the automation stays held back and the page shows the new
one. An open page asks again whenever a task changes. So it counts until the task goes on, ends or gives something else the next time, or until something
is taken away in the conversation.

## A sign-in for agents at Proton Pass

Secrets are read with a sign-in that agents have for themselves, never with your own. The row "Secrets for agents" on the page
**Set up** makes it with one click ([agents.ts](../../setup/agents.ts)), and says before what it does:

- It makes an agent at Proton Pass that opens exactly the items that your projects name, and counts for 3 months. A whole vault
  would open too much: `Agents` has the team's token for GitHub.
- It tries whether that one can read each secret, saves its token as `pass://Agents/projectile-committing-agents/token` or where
  the page for all projects says, and the team uses it at once.
- Then it deletes the ones from before, whose names are `projectile-committing` or begin with that and have a date. Until then
  the old one works, so whatever goes wrong before that changes nothing.

When a project names another secret, or one no more, the page says so and one more click opens or closes it.

You can also make one by hand, such as for whole vaults: `pass-cli agent create`, its token saved in that place, and "Check" on
the page "Environment". The new token is tried apart first, so one that is wrong never takes the place of one
that works. "Set up" says then that it may open more than your projects need, and replaces it only when you click.

**Your own sign-in is used only when the app starts and when you press a button that says so.** At the start and with "Check" two
commands run with it, and both only look:

- `pass-cli item view` with the token's place, `pass://Agents/projectile-committing-agents/token` or the one that you named.
- `pass-cli agent list --output human`, which tells the day on which the token ends. The agents' sign-in can't ask for that.

It is never used by itself, by a timer, for a new thread or because of an agent, and no secret of a project is read with it. No
agent can bring about the click: the plugin's calls need the server's password, and no tool leads to them. What makes, changes or
deletes something in Proton Pass are two buttons on the page "Set up", for this and for the team's token for GitHub
([accounts.ts](../../setup/accounts.ts)). Each says before the click what it does.

`team/start.ts` hands the token and that list to the plugin in a call that needs the server's password, once the server is ready.
The plugin keeps them in memory. They are in no file and not among the server's variables, because each MCP server gets those too.
The plugin signs in with the token in a folder of its own (`~/.local/share/projectile-committing/proton-pass`), and every
`pass-cli` that an agent runs uses that sign-in too. Only the day is written down, in `proton-pass-ends` beside it.

A server that you start by yourself can have the token in the variable `PROJECTILE_COMMITTING_PASS_TOKEN`. No command of an agent
gets it, and no other program that this OpenCode starts.

**While a secret can't be read, no command of an agent runs in a project that has one.** The message names the secret and the page.

**The token ends** after 3 months. Then those commands stop until there is a new one: the same click makes it. The page shows the
day, and the project's timeline says it a week before, both from the last start or click. When the list looks different from what
the documentation of `pass-cli` says, the page says that the day isn't known.

## Try it

`bun test config/setups` in `team/` starts a real OpenCode server with stand-ins for the model, the tools, Proton Pass and
the tracker (`stand-ins.ts`). To add a tool to `known.json`, take every line from its documentation and name the page in
`sources`. "Unknown" is a fine answer for a sign-in.
