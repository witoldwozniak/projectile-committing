# Links

OpenCode's rules for files go by the path as it is written. So through a link inside the project that leads out, an agent in
"accept edits" could read and write outside without a question, and read an `.env` under another name. This plugin has each
request count as what it really leads to, in every conversation on the team's server: chats, Coordinators, Workers and
subagents.

- `links.ts` finds the real place, also of a file that isn't there yet, and says what the conversation's own rules allow there:
  outside the project what they say about other folders, inside it what they say about that file. `index.ts` asks it at every
  request to read, write, edit, delete, move or search.
- It only makes an answer stricter. In full access nothing is asked about, because its rules allow other folders too.
- A link that stays inside the project is no question. A worktree is a place of its own: the project's main folder is outside.
- When it can't be told where a link leads, such as in a circle, the user is asked.
- An "always" counts once here: the next step through that link is asked about again.

## What stays open

- Between the look and the step somebody can change the link. An agent that may run commands could do that, and each command has a
  question of its own in that mode.
- What a command does itself isn't looked at. In "accept edits" and "ask first" the user is asked about it.
- A hard link is the same file under two names, and nothing tells which of them is meant.
- OpenCode's experimental switch for several computers, which the team's settings leave off, brings folders that this doesn't know.
- A server without the team's plugins goes by the written path.
