# What agents have to work with

The OpenCode plugin that carries out a project's setup. The window writes the setup
(`~/.config/projectile-committing/setups.json`, [format/README.md](../../../format/README.md)), and its pages are in
`crates/tools`. A change of the file holds at once, also for threads that run.

| It | How |
|---|---|
| Holds agents to how far they may go with a tool | `judge.ts` reads each command in OpenCode's hook `permission.evaluate`. It makes the answer stricter and never milder |
| Keeps what is denied denied | `denied.ts` applies the rules of the agent that acts, with those of the settings, and leaves out the session's, which OpenCode would let win. It also looks at the commands inside `sh -c`, `env`, `xargs` and the like, and asks where it can't tell what runs. `walk.ts` finds them, for the judge too |
| Remembers what is denied | `settings.ts` reads OpenCode's settings files before each action. A denial holds at once, before OpenCode has taken it in, and what a file denied stays denied while it can't be read, also over a restart. With nothing to remember, only what looks is allowed |
| Protects the settings | Changing OpenCode's settings or a plugin always asks |
| Knows common tools | `known.json`: how each starts, what only looks, what always asks, how it says whether it is signed in, and where that is documented. `crates/tools` reads the same file |
| Gives commands variables | The general ones, then those of an allowed `.envrc`, then the project's own. The later one wins |
| Gives commands secrets | `secrets.ts` reads them from Proton Pass and keeps them in memory. `mask.ts` stands in for the shell and hides them in what a command prints |
| Protects the setup | `guard.ts` refuses files and commands that touch it, the sign-ins of the tracker and of Proton Pass, and what `direnv` may load |
| Runs commands for new worktrees | `worktree.ts` takes the place of OpenCode's `git` strategy. A worktree whose commands fail is taken away again |
| Offers the project's commands | `commands.ts`: the recipes of the `justfile` and those of the setup, as slash commands |
| Tells agents what they have | `brief.ts`, as an instruction of the session. It is told again when something changed |
| Tells agents the user's rules, and lets them suggest one | `tracker.ts` and the tool `suggest_rule` |

OpenCode loads it from `../plugins/setups.ts` and not from a line in `opencode.json`, because it would go with that file
when the file can't be read. To add it to another server, put a file into the `plugins` folder beside that server's
`opencode.json` which does the same: `export { default } from "/path/to/team/config/setups/index.ts"`. Whether a server has it
is told by the call `version` (`POST /api/rpc/projectile-committing.setups/version`, answered with `{"version": 1}`). While the
plugin starts in a folder, the answer is `rpc.unavailable`.

What it can't do is on the page itself (`LIMITS` in `crates/tools/src/page.rs`).

## A sign-in for agents at Proton Pass

Secrets are read with a token that opens only the vaults you pick, never with your own sign-in:

```sh
pass-cli agent create projectile-committing --expiration 3m --vault Agents
```

It prints a token once. The server needs it in the variable `PROJECTILE_COMMITTING_PASS_TOKEN`. The plugin signs in with it
in a folder of its own (`~/.local/share/projectile-committing/proton-pass`), and every `pass-cli` that an agent runs uses
that sign-in too. The variable reaches no command of an agent. `team/start.ts` doesn't set it yet.

## Try it

`bun test config/setups` in `team/` starts a real OpenCode server with stand-ins for the model, the tools, Proton Pass and
the tracker (`stand-ins.ts`). To add a tool to `known.json`, take every line from its documentation and name the page in
`sources`. "Unknown" is a fine answer for a sign-in.
