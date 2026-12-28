---
status: superseded by [0003](0003-own-chat-view.md)
date: 2026-12-23
decision-makers: the maintainer
---

# Build our own app around OpenCode's chat view

## Context and problem statement

The command center is a desktop window for steering agents, with a frontend in Rune and OpenCode server as the backend.
Its first version is only a chat. OpenCode's own desktop app is also written in Rune and talks to the same server. What
should the command center grow from?

## Considered options

1. Our own app, which reuses OpenCode's chat view and client
2. A modified copy of OpenCode's desktop app
3. A plugin in the normal OpenCode desktop app

## Decision outcome

Chosen: our own app, which reuses OpenCode's chat view and client. No reason was given with the choice.

### Consequences

- The whole layout is ours, including the central display pane planned for later.
- We build everything around the chat ourselves.
- An OpenCode update can break our code, so OpenCode and Rune are pinned to one commit each and moved on purpose
  (README, "Updating OpenCode and Rune").
- The choice is easy to undo: only our own code would change, and conversations stay on the server.

## Pros and cons of the options

The numbers were measured on 2026-12-23, at OpenCode commit `0ba8cb0`.

### Our own app

- Good: the layout is entirely ours.
- Good: a small first version (184 lines) sent a message and showed the live reply, and it rebuilt in 1 to 3 seconds
  after an edit.
- Good: OpenCode's developers
  [offer these crates to other Rune apps](https://github.com/anomalyco/opencode/blob/0ba8cb07adf79ac1efe4325ba65aa33279d6b28e/packages/desktop/AGENTS.md).
- Good: we choose when to take updates.
- Bad: everything around the chat is ours to build.
- Bad: an update can break our code.

### A modified copy of OpenCode's app

- Good: everything it does today is there from the start.
- Bad: it is about a million lines and had 1,782 commits in the week before, so we would be merging constantly.
- Bad: a one-line edit took over 2 minutes to rebuild, with another build running.

### A plugin in OpenCode's app

- Good: the least code, and OpenCode keeps updating itself.
- Bad: it can add panels and windows but can't replace the main layout.
- Bad: it adds nothing to a chat, which the app already is.
