// Installs Projectile Committing as an app of its own: the window, the team and an entry in the app menu. It's a copy, so
// work in this folder doesn't change the installed app until this runs again.

import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { homedir, tmpdir } from "node:os"
import { join } from "node:path"
import { launcher, menuEntry } from "./desktop/files.ts"
import { HOME, moveOldHome } from "./home.ts"
import { BLOOD, blood, computer, installer, INSTALLER, missing } from "./needs.ts"
import { Problem } from "./problem.ts"

/** The window calls itself this (`APP_ID` in ../crates/app/src/main.rs), and the desktop finds its icon by it. */
const ID = "dev.witoldwozniak.projectile-committing"
const OLD_ID = "dev.witoldwozniak.command-center"

const data = process.env.XDG_DATA_HOME || join(homedir(), ".local/share")
const app = join(HOME, "app")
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

/** Asks whether Blood's own installer may run, and runs it. */
async function getBlood() {
	console.log(`${noBlood} Its own installer can put it in ~/.blood: ${INSTALLER}`)
	// Without a terminal nobody can say yes.
	if (!process.stdin.isTTY || !confirm("Run it now?")) {
		console.error(`Nothing was installed. tracker/README.md says how to install Blood yourself.`)
		process.exit(1)
	}
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-"))
	try {
		run(await installer(computer, folder), folder)
	} finally {
		rmSync(folder, { recursive: true })
	}
	const found = blood(computer)
	if (found) return found
	console.error(`Blood's installer ended well, but Blood ${BLOOD} isn't there. Nothing else was installed.`)
	process.exit(1)
}

const lacks = missing(computer)
const noBlood = `Blood ${BLOOD}, which builds the tracker, isn't installed.`
if (lacks) {
	console.error(`${blood(computer) ? "" : `${noBlood} This command offers to install it once the rest is there.\n\n`}${lacks}\n\nNothing was installed.`)
	process.exit(1)
}
const builder = blood(computer) ?? (await getBlood())
try {
	await moveOldHome()
} catch (problem) {
	if (!(problem instanceof Problem)) throw problem
	console.error(problem.message)
	process.exit(1)
}
rmSync(fresh, { recursive: true, force: true })
const team = join(fresh, "team")
mkdirSync(team, { recursive: true, mode: 0o700 })

for (const program of ["app", "delivery"]) run(["cargo", "install", "--path", `../crates/${program}`, "--locked", "--root", fresh], import.meta.dir)
for (const part of ["start.ts", "control.ts", "home.ts", "problem.ts", "repository.ts", "config", "package.json", "bun.lock"]) cpSync(join(import.meta.dir, part), join(team, part), { recursive: true })
// `config/opencode.json` names it by its place in the repository.
const plugin = "crates/delivery/plugin"
cpSync(join(import.meta.dir, "..", plugin), join(fresh, plugin), { recursive: true })
const tracker = join(import.meta.dir, "../tracker")
run([builder, "pkg", "fetch"], tracker)
run([builder, "build", "tracker.main", "-o", join(fresh, "bin/projectile-committing-tracker")], tracker)
run([process.execPath, "install", "--frozen-lockfile", "--production"], team)
const program = join(app, "projectile-committing")
writeFileSync(join(fresh, "projectile-committing"), launcher(app, process.execPath))
chmodSync(join(fresh, "projectile-committing"), 0o755)

rmSync(old, { recursive: true, force: true })
if (existsSync(app)) renameSync(app, old)
renameSync(fresh, app)
rmSync(old, { recursive: true, force: true })

const icons = join(data, "icons/hicolor/scalable/apps")
const applications = join(data, "applications")
for (const folder of [icons, applications]) mkdirSync(folder, { recursive: true })
cpSync(join(import.meta.dir, "desktop/icon.svg"), join(icons, `${ID}.svg`))
writeFileSync(join(applications, `${ID}.desktop`), menuEntry(ID, program))
// The entry and the icon from before the program got its name.
for (const old of [join(applications, `${OLD_ID}.desktop`), join(icons, `${OLD_ID}.svg`)]) rmSync(old, { force: true })
console.log("Projectile Committing is in the app menu. If the team runs, stop it and open it again to get this version.")
