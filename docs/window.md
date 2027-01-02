# The window, in detail

What each area of the window does today. What the app is and how to install it is in the [README](../README.md), and what it should
become in the [plan](plan.md).

- **Home.** It opens on what needs you in any project (approvals and questions). Below that stands what went wrong: tasks and
  conversations that failed, and messages that weren't sent. Each stays until you open it or put it away with its "×", or
  until it goes on, however long that takes. With more than five, a red line says how many more there are and shows them. Then
  come up to five tasks that ended since you left, and how much works right now, which a click names. A group that has nothing
  isn't there, and "Nothing needs you." stands there only when nothing waits, nothing went wrong and no report asks for
  something. After an answer in a conversation, a line above its text box leads to what needs you next.
- **Requests that you don't answer.** A request says until when it waits, such as "Denied at 14:30 if you don't answer". After 30
  minutes, also with the window closed, it is denied and the agent goes on with the rest. What was denied then stands under
  "Needs you" and above the text box of its conversation, with "Allow" and "No", those of one agent together. "Allow" has the agent do exactly
  that once. Where it says so, the agent asks once more first. Questions of an agent and
  used-up limits wait for you without a limit. A long one has "Show all" in place of "Allow" until you have opened it.
- **While Proton Pass is locked,** the app opens all the same. A yellow line at the top of each page then says what can't be done until you
  unlock it, and "Try again" asks once more. It goes by itself. What you can live without, such as a token that was never set
  up, can be put away ([more](../team/README.md)).
- **The lists behind Home.** Everything else is one click away, on a line with its name: Tasks, What happened, Reports,
  Overview, Duels, Reminders and Bookmarks. A line has a count only for what asks for something or goes on, such as tasks that
  aren't started, reports that need something from you and reminders that are due. A list opens in Home's place. "Home" above it or Escape leads back, and
  so does the way back from a conversation to the list that was open there. The palette opens most of them too. The buttons
  of a row show under the pointer and with the keyboard. On the phone they are always there, those of a task behind "…".
  "What happened" has all that agents
  did, with a line where you left off, a search and a filter. "Reports" shows the first sentence of each project's newest
  report and all that it says needs you, and a click shows the rest. The overview says in a few sentences how each project stands. A model writes it from what the project's
  agents reported, with the model that those agents use, while you look at Home and there is something new, or only when you
  ask. It has no tools, so it can do nothing but write.
  While the [work tracker](../format/README.md) runs, tasks and reports are there too. "Start" gives a task to an agent, and
  "Ask for a report" has a project's coordinator write one. Both need the team's plugin for tasks, and the window says so
  when the server doesn't have it. A task that gives an agent more than the coordinator may give has to be started twice:
  the second time stands under "Needs you" beside what it gives. "Stop" ends the work on a task at once and removes
  nothing. For a day after a task was stopped, or after you saw that it failed, "Start again" gives it back to the same agent. "New task" adds one. A row
  shows more after a click on "Start…" or in its menu (the other mouse button, or "…"): where the agent works, with which
  permissions, and when the task is done. A task that the user hasn't seen like that yet shows it before it can be started.
- **Projects.** The strip on the left has home and an icon for each project. Drag an icon to move it, and onto another to
  put both into a folder. A dot marks a project with something new, and under the pointer its icon says what: what needs you,
  failed, wasn't sent, was stopped, works or has a new reply. A thread that is done is no news. A project is a folder the OpenCode server has a
  conversation in, or the one the window was started in, and `+` asks for another one. Its icon is the picture that it
  has in OpenCode, or an icon file in its folder, such as `icon.png` or `public/favicon.svg`, or its first letters.
- **Duels.** One task goes to several models at once, each in a worktree of its own. You compare what they did without knowing
  whose it is, and choose one, whose work goes on to review ([more](../crates/duel/README.md)).
- **Channels.** Beside the strip are the project's channels, below the word "Channels" with a `+` for a new one. The main
  channel stands on top. It is called "general" at first, and only the Coordinator answers there. In every other one
  OpenCode's own agent "build" answers until you pick another, and OpenCode names it after what it is about. A double click on
  a name, F2 or "Rename…" in the menu of the other mouse button changes it.
  "Start #general afresh" in that menu, or `/clear` there, begins the main channel again: the new one takes its name, and the
  old one goes to the archive with its threads, named after the day. While a thread is working or needs you, or the
  Coordinator does, a note says so instead and leads there. A project without a conversation with the Coordinator gets its
  main channel with the next new one. When the server has no agent with the role "coordinator", the first conversation is
  called "general" and nothing else differs.
  Below the channels are the threads that the main one started (OpenCode's subagents), each with what it is up to: first what needs you, then
  what failed, what is working, and what stopped. One that answered you says "new reply" until you read it. All that are done stand
  behind one line, such as "17 done". A click opens them in place and closes them again, and "Archive all finished" stands beside the
  line once there are two. The threads of another channel stand below that, with a line of their own. While the pointer is
  on the list, no row moves away under it, and a new thread stands below the line until the pointer leaves. A thread takes its work from the channel that started it. You can answer its
  requests there, and it has a text box only while its task waits for an answer from you.
- **The archive.** A thread that is done goes there by itself: when its pull request is merged, or the one that it reviewed, and
  without a pull request after an hour. One whose pull request waits stays among the done ones, however long that takes, and so does an
  attempt in a duel until you have chosen. Nobody tells the window that a pull request was closed without a merge, so that counts as
  waiting too, and "Archive all finished" clears those. A thread stays while it is working, failed, needs you, has a reply that you didn't read
  or is open, and for an hour after you wrote there. What stopped goes after a quiet day, and so does a channel, unless one of its threads stays. You can archive and
  restore each with a click, and undo that. Nothing is deleted, and what works again comes back by itself. The phone has the same
  list, and knows by itself what is open and read there.
- **Chat.** Messages stream in, and a message can be sent while the agent works. A button stops the agent, and so does
  Escape while the text box is empty. What you typed stays with its conversation while you look at another, and moves to a
  new one if the conversation is deleted. Older messages load while you scroll up.
  What you read stands at the left, in lines of about 75 letters at most, however wide the chat is. Code, changes and
  tables take more of the width when they need it.
- **Only the messages show:** what you wrote, and what the agent says to you, also between two steps. Its steps and thoughts, the
  files it changed, what programs and Workers tell it, and turns that end without words for you stay out of sight. A quiet line at the end
  says that it is working, and a click on it shows what it does. What needs you is always there: a request, a question and your
  answer to it, an error, a used-up limit, a task that failed, and one that waits for you, with the question of its Worker.
  "Show work" in the menu of a message opens the steps behind it in their place, and "Hide work" closes them. "Show all work" in the menu of a channel or thread shows everything there until the
  window closes, with one line for the work of each turn, and "Show the agents' work in every chat" in the settings does so
  everywhere. The search finds words in the work too, and opens the step they stand in.
- **A picture, PDF or text** in a message, attached by you or made by a tool, opens with a click, where links to files
  open. The arrow keys go to the message's other pictures. A file that nothing here can show says so under the pointer.
  A picture that waits in the text box opens over the window with a click too, before you send it.
- **With a message** you can react, reply in a thread, pass it on, bookmark it, correct or delete your own, and get
  reminded of it: in the bar under the pointer, with a right click, or with Enter on the message. "Rewind to here" goes back to it, with or without
  the files, and asks first when that would overwrite files that may hold changes of yours.
- **The display.** The column beside the chat. You and the agent open files, pages and more there while you talk, also side by side,
  and each conversation and thread has a display of its own. Markdown, web pages, tables, drawings and pictures show formatted,
  code shows at the lines the agent names, and a file that changes on disk changes on screen. You can close a pane, drag
  the dividers (a double-click centers one), switch to a file's source, and follow a link to another file of the project.
  While nothing is on it, it is closed and the chat has its room. A button in the heading opens it.
  Chat and display swap places with a button or a key. The list of conversations can be
  dragged wider and narrower at its edge. In a narrow window it folds behind a button, and a narrower one shows the chat or the display, with a button to switch.
- **Recent.** An empty display and "+" offer the files that were changed last, to open them again: documents, whiteboards, sheets,
  presentations, designs, 3D builds and tables of data. "All" has the others, with a search by name, folder and kind. What you
  made here and haven't kept yet is among them, what an agent showed, and what you wrote in. Of the project's other files only those
  count that are made for the display, such as a whiteboard, and not in a folder for tests: a README or a table of the code would
  bury the rest, and is in "Files". Below that are the threads that work or need you. What
  changes in both lists while you move the pointer there waits until it is gone or lies still, so nothing moves under a click. The phone doesn't have this list.
- **Comments on lines.** In a file and in the changes, a plus beside the line under the pointer begins a comment, and so do a click on
  the number of a line and a drag over several. You write it below these lines, and "Add to message" puts it into the text box. What
  you wrote stays there when you press Escape or go elsewhere, until you add it or click "Discard".
- **Files.** The tree stays as a column beside the file that you open from it, where there is room, and the arrow keys go on from the
  row that you clicked. You can drag its edge (a double-click brings the first width back) and fold it with the button in the row of
  tabs. The field above it finds files by their names: arrow down goes into what it found, and Escape shows all files again.
  The right mouse button renames a file or folder, makes new ones, copies the path and moves something to the trash, from where "Undo"
  restores it. Open tabs go along with a new name, and a file that isn't saved yet keeps its name until it is.
- **Open and discard a change.** Each file in Changes has "Open", and since the last commit also "Discard", which asks first. The
  file is as in the last commit then, and a new one is gone. What was there goes to the project's trash for a week, and "Undo" or
  "Temporary files" under "+" brings it back, unless somebody changed the file since.
- **A folder without Git.** Changes can't be shown there. The app says so, with a button that starts Git in that folder. It commits
  nothing, and without the click nothing happens. While an agent there waits for an answer from you, you answer first.
- **A repository inside of the project.** Git doesn't look into one. Changes says that it is a repository of its own and how many
  files changed in it, and "Show" puts them below it. They don't count in the numbers of the project.
- **Two chats at once.** A thread's card, and "+" on the display, open its chat there, beside the conversation that you are in.
  Both work at the same time: keys go where you clicked, and a request of the thread stands in its own chat, so you can go on
  writing in the other. A file from a thread that works in a folder of its own opens over the window, from that folder.
  A comment on a thread's changes goes into your message to the conversation that started it, with the thread's name, and a
  line under the thread says so.
- **Size.** Everything in the window is as large as the text on your desktop: by the text size of GNOME, and on KDE Plasma by the
  size of the general font, which counts from the next start of the window. You can also pick a size in the settings.
- **Set up.** What the app needs from this computer stands on a page of its own, with a button for what is missing. It opens by itself
  when the team can't start without it, and otherwise from the settings or the palette ([more](../crates/setup/README.md)).
- **Editors.** Documents, sheets, whiteboards, slides, tables of data, designs and 3D builds open on the display and can be
  changed there, by you and by an agent at the same time. Each is an ordinary file, and `+` on the display makes a new one.
- **Terminals.** A terminal runs a shell on this computer, drawn by the app itself. The other mouse button over it opens a
  menu with "Copy" (only when text is marked), "Paste" and "End it". A full-screen program that has taken the mouse, such as
  an editor, gets that button itself instead; the same three then stand in the menu of the terminal's tab (the other button on
  the tab), so there is always a way to them with the mouse. "Paste" asks first when what it holds could run on its own, and
  from a tab that is behind it brings the terminal to the front before pasting, so nothing runs where nobody sees it. A paste
  too large for the terminal is refused with a word, not dropped in silence.
- **Text box.** Markdown is formatted while you type, and sent as you typed it. `@` names threads and models, and `/` lists
  the app's commands with what each does. A key puts a draft aside for later, and the up arrow brings back earlier
  messages. What you wrote and didn't send is still there after the window was closed or crashed, and so is what you
  typed in a file that isn't saved. The microphone dictates through [Hex](https://anoma.ly/hex/), when that runs on this
  computer.
- **Voice.** Beside the microphone is a button that switches a conversation to voice: you talk, and the agent's answers are
  read out. A bar takes the text box's place, and while the microphone is on, a line over every other page says so. All of
  it runs on your computer. It needs [Hex](https://anoma.ly/hex/), PipeWire, and a voice, which the settings download when you
  ask for it, with its size and license shown before ([more](../crates/voice/README.md)). Approvals are read out and never
  given by voice.
- **Commands that still run.** When an agent leaves a command running in the background, such as a server, a line above the text box
  of its conversation says so: "Still running: bun run dev". "Show" opens the end of what it writes, and "Stop" ends it at once and
  tells the agent that you did. Several are one line that opens. It is there on the phone too.
- **Pointing.** Record the screen with Hex's Annotate while you speak and draw on it. A card above the text box then shows
  the words, the marked pictures, and the file and line of each mark where that is known. You decide whether it goes into
  the message, and nothing is sent before you send that.
- **Search and commands.** The command palette has the text box's commands too. The search finds
  channels and the messages of the conversations that you opened since the window started. Their keys are [below](#keys). F6 moves
  the keyboard between the areas of the window, and Alt+Up and Alt+Down go from channel to channel.
- **Settings and usage** have pages of their own, behind the buttons at the bottom of the strip of projects and in the
  palette. The usage page shows the limits of your subscriptions, and the tokens and cost by model, project and thread.
  What nobody tells is "unknown". The settings page also shows new versions of OpenCode, Claude Code and Codex, and new
  models. The app looks for them once a day, unless you switch that off, and installs nothing.
  The settings show one section at a time: General, Agents, Projects, Notifications, Voice and Versions. Their names stand
  in a list at the left, and the one that is open beside it, in one column: each setting on a line, with its name at the
  left and its control at the right. In a narrow window and on the phone the list comes first, a name opens its section in
  its place, and "Settings" above it leads back. The page opens on the section that was open last in this window. Lines
  that belong together form a group with room around it. An explanation stands only where a name doesn't say enough, or
  where it says what a choice costs. "Show explanations" beside the heading of a section shows the rest below each line,
  for a finger and the keyboard too, until it is switched off again. The rest also shows under the pointer, is read by a
  screen reader with the control, and stands below a line that the search found. The projects are a
  table with a line for each: its model for new channels, and whether it notifies. A sentence above it says which model
  "Same as all projects" is now. The pages "AI providers", "Usage",
  "Environment" and "Set up" open from lines under Agents.
  The search on the settings page finds a setting by its name, its explanation, its choices and by other words for it, such
  as "zoom" for "Size", and also what is on the pages that the settings lead to. It looks through all sections, whichever is
  open. Ctrl+F goes to it, Enter opens the section of what was found first and puts the keyboard at that line, and the heading
  above what was found opens its section too. The palette finds the same settings and opens the section at the line too.
  Each section and each line has a name that stays the same (`crates/projects/src/settings/page.rs`, `sections`): the
  sections are `general`, `agents`, `projects`, `notifications`, `voice` and `versions`, and a line is, for example, `size`
  or `go-on`.
- **Pages in columns.** Usage and the pages that the settings lead to have one column in a narrow window, two
  from about 1000 points and three from about 1600. A section stays whole, and you read down a column and then down the
  next one. Home with its lists and the settings always have one column.
- **Sharing a terminal.** An agent can't read the terminals on the display until you share one with "Share with the agent" above it.
  One click is enough, and nothing asks first. The agent of that conversation can then read what the terminal shows now, all that
  you can scroll back to, and what comes until you stop. That can include passwords and keys. What it reads goes to its AI
  provider and stays in the conversation. It can't type there. The line above the terminal says that it is shared until you press
  "Stop sharing" in the same place, close its tab or the window, or its program ends. A double click counts as one click, and one
  right after the button came or moved doesn't count. When sharing or stopping fails, the app says so. After
  a restart it is private again.
- **Notes.** While the program that [delivers to agents](../crates/delivery/README.md) runs, small notes in the window say
  what happened elsewhere, instead of the system's notifications. One that asks something has the answers as buttons, and
  waits on Home too until it is answered. When nothing is heard of that program for ten seconds, the window says that
  reactions, replies and the like reach no agent.
- **Agent, model and effort** are picked in the text box, also in the middle of a conversation, and the list keeps your
  favorite models. A new choice goes to the server with the next message. While you chose no model, the button names the
  one that answers, with "(default)" behind it: the agent's own, otherwise the one that answered last in the conversation,
  otherwise OpenCode's default. It says "Model" only until that is known.
- **Approvals and questions** take the text box's place until they're answered. The requests of threads also show up in
  the conversation that started them.
- **When something fails,** the window says so. If the server goes away, it reconnects by itself, and a message that
  wasn't sent comes back into the text box, or into a list above it while you write something else.

## Keys

They are those of VS Code where it has one for the same. The app has them in one list (`crates/host/src/keys.rs`).

| Key | What it does |
|---|---|
| `Ctrl+Shift+G` | Opens the changes |
| `Ctrl+Shift+E` | Opens the files |
| `Ctrl+Shift+B` | Opens a web page: type its address |
| ``Ctrl+` `` | Shows the terminal that you used last, or starts the first. Again, it leads back to where you were |
| ``Ctrl+Shift+` `` | Starts a new terminal |
| `Ctrl+Shift+T` | Opens the tab again that you closed last |
| `Ctrl+Shift+P`, `Ctrl+K`, `F1` | Opens the command palette |
| `Ctrl+P`, `Ctrl+F` | Searches |
| `Ctrl+B` | Hides the list of channels, or shows it again |
| `Alt+Left`, `Alt+Right` | Leads back to where you were, or forward again, as the mouse's buttons for that do. With text in the text box, moves by words there |
| `Ctrl+W` | Closes the tab in front on the display while that is on screen, and never the window |
| `Ctrl+\` | Swaps the chat and the display |
| `Ctrl+,` | Opens the settings |
| `Ctrl+Shift+D` | In the text box: dictates |
| `Ctrl+Shift+M` | In the text box: provider and model |
| `Ctrl+Shift+L` | In the text box: effort |
| `Ctrl+Shift+A` | In the text box: what the agent may do without asking |
| `Ctrl+S` | In the text box: puts the message aside |

The first seven rows, but for `Ctrl+K` and `F1`, also work in a terminal and on a web page. The other keys go to the program or the
page that has the keyboard, and to a text or an editor in which they mean something, such as `Ctrl+B` for bold in a
document. The key of the terminal is the one left of 1, whatever is printed on it.
