# Links and searches

What is really behind a path, in every conversation on the team's server: chats, Coordinators, Workers and subagents.

OpenCode's rules for files go by the path as it is written. So through a link inside the project that leads out, an agent in
"accept edits" could read and write outside without a question, and read an `.env` under another name. "Ask first" reads as freely. This plugin has each
request count as what it really leads to.

- `links.ts` finds the real place, also of a file that isn't there yet, and says what the conversation's own rules allow there:
  outside the project what they say about other folders, inside it what they say about that file. `index.ts` asks it at every
  request to read, write, edit, delete, move or search.
- It only makes an answer stricter. In full access nothing is asked about, because its rules allow other folders too.
- A link that stays inside the project is no question. A worktree is a place of its own: the project's main folder is outside.
- When it can't be told where a link leads, such as in a circle, the user is asked.

## What a search gives back

OpenCode asks about `grep` by the words that are looked for. So in "ask first" and "accept edits" it gave out the lines of an `.env`, while
`read` is asked about there. `contents.ts` has the rules for `read` hold for what comes out of a search too, and for a Worker whose mode was lowered those of
the lower mode:

- A search in one such file, named as its `path`, is asked about, also through a link.
- A search in a folder leaves these files out, also when `include` names them, and tells the agent which. No search
  opens them: OpenCode's own only asks what there is to ask and tells what is wrong with a pattern, with an `include` that fits
  no file, and `search.ts` does the searching without them. So nothing depends on what is in them, not how much is found and not
  how long it takes: with that an agent could guess a password letter by letter. What is left out doesn't go by `.gitignore` or
  `.ignore` either, which an agent may write while a search runs.
- Where searching itself is a question, as the user's own rules can have it, the answer counts for everything it finds.
- A patch that gives such a file another name is asked about, because it could be read freely under that one.

## What an "always" doesn't free

OpenCode keeps "Always allow" for one read or one edit as one for all files, for every agent in the project. For a file whose
reading the conversation's rules ask about by its name, such as an `.env`, it doesn't count: the user is asked each time. The
words of such an approval end as in [format/each-time.json](../../../format/each-time.json), and the window then doesn't offer
"Always allow". The same goes for a link that leads out. "Ask first" and "accept edits" both name them. In a conversation without a
mode, whose rules may ask about all files and name none, what the user allows for good frees an `.env` too.

The same holds for a change of what makes a program run, or says what agents may do, when somebody only opens the project or asks
Git about it (`RUNS` in `contents.ts`, and the rules for `edit` in both modes): anything in a `.git` folder, a `.git` file, a folder whose
name ends with `.git`, `opencode.json`, and the folders `.opencode`, `.claude` and `.agents`, wherever they are in the project. Reading
them is free, except Git's own settings (`.git/config`, also of submodules, worktrees and bare repositories), where the address of a remote
can hold a password: these ask like an `.env`, in both modes. In a conversation without a mode reading them stays free, but a change is
asked about there too: only full access lets an agent make one by itself.

## What stays open

- In a conversation without a mode, OpenCode's own rules hold, and they let an agent change an `.env` without a question. An edit
  tells whether the text that it replaces is there, so an agent could find out by trying what the file has. "Accept edits" asks.
- With more than 5,000 such files, or very long names, in a folder a search there is refused with the reason.
- Between the look and the step somebody can change the link. An agent that may run commands could do that, and each command has a
  question of its own in that mode.
- What a command does itself isn't looked at. In "accept edits" and "ask first" the user is asked about it, until they allow commands that
  begin like it for good.
- `package.json`, a `justfile`, `.husky`, `.vscode/tasks.json` and `.mcp.json` can run something too, once somebody uses them, and
  `AGENTS.md` and `CLAUDE.md` tell agents what to do. "Accept edits" lets an agent change these.
- A hard link is the same file under two names, and nothing tells which of them is meant.
- OpenCode's experimental switch for several computers, which the team's settings leave off, brings folders that this doesn't know.
- A server without the team's plugins goes by the written path.
