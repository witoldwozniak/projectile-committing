// The variables of ours that open something: the server's password and the team's sign-ins. OpenCode hands its own variables
// on to every program that it starts, such as MCP servers and formatters, and those aren't ours. So they are held back here,
// in one place, and only what is meant to have one is given it by name.

import { dlopen, ptr } from "bun:ffi"
import type { Env } from "./run.ts"

/** Whatever begins with this is ours. */
const PREFIX = "PROJECTILE_COMMITTING_"
/** Names those that team/start.ts gave the server and that aren't on the list of harmless ones. */
const OPENS = `${PREFIX}OPENS`
/** The team's sign-in at GitHub. The commands of agents and of the project work with it. */
const GITHUB = "GH_TOKEN"
/** The server's password. */
const PASSWORDS = ["OPENCODE_SERVER_PASSWORD", "OPENCODE_PASSWORD"]
/** Holds the token that `pass-cli agent create` prints, in the surroundings of the server. No command of an agent gets it. */
export const TOKEN = `${PREFIX}PASS_TOKEN`

/** What team/start.ts gives the server and any program may see, because it opens nothing. Whatever isn't here is held back. */
const HARMLESS = [
	"OPENCODE_CONFIG_DIR",
	"OPENCODE_CONFIG_PROJECT_DISABLE",
	"OPENCODE_DISABLE_FREE_MODELS",
	"XDG_DATA_HOME",
	"XDG_STATE_HOME",
	"GH_CONFIG_DIR",
	"GH_PROMPT_DISABLED",
	"GIT_CONFIG_GLOBAL",
	"GIT_TERMINAL_PROMPT",
]

/** `given`, for the server, with a word to the plugin about which of them to hold back. */
export function marked(given: Env): Env {
	return { ...given, [OPENS]: Object.keys(given).filter((name) => given[name] !== undefined && !HARMLESS.includes(name)).join(" ") }
}

/** The names of those that open something. */
const opening = () => [...new Set([GITHUB, ...PASSWORDS, TOKEN, ...(process.env[OPENS] ?? "").split(" ").filter(Boolean)])]

/** Takes them out of what the programs that are started from here inherit. Whoever asks for one by its name still gets it:
 * our own code, and OpenCode where the settings of an MCP server say `{env:GH_TOKEN}`, since the user wrote that. OpenCode
 * starts the first of those programs after it loaded the plugins, so this has to run while the plugin is loaded. */
export function hold() {
	const { env } = process
	const names = [...opening(), ...Object.keys(env).filter((name) => name.startsWith(PREFIX))]
	const held: PropertyDescriptorMap = {}
	for (const name of names) {
		// A plugin can be loaded more than once.
		if (!Object.hasOwn(env, name)) continue
		held[name] = { value: env[name], writable: true }
		delete env[name]
	}
	// Copies of an object, and so the variables of a program, have only what is its own, and not what it has from here.
	if (Object.keys(held).length === 0) return
	Object.setPrototypeOf(env, Object.create(Object.getPrototypeOf(env), held))
	// The system's own list stays as it was. OpenCode's terminals, and programs that are started without any variables named,
	// would take it from there.
	const { symbols, close } = dlopen("libc.so.6", { unsetenv: { args: ["ptr"], returns: "i32" } })
	for (const name of Object.keys(held)) if (symbols.unsetenv(ptr(Buffer.from(`${name}\0`))) !== 0) throw new Error(`${name} can't be held back from the programs that the server starts`)
	close()
}

/** What the commands of agents, those of the project and our own Git get back: the team's sign-in at GitHub. */
export const forCommands = (): Env => (process.env[GITHUB] === undefined ? {} : { [GITHUB]: process.env[GITHUB] })

/** Those that no command of an agent gets. */
export const serverOnly = () => opening().filter((name) => name !== GITHUB)

/** The values, to hide them. */
export const values = () => opening().map((name) => process.env[name]).filter((value) => value !== undefined)
