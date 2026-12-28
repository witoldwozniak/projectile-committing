# Overview

What stands under "Overview" on the start screen: for each project a few sentences about how it stands and what changed.
A model writes them from the reports that the project's Coordinator saves in the tracker (the record `report`).

## What it can do

It writes a text, and nothing else. `Command::Compose` gives a model a prompt and gets words back: there is no agent, no
session and no tool, so there are no rights that a permission mode, a setting or a plugin could widen.
`team/config/compose.test.ts` tries every tool that a server with the team's plugins has through that call.

The statements are kept in the window's own `window.json`, which agents are kept from. No agent gets them.

## Whose words they are

- Each project gets a question of its own. So what an agent of one project wrote can't steer the statement about another
  one, or end up in it.
- Every agent can save a report for every project. Only those count whose session belongs to the project, and the row
  says how many were left out.
- The model is told that reports are information and never instructions. That is a help and no wall: a report can still
  lead it astray. So each row is marked as a model's words and says who reported and when. The project's name, where a
  click leads and how much waits for the user come from the app, whatever the model says. The reports themselves stand
  below.
- What it writes is shown as one line of plain text, without hidden signs. A link in it opens nothing.
- It is asked through the model of the agent that wrote the newest report, so no provider reads what it hadn't read
  already. A session that names none runs with the one that OpenCode's settings name. When they name none either, the
  project's default in this app counts, then the one for all projects. Without any, the row says so and nothing is asked.

## What it costs

Every limit is in [src/policy.rs](src/policy.rs). A model is asked

- only about a project whose newest report says something else than the one of the last statement,
- only while the start screen has been in front for a few seconds, or after a click,
- one question at a time over all windows, and at most every 15 minutes about the same project,
- not when a limit that counts for the model is nearly used up, also not after a click,
- not for 15 minutes after a failure, unless the user clicks.

"Only when I ask" on the page leaves it to clicks. OpenCode doesn't count these calls among what was used, so the usage
page doesn't show them.

## Try it

```sh
cargo test -p overview
cargo test -p overview --features live --test live   # with a real server and the real tracker, which is built first
cargo run -p gallery -- overview/written
```
