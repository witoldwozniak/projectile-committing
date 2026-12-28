// Installs the command center as an app of its own: the window, the team and an entry in the app menu. It's a copy, so
// work in this folder doesn't change the installed app until this runs again.

import { chmodSync, cpSync, existsSync, mkdirSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"
import { launcher, menuEntry } from "./desktop/files.ts"

/** The window calls itself this (`APP_ID` in ../src/main.rs), and the desktop finds its icon by it. */
const ID = "dev.witoldwozniak.command-center"

const data = process.env.XDG_DATA_HOME || join(homedir(), ".local/share")
const app = join(homedir(), ".local/share/command-center-team/app")
/** Filled first and then put in place, so that a failure halfway leaves the installed app as it was. */
const fresh = `${app}.new`
const old = `${app}.old`

function run(command: string[], cwd: string) {
	const { exitCode } = Bun.spawnSync(command, { cwd, stdio: ["ignore", "inherit", "inherit"] })
	if (exitCode !== 0) {
		console.error(`\`${command.join(" ")}\` failed. Nothing was installed.`)
		process.exit(1)
	}
}

rmSync(fresh, { recursive: true, force: true })
const team = join(fresh, "team")
mkdirSync(team, { recursive: true, mode: 0o700 })

run(["cargo", "install", "--path", "..", "--locked", "--root", fresh], import.meta.dir)
for (const part of ["start.ts", "control.ts", "problem.ts", "repository.ts", "config", "package.json", "bun.lock"]) cpSync(join(import.meta.dir, part), join(team, part), { recursive: true })
run([process.execPath, "install", "--frozen-lockfile", "--production"], team)
const program = join(app, "command-center")
writeFileSync(join(fresh, "command-center"), launcher(app, process.execPath))
chmodSync(join(fresh, "command-center"), 0o755)

rmSync(old, { recursive: true, force: true })
if (existsSync(app)) renameSync(app, old)
renameSync(fresh, app)
rmSync(old, { recursive: true, force: true })

const icons = join(data, "icons/hicolor/scalable/apps")
const applications = join(data, "applications")
for (const folder of [icons, applications]) mkdirSync(folder, { recursive: true })
cpSync(join(import.meta.dir, "desktop/icon.svg"), join(icons, `${ID}.svg`))
writeFileSync(join(applications, `${ID}.desktop`), menuEntry(ID, program))
console.log("Command center is in the app menu. If the team runs, stop it and open it again to get this version.")
