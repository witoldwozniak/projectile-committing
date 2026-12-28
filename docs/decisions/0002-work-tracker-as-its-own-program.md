---
status: accepted
date: 2026-12-27
decision-makers: the maintainer
---

# Make the work tracker a program of its own

## Context and problem statement

The work tracker holds projects, issues and project updates. It is built in, runs on the user's computer, stays small and keeps its data in its own SQLite file. Agents change it with
tools, and the start screen reads it. What should run it?

## Considered options

1. A plugin of the OpenCode server, like the canvas
2. A program of its own, beside the server

## Decision outcome

Chosen: a program of its own. The maintainer's reason: "I want it to be independent of the harness under the hood." The harness is
OpenCode today.

### Consequences

- The tracker can be read while no OpenCode server runs.
- The program has to be started, stopped, protected with a sign-in and watched.
- The window needs a second connection, with its own error handling.
- How the agents and the window connect to the program is still open. So is how the tracker learns which role is calling:
  over MCP, OpenCode passes on only the conversation's ID, and asking the OpenCode server for the role would tie the
  tracker to the harness.
- The choice is hard to undo, because the window and the agents' tools depend on how the tracker is reached. The SQLite
  file could stay where it is.

## Pros and cons of the options

Both were tried on 2026-12-27 as throwaway versions, with OpenCode 2.6.7 and a stand-in model.

### A plugin of the OpenCode server

- Good: nothing extra to start, stop or sign in to.
- Good: a tool call carries the role and the conversation, so the tracker can record and check both.
- Good: the window already talks to a plugin this way, for the canvas.
- Good: two project folders read the same SQLite file, and a change in one was announced to a listener on the other.
- Bad: it can't be reached while the server is off, and the team started from the app menu stops when it's idle.
- Bad: it depends on OpenCode's plugin interface, which can change with an update.
- Bad: it loads once per project folder, so several copies write to one file.

### A program of its own

- Good: Discord or the start screen can read it without OpenCode.
- Good: an OpenCode update can break only the connection, not the tracker.
- Bad: one more program to run, protect and watch.
- Bad: over MCP, a tool call carried the conversation's ID and no role.
- Bad: OpenCode started one copy of a local MCP server for each folder. One shared program needs another connection, such
  as MCP over HTTP, which wasn't tried.
