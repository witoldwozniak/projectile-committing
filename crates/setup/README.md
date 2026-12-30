# Set up

The page that shows what the app needs from this computer, and gets what is missing with a click. It is there before the
team can start, as a window of its own, and later as a page of the window (the settings and the palette open it).

- What is needed, how it is checked and what gets it is in [team/setup/](../../team/setup/rows.ts). This crate draws the rows
  and says which one to do. It knows no command.
- `crates/app/src/setting_up.rs` starts that program beside the window and talks with it over its input and output
  ([format/](../../format/README.md#setting-up)).
- No agent has a tool, an address or a command for any of it. An agent's shell runs as the same user, so it could start the
  same programs itself: what stands in between is the approval of a command, and the desktop, which asks for the password.

- The rows about accounts are in [accounts.ts](../../team/setup/accounts.ts): the user's sign-in at Proton Pass and in Claude
  Code, and the team's token for GitHub. [agents.ts](../../team/setup/agents.ts) has the sign-in of agents for the secrets of
  projects, and [claude.ts](../../team/setup/claude.ts) a newer Claude Code. The user's own sign-in is used only at a click. A secret goes to other programs only over their input or in a
  variable of their own.

A new row is an entry in `team/setup/rows.ts`. The window needs no change for it.
