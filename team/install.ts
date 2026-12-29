// Installs Projectile Committing as an app of its own: the window, the team and an entry in the app menu. It's a copy, so
// work in this folder doesn't change the installed app until this runs again.

import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { homedir, tmpdir } from "node:os"
import { join } from "node:path"
import { launcher, menuEntry } from "./desktop/files.ts"
import { HOME, moveOldHome } from "./home.ts"
import { BLOOD, blood, computer, installer, INSTALLER, missing, noDownload, plan } from "./needs.ts"
import { Problem } from "./problem.ts"

/** The window calls itself this (`APP_ID` in ../crates/app/src/main.rs), and the desktop finds its icon by it. */
const ID = "dev.witoldwozniak.projectile-committing"
const OLD_ID = "dev.witoldwozniak.command-center"

const data = process.env.XDG_DATA_HOME || join(homedir(), ".local/share")
const app = join(HOME, "app")
/** Filled first and then put in place, so that a failure halfway leaves the installed app as it was. */
const fresh = `${app}.new`
const old = `${app}.old`
/** The program for the phone and its page (`crates/phone-server`). Whoever has them keeps them with an update. */
const phone = process.argv.includes("--phone") || existsSync(join(app, "bin/projectile-committing-phone"))
const unknown = process.argv.slice(2).filter((word) => word !== "--phone")
if (unknown.length > 0) {
	console.error(`${unknown.join(" ")} isn't understood. The only option is --phone, which installs what a phone needs too.`)
	process.exit(1)
}

/** How much of a program's output is looked through when it fails. */
const LAST = 20_000

/** Runs it, shows what it writes, and ends everything when it fails. */
async function run(command: string[], cwd: string, before = "") {
	// Cargo shows how far it is only in a terminal, so it is told that there is one behind this program.
	const { isTTY, columns } = process.stderr
	const progress = isTTY ? { CARGO_TERM_COLOR: "always", CARGO_TERM_PROGRESS_WHEN: "always", CARGO_TERM_PROGRESS_WIDTH: String(columns || 80) } : {}
	const child = Bun.spawn(command, { cwd, env: { ...process.env, ...progress }, stdio: ["ignore", "inherit", "pipe"] })
	const decoder = new TextDecoder()
	let last = ""
	for await (const part of child.stderr) {
		process.stderr.write(part)
		last = (last + decoder.decode(part, { stream: true })).slice(-LAST)
	}
	if ((await child.exited) === 0) return
	const why = noDownload(last) ?? `\`${command.join(" ")}\` failed. What it says is above.`
	console.error(`\n${why}\n${before || unchanged()}`)
	process.exit(1)
}

const unchanged = () => (existsSync(app) ? "The app that was installed before is still there, unchanged." : "The app isn't installed.")

/** Says what comes, because some of it takes long. */
const step = (number: number, what: string) => console.log(`\n== Step ${number} of ${phone ? 4 : 3}: ${what}`)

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
		const command = await installer(computer, folder).catch((problem: Error) => {
			console.error(`Blood's installer didn't come: ${problem.message}\nNothing was installed. Without a connection, try again later.`)
			process.exit(1)
		})
		await run(command, folder, "Nothing was installed.")
	} finally {
		rmSync(folder, { recursive: true })
	}
	const found = blood(computer)
	if (found) {
		console.log("The app finds Blood there by itself, so you don't have to change your PATH for it.")
		return found
	}
	console.error(`Blood's installer ended well, but Blood ${BLOOD} isn't there. Nothing else was installed.`)
	process.exit(1)
}

const lacks = missing(computer)
const noBlood = `Blood ${BLOOD}, which builds the tracker, isn't installed.`
if (lacks) {
	console.error(`${blood(computer) ? "" : `${noBlood} This command offers to install it once the rest is there.\n\n`}${lacks}\n\nNothing was installed.`)
	process.exit(1)
}
const repository = join(import.meta.dir, "..")
const built = join(repository, "target")
const { said, tooLittle } = plan(computer, built, phone)
console.log(said)
if (tooLittle) {
	console.error(`${tooLittle} Nothing was installed.`)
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
// An installation that was cut off between the last two steps left the app under the other name.
if (!existsSync(app) && existsSync(old)) renameSync(old, app)
// From here on nobody is asked anything. A stop comes between two steps, so never while the app changes its place.
const stop = () => {
	console.error(`\nStopped. ${unchanged()} The next start goes on from here.`)
	process.exit(130)
}
process.on("SIGINT", stop)
rmSync(fresh, { recursive: true, force: true })
const team = join(fresh, "team")
mkdirSync(team, { recursive: true, mode: 0o700 })

// One build for all, because they share most of what is built. `cargo install` would build that each time, and warn of things
// that nobody can do anything about here.
step(1, "the window, the program that delivers to agents and the one for voice. The first time this takes 10 to 20 minutes, and nothing may move for a minute or two.")
await run(["cargo", "build", "--release", "--locked", "--target-dir", built, "--package", "projectile-committing", "--package", "delivery", "--package", "voice", ...(phone ? ["--package", "phone-server"] : [])], repository)
mkdirSync(join(fresh, "bin"))
for (const program of ["projectile-committing", "projectile-committing-delivery", "projectile-committing-voice", ...(phone ? ["projectile-committing-phone"] : [])]) cpSync(join(built, "release", program), join(fresh, "bin", program))
for (const part of ["start.ts", "control.ts", "home.ts", "problem.ts", "repository.ts", "config", "package.json", "bun.lock"]) cpSync(join(import.meta.dir, part), join(team, part), { recursive: true })
// `config/opencode.json` names it by its place in the repository.
const plugin = "crates/delivery/plugin"
cpSync(join(import.meta.dir, "..", plugin), join(fresh, plugin), { recursive: true })
step(2, "the work tracker. This takes a minute, without a word.")
const tracker = join(import.meta.dir, "../tracker")
await run([builder, "pkg", "fetch"], tracker)
await run([builder, "build", "tracker.main", "-o", join(fresh, "bin/projectile-committing-tracker")], tracker)
step(3, "OpenCode, which runs the agents.")
await run([process.execPath, "install", "--frozen-lockfile", "--production"], team)
if (phone) {
	step(4, "the page that the phone opens. The first time this takes about 10 minutes, and nothing may move for a few of them.")
	const tools = join(built, "tools")
	const version = /name = "wasm-bindgen"\nversion = "(.+)"/.exec(readFileSync(join(repository, "Cargo.lock"), "utf8"))![1]!
	// It does nothing when that version is there.
	await run(["cargo", "install", "wasm-bindgen-cli", "--version", version, "--locked", "--root", tools], repository)
	await run([process.execPath, "crates/phone/build.ts"], repository)
	cpSync(join(built, "phone"), join(fresh, "phone"), { recursive: true })
}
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

process.off("SIGINT", stop)

// What Cargo built is only needed to build again.
if (process.stdin.isTTY && existsSync(built)) {
	const size = Bun.spawnSync(["du", "-sh", built]).stdout.toString().split("\t")[0]
	console.log(`\nThe files that Cargo needed for building take ${size}, in ${built}. Without them the next installation takes as long as this one.`)
	if (confirm("Delete them?")) await run(["cargo", "clean", "--target-dir", built], repository, "The app is installed. Only the files are still there.")
}
