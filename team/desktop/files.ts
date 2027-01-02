// The two files that make the app menu start the team, and what the team's start needs beside them.

import { dirname, join } from "node:path"
import { REPOSITORY } from "../repository.ts"
import { places } from "../versions.ts"

/** What `start.ts` consists of. The installed app has a copy of each, and doesn't start when one is missing. */
export const START = [
	"start.ts",
	"apart.ts",
	"control.ts",
	"front/front.ts",
	"front/git",
	"left.ts",
	"terminals.ts",
	"home.ts",
	"password.ts",
	"problem.ts",
	"room.ts",
	"starting.ts",
	"tokens.ts",
	"repository.ts",
	"rules.ts",
	"needs.ts",
	"versions.ts",
	"setup/accounts.ts",
	"setup/agents.ts",
	"setup/builds.ts",
	"setup/claude.ts",
	"setup/git.ts",
	"setup/pass.ts",
	"setup/programs.ts",
	"setup/proton.ts",
	"setup/rows.ts",
	"setup/run.ts",
	"update/build.ts",
	"update/github.ts",
	"update/power.ts",
	"update/run.ts",
	"update/source.ts",
	"update/tools.ts",
]

/** The program behind the menu entry. It finds the window that was installed with it before any other. Last it looks where
 * programs go that belong to the user alone, such as `pass-cli`: not every desktop does. */
export function launcher(app: string, bun: string) {
	const home = dirname(app)
	const versions = join(places(home).old, "team/versions.ts")
	return `#!/bin/sh
# Written by team/install.ts.
PATH=${shell(`${app}/bin`)}:"$PATH":"$HOME/.local/bin"
export PATH
if [ ! -x ${shell(bun)} ]; then
	exec projectile-committing --problem ${shell(`Bun isn't at ${bun} anymore. To repair the app, clone https://github.com/${REPOSITORY} and run \`bun install\` and \`bun run install-app\` in its \`team\` folder.`)}
fi
# Bun reads settings in the folder where it starts, and those of the user's home aren't meant for this.
cd /
# The first start of this version wasn't finished, and nobody watches it. The version before knows what to do (versions.ts).
if [ -z "$PROJECTILE_COMMITTING_FIRST_START" ] && [ -e ${shell(places(home).first)} ] && [ -e ${shell(versions)} ]; then
	exec ${shell(bun)} ${shell(versions)} "$@"
fi
exec ${shell(bun)} ${shell(`${app}/team/start.ts`)} --desktop "$@"
`
}

/** A desktop entry: https://specifications.freedesktop.org/desktop-entry-spec/latest/ */
export function menuEntry(id: string, program: string) {
	const command = exec(program)
	return `[Desktop Entry]
Type=Application
Name=Projectile Committing
Comment=Work with a team of agents
Exec=${command}
Icon=${id}
Terminal=false
Categories=Development;
StartupNotify=true
StartupWMClass=${id}
Actions=new;stop;

[Desktop Action new]
Name=New conversation
Exec=${command} --new

[Desktop Action stop]
Name=Stop the team
Exec=${command} stop
`
}

/** `text` as one word for a shell. */
function shell(text: string) {
	return `'${text.replaceAll("'", `'\\''`)}'`
}

/** `path` as the program of an `Exec` line. The entry's own escapes come on top of those of the quotes. */
function exec(path: string) {
	return `"${path.replace(/["`$\\]/g, "\\$&").replaceAll("\\", "\\\\").replaceAll("%", "%%")}"`
}
