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
  lead it astray. So each row is marked as a model's words. The project's name, where a click leads and how much waits
  for the user come from the app, whatever the model says, and so does the hint that a report names something that waits.
  The reports themselves stand below. What the app says about what waits stands above the model's words.
- Agents should leave the field for what waits empty when nothing does. "Nothing", "None" and the like count as empty too:
  the list is in [src/policy.rs](src/policy.rs).
- A statement that says that nothing waits isn't shown beside something that does. The words for that are a list in
  [src/policy.rs](src/policy.rs), in English and Polish, so it doesn't find every way to say it.
- What it writes is shown as one line of plain text, without signs that nobody sees. A link in it opens nothing. Nothing
  that an agent can choose, such as the name of its conversation, stands among the app's own words. What a provider says
  about a failure stands in quotes.
- A report goes only to the provider that wrote it. The window asks OpenCode with which model the session ran when it
  reported (`Command::RanWith`). When nobody knows, nothing is asked, and the row says so. When agents of one project use
  several providers, that of the newest report counts, and the row says how many reports are left out for that.

## What it costs

Every limit is in [src/policy.rs](src/policy.rs). A model is asked

- only about a project whose newest report says something else than the one of the last statement,
- only while the start screen has been in front for a few seconds, or after a click, which covers each project once,
- one question at a time over all windows. Projects take turns: the one whose last turn is the longest ago is next,
- at most every 15 minutes about the same project, after failures in a row only after 15 minutes, an hour and four hours,
  and 12 times within an hour over all projects. A click on "Sum up now" doesn't wait for
  these. While a model reads, the button says "Summing up…", and a click on it stops everything until the user clicks
  again or comes back to Home. What the model writes at that moment is still taken in,
- not when a limit that counts for the model is nearly used up, also not after a click,
- without the effort that the agent uses, because the text is small.

When the switch "Sum up projects by itself" on the settings page is off, only clicks count. The same applies when what
was kept can't be read. The switch is kept in `window.json` with the statements and not among the settings. OpenCode doesn't count
these calls among what was used, and the usage page says so.

## Try it

```sh
cargo test -p overview
cargo test -p overview --features live --test live   # with a real server and the real tracker, which is built first
cargo run -p gallery -- overview/written
```
