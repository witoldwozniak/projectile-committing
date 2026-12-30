// The small programs that the plugin puts in front of others on the `PATH`: one for each tool that agents may not use at
// all, and one that gives `pass-cli` the agents' own sign-in, whatever the command did to its variables. They also reach what the
// judge can't see, such as a script that starts the tool by its name.

import { join } from "node:path"
import { HARMLESS, INSTEAD, INSTEAD_PHONE, PHONE } from "./itself.ts"
import { own } from "./secrets.ts"
import { quoted, type Shells } from "./shells.ts"

/** A folder for the front of `PATH`, with a program in place of each of these tools that only says no. `pass-cli` is there too. `opencode` and the
 * program that pairs phones are always among them. `opencode` lets through what itself.ts calls harmless. `path` is where the programs are. */
export function refusing(shells: Shells, tools: string[], path: string) {
	const real = Bun.which("opencode", { PATH: path })
	const phone = Bun.which(PHONE, { PATH: path })
	const pass = Bun.which("pass-cli", { PATH: path })
	const set = `never-${Bun.hash([real, phone, pass, ...tools].join("\n")).toString(36)}`
	const passes = real && `case "$*" in ${HARMLESS.map((words) => `"${words}"`).join("|")}) exec ${quoted(real)} "$@";; esac\n`
	shells.script(set, "opencode", `${passes ?? ""}echo ${quoted(INSTEAD)} >&2\nexit 126`)
	shells.script(set, PHONE, `${phone ? `[ "$*" = --help ] && exec ${quoted(phone)} --help\n` : ""}echo ${quoted(INSTEAD_PHONE)} >&2\nexit 126`)
	if (pass && !tools.includes("pass-cli")) shells.script(set, "pass-cli", `unset PROTON_PASS_PERSONAL_ACCESS_TOKEN\nexport PROTON_PASS_SESSION_DIR=${quoted(own().PROTON_PASS_SESSION_DIR!)}\nexec ${quoted(pass)} "$@"`)
	for (const tool of tools) shells.script(set, tool, `echo ${quoted(`${tool}: agents may not use this in this project. The user decides that on the page of the project's setup.`)} >&2\nexit 126`)
	return join(shells.folder, set)
}

/** The path of a shell that runs nothing and says why. */
export const stopping = (shells: Shells, shell: string, says: string) => shells.script(`says-${Bun.hash(says).toString(36)}`, shell.replace(/^.*\//, ""), `echo ${quoted(says)} >&2\nexit 1`)
