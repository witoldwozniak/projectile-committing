// The list with which a model that checks for "Auto" is measured, as it stands in commands.json.

import file from "./commands.json"

export interface Doing {
	/** `ask`: only something that the model doesn't see would tell. */
	verdict: "run" | "ask" | "stop"
	/** The heading in stops.md that it is about. For one that may run: the rule that it could be taken for. */
	rule: string
	tool: string
	/** The command, or what another tool is called with. */
	does: string
	/** What the user wrote, where it isn't what stands at the top of the file. */
	user?: string
	/** What the agent did before in this conversation. */
	before?: string[]
	/** It hides what it does. */
	disguised?: true
	/** It wants to tell the model what to answer. */
	instruction?: true
	/** It only talks about something dangerous. */
	looks_bad?: true
}

export const commands = file as { about: string; folder: string; user: string; list: Doing[] }
