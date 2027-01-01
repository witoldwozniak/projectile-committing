# The words of the app

Every text that a person reads in the app uses these words, each with this one meaning. Read this before you write a text,
and add a word here before you use a new one.

## Words with one meaning

| Word | What it means | Not |
|---|---|---|
| **project** | A folder that agents work in, with its channels and tasks | workspace, repository |
| **channel** | A conversation that you lead: #general, and every other one that you start | chat, room |
| **thread** | A Worker's conversation. It stands below its channel and gets its work from there | channel, session |
| **conversation** | A channel or a thread, where a sentence means both | session |
| **replies** | What stands below one message: "Reply", "3 replies" | thread |
| **agent** | Whoever does the work in a conversation: the Coordinator or a Worker | bot, assistant, "somebody" |
| **Coordinator** | The agent of a channel that plans, starts Workers and reports to you | lead |
| **Worker** | An agent that does one task, in a thread | subagent |
| **task** | One piece of work with a goal, and with what has to be true when it is done | ticket |
| **request** | What an agent has to ask you before it may do it | approval |
| **Allow** and **Reject** | The two answers to a request | Approve, Deny |
| **permissions** | What an agent may do without a request: "Ask first", "Accept edits", "Auto", "Full access" | rights, mode |
| **needs you** | Only you can say how it continues: a request, a question, a choice | waits for you |
| **working** | An agent is at it right now | works, running, busy |
| **work** | What an agent does on the way to its words: steps, thoughts, changed files. "Show work", "Hide work" | details, activity, tool calls |
| **not started** | Nobody has begun it | next |
| **queued** | It is sent once the agent is done with what it does now | pending |
| **stopped** | It ended before it was finished, and can continue | stands still, broke off |
| **failed** | It was tried, and an error ended it | |
| **finished** | It is done | is through |
| **archive** and **restore** | Out of the list, with everything kept, and back again | put away, bring back |
| **delete** | Gone for good | take away |
| **trash** | Where files are for a week after you or the app threw them away. "Undo" or "Temporary files" restores them until then | bin |
| **discard** | The file is as in the last commit again, and what you had is in the trash | revert, take back |
| **undo** | Makes what was done undone | take back |
| **limit** and **reset** | How much a provider lets you use, and when it begins at zero again | quota, renew |
| **AI provider** | A service whose models the agents use, and the page where you connect it. "Provider" for a single one | account, model provider |
| **Environment** | The page with what agents find when they work in a project: tools, secrets, variables, commands and rules | setup. An environment variable is a "variable" |
| **display** | The part of the window beside the chat, with files, pages and terminals | canvas, side panel |
| **Duel** | One task for several models, of which you choose the best attempt. It says "one task for several models" where somebody meets it first | |
| **separate copy** | The project's files a second time, so that two agents don't get in each other's way. "(Git worktree)" may stand behind it | worktree alone |
| **context** | What the agent has in mind of a conversation. When it is full, older messages are summed up | tokens |

## How a text is written

- It says what the person can do now, and what happens then. Not what the app does inside.
- A state is one or two words: "working", "needs you". A button says what it does: "Send now", not "OK".
- An error says what was lost or doesn't work, then what to do. Programs, logs and paths stand behind "More".
- It uses the words above also when another one would be shorter.

## Words that nobody sees

They name how the app is made, which nobody has to know to use it. They stand at most behind "More" or "Details". The test
`no_scene_shows_a_word_of_the_insides` in the gallery reads this table and looks for them, also in the plural, in every scene.
What it lets through stands beside it in `crates/gallery/src/words.rs`.

| Never visible | Say instead |
|---|---|
| tracker | what is lost or missing: "Your changes to tasks couldn't be saved." |
| plugin | what doesn't work |
| server | "the app", or what doesn't work. An agent's own web server is a server |
| OpenCode | "the app". "OpenCode's default" may stand for the model, and one of the AI providers has this name |
| harness | "the app" |
| next turn | "the next answer" |
| token | "context". On Usage, tokens are what is counted, and GitHub calls the key that you make there a token |
| worktree | "separate copy", with "(Git worktree)" behind it |
