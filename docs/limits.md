# Rarer limits

What most people never meet. The limits that everybody should know are in the [README](../README.md#known-limits), and what an agent could
do to you in ["Before you trust it"](../README.md#before-you-trust-it).

## Requests and tasks

- In "ask first" and "accept edits", a link inside the project that leads out is asked about like the place it leads to. That is a help and no
  wall: somebody can change the link right after the look, a hard link can't be told from the file, and a server without the
  team's plugins goes by the path as it is written ([more](../team/config/links/README.md)).
- In "ask first" and "accept edits", a search leaves out files such as `.env`, and one in such a file by its name is asked about, like
  each change to them. "Always allow" for another file doesn't free them there. A conversation without a mode lets an agent
  change them, and an edit tells whether the text that it replaces is in them. Whoever has secrets in such a file picks a mode.
- Before an agent changes what Git or OpenCode takes programs, settings or skills from, such as `.git/config`, you are asked each time,
  but not in "full access". Also through a link, but not through a hard link, which can't be told from the file. Other files that can run something once somebody uses them, such as `package.json` or a `justfile`, and
  instructions such as `AGENTS.md` count as any other file ([more](../team/config/links/README.md#what-an-always-doesnt-free)).
- What agents may use is changed only in the window. When a program changes the file while the app is off, the app asks at the next start,
  and the stricter of both counts until then. A program that also changes OpenCode's database while the app is off isn't noticed.
- A command from your own settings can name an agent. In a project's main channel the Coordinator gets the conversation back at
  once, but the command's first step may still be done by the agent that it names.
- An `.envrc` counts only once you allowed it on the project's page, also when you ran `direnv allow` in a terminal before.
- A secret is hidden in what commands and tools print as it is, reversed, as hex, with percent or JSON escapes, and as Base64 or
  Base32. In any other form it shows, also in pieces with something between them. Of one that a hex dump breaks into lines, a piece of up to five letters at the beginning
  or the end can show. A secret of fewer than seven letters isn't found in Base64 and Base32, and one of fewer than four isn't in hex.
- A question from a tool that belongs to no conversation, which a few MCP servers ask, is missed when it was asked
  before the window opened, in a project where no agent runs. Opening the project shows it.
- An approval shows the command and the change as OpenCode gives them. When another plugin of yours took a part out of a
  command, such as a `cd`, or a formatter changes the file after it was written, the card doesn't say so.
- A message that OpenCode had taken but not begun to read when it ended is read after the restart, unless it is more than a day
  old or work doesn't go on after a restart in your settings. That needs the app or its program for messages to run on the
  same computer as OpenCode, with Linux.
- Agents wait for the network as long as it takes, and go on when their provider can be reached again. With a provider that OpenCode
  reaches through the AI SDK, which are those without a package of OpenCode's own, a run still fails after about a minute and a half.
- The same can wake an agent for a message that another program put into OpenCode for its next run only, because OpenCode
  doesn't say which ones those are.
- Two windows that are open on the same question of a Worker can both send an answer when Enter is pressed in both within a
  moment. The second one then goes into the work that the first began.
- The team merges only what workflows of GitHub Actions have tested for the pull request itself. A project whose tests run elsewhere,
  or only when something is pushed, has none that it can find, so you merge there on GitHub. The same goes for a pull request that changes the
  workflows, and for one where a workflow was skipped ([more](../team/README.md#use-it)).
- An agent that takes a task up itself right after your start can choose or replace its role, model and place without a
  warning, such as the project's own folder in place of a worktree. The same goes for a task that was taken up while no
  window was open. Its rights, its goal and its check are always said beside the buttons to start and to stop it.
- What the Coordinator reads of your limits can be up to five minutes old, and it says how old it is. When a limit can't be read, it gets
  the reason only in the app's own words, because those of Claude's or ChatGPT's program may name your account. The page Usage has
  the others.
- Where an agent runs commands without a question, an attempt in a duel can also write into the worktrees of the others. The
  comparison shows that as the work of the one whose worktree it is, and nothing says so.

## The display

- An agent that reads a terminal you share gets at most its newest 1000 lines or 40 kB at once. When you type in another terminal
  of the same conversation at that moment, it may have to try again. What it has read stays in the conversation after you stop
  sharing, also when you shared it by mistake and took that back with the next click. Should the window crash, the terminal is private again after half a minute at most.
- Sharing decides what the agent's tool for terminals gives it. The commands that an agent runs are programs of yours, and what those
  could do is in ["Before you trust it"](../README.md#before-you-trust-it).
- A PDF that needs a password isn't opened, and the text of a scan isn't recognized.
- At most 32 MiB of a PDF's text are copied at once, which is about 15,000 full pages. The clipboard would hand over nothing of
  a longer text, so the app copies none of it and says so.
- A long copy from a PDF doesn't replace what you copied elsewhere in the meantime, and offers itself instead. On a Wayland
  desktop without the data-control protocol, such as GNOME, the app sees a copy in another program only once its window is in front
  again.
- Each PDF is read in a process of its own. Only on Linux is that process limited in its memory and shut in, without
  files, network or other programs. Linux needs Landlock for that (kernel 6.2 or newer), and without it no PDF is read
  here, and the display offers to open it in another program. The process finds fonts in the folders of the system and in
  the usual ones of the user, also through links there, but not in others that a file of fontconfig names. Such a file
  is ignored when a link leads to it.
- The built-in browser is downloaded from OpenCode, which keeps only a few earlier versions. When the one this app accepts
  is gone from there, a new computer has no built-in browser until the app is updated, and links open in your own.
- A page in the built-in browser can't be told that it has lost the keyboard, so it may go on drawing its cursor. What you type
  then goes nowhere, and the window says so in yellow above the text box. A click into the page gives it the keyboard.
- Each window that is open at the same time has a browser of its own, so what you sign in to in the first isn't signed in in the
  second. The first keeps your sign-ins, and the second its own, for the next time that there are two.
- The addresses of the pages that you have open with your sign-ins stand in `window.json` in the app's folder, which only you can
  read, so that they come back after a crash. They leave it when you close the tab. One with something in it that
  is named like a code or a password isn't kept, so its page doesn't come back. Anything long that is given with an address
  is left out of it.
- Web pages are asked for unsaved changes when their tab or the window is closed: with the "×", with Alt+F4, and when you log out
  or shut down in KDE Plasma 6, which closes the windows first. A page that doesn't answer in two seconds is closed without a
  question. An update asks too, first in the window where you click "Restart", then in the others that are open, and so does
  stopping the team from the app menu or a terminal. Nobody asks when you stop it a second time, nor when the system ends the app
  without closing its window.
- While such a question is open, the app doesn't hold on to the computer: Plasma says after 10 seconds which app is still open, and
  logs out after two more minutes at the latest.
- A page that another one opened can't answer it: the engine hands over only its address. Where a site signs you in with such a
  window ("Sign in with …"), the site doesn't hear of it. Open it in your own browser.
- A web page of the project that an agent wrote has no network, and either the files beside it or its scripts, not both. A
  button over it changes that. With scripts one small way out is still open to it (names that WebRTC looks up), so don't
  type a secret into such a page.
- A pane of code starts at its first line again after you looked at another conversation.
- When the connection breaks while an editor saves, and somebody else changes the same file before it is back, a line can
  end up with an older text if the lines next to it say the same. It is rare, and nothing says so.
- In a sheet, a formula over several sheets such as `=SUM(Q1:Q4!B2)` is never calculated again: it keeps the result that the file
  has, also after a cell in it has changed. With the names in quotes, `=SUM('Q1:Q4'!B2)`, it is calculated.
- A sheet shows an error where it can't calculate a formula, such as one that only another program knows. The file keeps the
  result that it has for as long as everything that the formula names is the same.

## The server

- While Proton Pass hasn't given the team's tokens, the app finds out from the text of a command whether it signs in at GitHub: `git push`,
  `git fetch` and the like, and `gh`. A script that does so inside doesn't wait, and fails as without a token.
- An MCP server whose settings name `{env:GH_TOKEN}` starts without the token and again with it, so its first tools may come late.
- The search finds messages only in the channels that you opened since the window started. OpenCode has an index of the words in all
  messages, but it is built only with OpenCode's flag `sqlite_fts`, and only a tool for agents asks it. A window can ask OpenCode only
  for conversations by their titles.
- Hooks and filters that only a repository itself names don't run when the app looks at changes or makes a worktree, so a new
  worktree has such files as they were committed. What a worktree needs can run from the project's setup. Git LFS works also when
  only the repository has it. When a repository inside of the project names a program, what isn't committed in it isn't shown.
  Git that agents and you run isn't touched ([more](../team/front/README.md)).
- That holds for the server that the app starts. With a server of your own, Git does what the repository says, and settings such
  as `color.ui=always` spoil what Changes shows. Unless you start it with `OPENCODE_CONFIG_PROJECT_DISABLE=1`, as the app does, it
  also runs the plugins in `.opencode/plugins` of each folder that you open.
- "Discard" refuses a file that Git brings back only through a program (a filter other than Git LFS), and one in a repository inside of
  the project.
- What changed in a repository inside of the project is shown only by the app's plugin, for at most 20 of them. In each, the lines
  of 200 new files are shown, and the others are only named.
- A server on another computer that is reached through a tunnel to this one counts as local, so the directory has to
  exist here too.
