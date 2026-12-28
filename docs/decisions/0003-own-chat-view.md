---
status: accepted
date: 2026-12-28
decision-makers: the maintainer
---

# Draw our own chat view, and know the harness only in one crate

## Context and problem statement

[Decision 0001](0001-own-app-with-opencodes-chat-view.md) built the app around OpenCode Desktop's own chat view, text
box, approvals, file viewer and pickers. The app now gets a design of its own, laid out like Discord
([docs/plan.md](../plan.md)), and several builders work on it at the same time. Should it keep OpenCode's views?

## Considered options

1. Keep OpenCode's views and arrange our own around them
2. Draw our own views, and keep only OpenCode's client

## Decision outcome

Chosen: our own views. The plan gives the maintainer's reasons: the app should not look and work like OpenCode Desktop,
and the view should not depend on what runs the agents.

### Consequences

- The window knows only the types in `crates/types`. One crate, `crates/opencode`, turns OpenCode's words into them and
  keeps using its client.
- Drawing messages, writing them and answering requests is ours to build. It is the most work in the plan.
- OpenCode's views stay until ours are done, each in the file of the part that replaces it (`crates/app/src/parts/`).
  `crates/opencode-crates.json` lists them, and a test fails when one is added or one that is gone stays on the list.
- The browser pane, the terminal and the client for speech stay OpenCode's for good, each behind a wrapper.
- An OpenCode update can still break the adapter and the wrappers, so OpenCode and Rune stay pinned.
- The choice is easy to undo as long as the old views are in the Git history: conversations stay on the server.

## Pros and cons of the options

Counted at the commit before the split.

### Keep OpenCode's views

- Good: they exist, and get better with each update.
- Bad: they are styled and laid out as OpenCode's. Reactions, reply threads, edits and dense rows have no place in them.
- Bad: 16 of 19 source files named an OpenCode crate, and all views share one state type that has to implement all of
  their interfaces, so builders would work in the same files.

### Draw our own views

- Good: they can look and work as the plan says.
- Good: each part can be built, drawn and tested by itself from recorded conversations, without a server.
- Good: a second harness needs a second adapter and nothing else.
- Bad: the most work. What OpenCode's views do today has to be built again.
