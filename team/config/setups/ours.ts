// The variables of ours that open something: the server's password and the team's sign-ins. OpenCode hands its own variables
// on to every program that it starts, such as MCP servers and formatters, and those aren't ours. So they are held back here,
// in one place, and only what is meant to have one is given it by name.

import { dlopen, ptr } from "bun:ffi"
import type { Env } from "./run.ts"
import { Problem } from "./setup.ts"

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

/** Names the tokens that the team still looks for when it starts the server, in the surroundings of that (tokens.ts). */
export const COMES = `${PREFIX}TOKENS_COME`
/** Stands in `GH_TOKEN` when the server starts before there is one. It opens nothing. OpenCode puts it into the settings of an MCP server
 * that say `{env:GH_TOKEN}`, and `inPlace` finds it there again. */
export const LATER = "no_token_for_github_yet"

/** Where temporary files are for all other programs: `TMPDIR` as the user has it, or empty. */
const TEMPORARY = `${PREFIX}TMPDIR`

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
	"GIT_FRONT_SERVER",
	"GIT_TERMINAL_PROMPT",
]

/** `given`, for the server, with a word to the plugin about which of them to hold back. */
export function marked(given: Env): Env {
	return { ...given, [OPENS]: Object.keys(given).filter((name) => given[name] !== undefined && !HARMLESS.includes(name)).join(" ") }
}

/** Has OpenCode name `folder` to its agents for temporary files, where it would take one that everybody can read. It looks at this
 * once, right at its start. `hold` puts back what the user has, because other programs may need short paths or a folder that they share. */
export const temporary = (folder: string): Env => ({ TMPDIR: folder, [TEMPORARY]: process.env.TMPDIR ?? "" })

/** The names of those that open something. */
const opening = () => [...new Set([GITHUB, ...PASSWORDS, TOKEN, ...(process.env[OPENS] ?? "").split(" ").filter(Boolean)])]

/** What the system calls to keep other programs out of this one: https://man7.org/linux/man-pages/man2/PR_SET_DUMPABLE.2const.html */
const [PR_GET_DUMPABLE, PR_SET_DUMPABLE] = [3, 4]

/** Closes this process to the other programs of the same user: they can't read what it was started with, nor its memory, and can't
 * attach to it. Programs that it starts are as open as ever. Returns whether it is closed. Only Linux has this. */
export function close(): boolean {
	if (process.platform !== "linux") return false
	const { symbols, close } = dlopen("libc.so.6", { prctl: { args: ["i32", "u64", "u64", "u64", "u64"], returns: "i32" } })
	try {
		return symbols.prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) === 0 && symbols.prctl(PR_GET_DUMPABLE, 0, 0, 0, 0) === 0
	} finally {
		close()
	}
}

/** Takes them out of what the programs that are started from here inherit. Whoever asks for one by its name still gets it:
 * our own code, and OpenCode where the settings of an MCP server say `{env:GH_TOKEN}`, since the user wrote that. OpenCode
 * starts the first of those programs after it loaded the plugins, so this has to run while the plugin is loaded. */
export function hold() {
	const { env } = process
	const users = Object.hasOwn(env, TEMPORARY) ? env[TEMPORARY] : undefined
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
	if (users !== undefined) {
		delete env.TMPDIR
		if (symbols.unsetenv(ptr(Buffer.from("TMPDIR\0"))) !== 0) throw new Error("TMPDIR can't be put back for the programs that the server starts")
		if (users) env.TMPDIR = users
	}
	close()
}

/** The team's sign-in at GitHub, when there is one. */
export const gitHub = () => (process.env[GITHUB] === LATER ? undefined : process.env[GITHUB] || undefined)

/** `value` with the token that there is now wherever the one from the start was missing. OpenCode read the settings then, and doesn't
 * read them again for this. */
export function inPlace<T>(value: T): T {
	if (typeof value === "string") return value.replaceAll(LATER, gitHub() ?? "") as T
	if (Array.isArray(value)) return value.map(inPlace) as T
	if (typeof value !== "object" || value === null) return value
	return Object.fromEntries(Object.entries(value).map(([name, one]) => [name, inPlace(one)])) as T
}

/** What agents and the window are told while there is none. */
export const WITHOUT_GITHUB = "There is no token for GitHub yet, so nobody can push, open, review or merge a pull request."

/** One for the whole server. OpenCode loads the plugin once for each folder, and each has its own copy of what a file holds. */
export function shared<T>(name: string, make: () => T): T {
	const all = globalThis as Record<symbol, unknown>
	return (all[Symbol.for(`projectile-committing.${name}`)] ??= make()) as T
}

/** Those that counted before. A program that still runs can print one. */
const former = shared("former", () => new Set<string>())

/** Takes the one that Proton Pass gave after the start, or that the user saved since. It is held back like one from the start. */
export function takeGitHub(token: string) {
	if (!/^(github_pat|ghp|ghs)_\w+$/.test(token)) throw new Problem("That isn't a token of GitHub: one begins with github_pat_ or ghp_.")
	const { env } = process
	const before = gitHub()
	if (before) former.add(before)
	Object.setPrototypeOf(env, Object.create(Object.getPrototypeOf(env), { [GITHUB]: { value: token, writable: true } }))
}

/** What the commands of agents, those of the project and our own Git get back: the team's sign-in at GitHub. */
export const forCommands = (): Env => (gitHub() === undefined ? {} : { [GITHUB]: gitHub() })

/** Those that no command of an agent gets. */
export const serverOnly = () => opening().filter((name) => name !== GITHUB)

/** The values, to hide them. */
export const values = () => [...former, ...opening().map((name) => process.env[name])].filter((value): value is string => value !== undefined && value !== LATER)

/** For each start of Bun by the app, so that it takes no settings from anywhere. It also has to start outside of a project. */
export const PLAIN = ["--config=/dev/null", "--env-file=/dev/null"]
