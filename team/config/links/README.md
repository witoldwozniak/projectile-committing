# Links and searches

What is really behind a path, in every conversation on the team's server: chats, Coordinators, Workers and subagents.

OpenCode's rules for files go by the path as it is written. So through a link inside the project that leads out, an agent in
"accept edits" could read and write outside without a question, and read an `.env` under another name. This plugin has each
request count as what it really leads to.

- `links.ts` finds the real place, also of a file that isn't there yet, and says what the conversation's own rules allow there:
  outside the project what they say about other folders, inside it what they say about that file. `index.ts` asks it at every
  request to read, write, edit, delete, move or search.
- It only makes an answer stricter. In full access nothing is asked about, because its rules allow other folders too.
- A link that stays inside the project is no question. A worktree is a place of its own: the project's main folder is outside.
- When it can't be told where a link leads, such as in a circle, the user is asked.
- An "always" counts once here: the next step through that link is asked about again.

## What a search gives back

OpenCode asks about `grep` by the words that are looked for. So in "accept edits" it gave out the lines of an `.env`, while
`read` is asked about there. `contents.ts` has the rules for `read` hold for what comes out of a search too, and for a Worker whose mode was lowered those of
the lower mode:

- A search in one such file, named as its `path`, is asked about, also through a link.
- A search in a folder leaves these files out, also when `include` names them, and tells the agent which. OpenCode's own search
  runs first, asks what there is to ask, and is the result when there is no such file. Otherwise `search.ts` searches again
  without opening them, and nothing of the first result is used, not even how much was found: with that an agent could guess a password
  letter by letter. Whether the first search ran out of time is what's left (below).
- Where searching itself is a question, as in "ask first", the user's answer counts for everything it finds.
- A patch that gives such a file another name is asked about, because it could be read freely under that one.

## What stays open

- In "accept edits" an agent may change an `.env` without a question, as the mode says. An edit tells whether the text that it
  replaces is there, so an agent could find out by trying whether the file has a certain text.
- The first search does go through these files, and it ends after 30 seconds. An agent that is after what is in them can make a wrong guess
  run into that end, with more than a gigabyte of files that it writes itself, and so find out a password bit by bit without a question.
- With more than 5,000 such files in a folder a search there is refused with the reason.
- Between the look and the step somebody can change the link. An agent that may run commands could do that, and each command has a
  question of its own in that mode.
- What a command does itself isn't looked at. In "accept edits" and "ask first" the user is asked about it.
- A hard link is the same file under two names, and nothing tells which of them is meant.
- OpenCode's experimental switch for several computers, which the team's settings leave off, brings folders that this doesn't know.
- A server without the team's plugins goes by the written path.
