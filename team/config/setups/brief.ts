// What an agent is told at the start of a thread: which tools there are and how far it may go with each, which variables
// its commands have, and the project's own commands. No value of a secret is in it.

import type { ProjectCommand } from "./commands.ts"
import type { Envrc } from "./direnv.ts"
import { KNOWN, type Reach } from "./judge.ts"
import { WITHOUT_GITHUB } from "./ours.ts"
import type { Setup } from "./setup.ts"
import type { Tool } from "./tools.ts"
import type { Holding } from "./tracker.ts"

export interface About {
	setup: Setup
	reaches: Map<string, Reach>
	tools: Tool[]
	envrc: Envrc
	commands: ProjectCommand[]
	/** Whether the team has a sign-in at GitHub. */
	github: boolean
}

/** As many of the project's commands are listed. The rest would only fill the conversation. */
const LISTED = 60

export function brief({ setup, reaches, tools, envrc, commands, github }: About): string {
	const parts: string[] = []
	const itself = "- `opencode`: you may not use this program, except for `--version` and `--help`. It would act as the user. The same goes for `projectile-committing-phone`, but for its `--help`."
	const lines = tools.flatMap(({ name, installed }) => {
		const reach = reaches.get(name)!
		const about = KNOWN.find((tool) => tool.name === name)
		if (reach === "never") return [`- \`${name}\`: you may not use it in this project.`]
		// What isn't there and nobody set needs no line.
		if (!installed) return name in setup.tools ? [`- \`${name}\`: not installed. If you need it, tell the user.`] : []
		const state = [installed.signed_in === false && "signed out, so tell the user before you begin work that needs it", installed.old && "too old for some of what is described here"].filter(Boolean)
		return [`- \`${name}\`: ${HOW[reach]}${reach === "look_only" ? `: ${looksOf(name)}` : ""}.${reach === "freely" && about?.always_says ? ` ${about.always_says} still needs the user's approval.` : ""}${state.length > 0 ? ` It is ${state.join(", and ")}.` : ""}`]
	})
	parts.push(`Command-line tools, and how far you may go with each. A command that needs the user's approval waits for it.\n${[...lines, itself].join("\n")}`)
	if (!github) parts.push(`${WITHOUT_GITHUB} Work and commit as usual. Say once what waits for it, and don't try \`git push\`, \`gh\`, \`review_pull\` or \`merge_pull\` before the user says that it is there. This text changes then.`)
	const secrets = Object.keys(setup.secrets)
	const variables = [...new Set([...Object.keys(setup.variables), ...(envrc.state === "loaded" ? Object.keys(envrc.variables).filter((name) => !name.startsWith("DIRENV_") && name !== "PATH") : [])])].filter((name) => !secrets.includes(name))
	if (variables.length > 0) parts.push(`Your commands have these variables: ${variables.map((name) => `\`${name}\``).join(", ")}.`)
	if (secrets.length > 0) parts.push(`These variables hold secrets: ${secrets.map((name) => `\`${name}\``).join(", ")}. Use them by name. Never print one, write one to a file or put one into a message. An automation gets none of them: the variables aren't set there, because its output can't be kept clean of them.`)
	if (envrc.state === "blocked") parts.push(`The user hasn't allowed ${envrc.file}, so its variables are missing. Only the user decides that: don't run \`direnv allow\`, tell them if you need it.`)
	if (envrc.state === "missing") parts.push(`${envrc.file} isn't loaded, because \`direnv\` isn't installed.`)
	if (commands.length > 0) {
		const listed = [...commands].sort((a, b) => Number(b.from === "setup") - Number(a.from === "setup")).slice(0, LISTED).map(({ about, run }) => `- \`${run.replace(/ "\$@"$/, "")}\`: ${about}`)
		const more = commands.length > LISTED ? `\n- And ${commands.length - LISTED} more, which \`just --list\` shows.` : ""
		parts.push(`This project's own commands. Use them instead of guessing how things are done here:\n${listed.join("\n")}${more}`)
	}
	if (parts.length > 0) parts.unshift("What you have to work with in this project. The user set it, and only the user changes it.")
	return parts.join("\n\n")
}

const HOW: Record<Reach, string> = { freely: "free to use", look_only: "free to look with, and the rest needs the user's approval. These only look", always_ask: "every use needs the user's approval", never: "" }

function looksOf(name: string) {
	const looks = KNOWN.find((tool) => tool.name === name)?.looks ?? []
	return looks.length === 0 ? "nothing is known" : looks.map((look) => (typeof look === "string" ? look : look.words)).filter((words) => !words.startsWith("-")).join(", ") || "its options that list and show"
}

export function rules(holding: Holding[]): string {
	return holding.length === 0 ? "" : `The user's rules, made out of earlier corrections. Keep to them. In front of each is its id.\n${holding.map(({ id, text }) => `- [${id}] ${text.replaceAll("\n", "\n  ")}`).join("\n")}`
}
