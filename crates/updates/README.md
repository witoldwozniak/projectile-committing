# Updates

What the window shows about a newer version of the app: a card on Home, and lines under "Versions" in the settings. It says what is
new, how far a build is, and when the new version waits for a restart.

- What may be built and how it is built is in [team/update/](../../team/README.md#updates-by-a-click). This crate draws what that
  program says, and names the commit that the user saw.
- `crates/app/src/updating.rs` starts that program beside the window and talks with it over its input and output
  ([format/](../../format/README.md#updating)). It looks once a day, while the user wants that and is at the window. What
  stands on this computer is read at the start, each time Home itself is opened, and when the window gets the focus while Home
  is open. That asks nobody outside, and costs a program that runs for a moment. So a version that another window of the team
  built shows there too. A window that keeps the focus on Home all the while learns of it with its next look, or when the
  user leaves Home and comes back. Why the last look failed stays until somebody has looked again: only a look says it.
- Closing the window stops a build, and asks before. A restart asks before too, when an agent is at work or something runs in a
  terminal. It never comes without a click.
- No agent has a tool or a command for any of it.
