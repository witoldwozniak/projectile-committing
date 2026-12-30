// Installs Projectile Committing as an app of its own: the window, the team and an entry in the app menu. It's a copy, so
// work in this folder doesn't change the installed app until this runs again.

import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { hold, teamName } from "./control.ts"
import { launcher, menuEntry, START } from "./desktop/files.ts"
import { HOME, moveOldHome } from "./home.ts"
import { BLOOD, blood, computer, installer, INSTALLER, missing, noDownload, plan } from "./needs.ts"
import { Problem } from "./problem.ts"
import { intoMenu, menuFolder, places, endFirstStart, exchange, writeNote, type Built } from "./versions.ts"

/** The window calls itself this (`APP_ID` in ../crates/app/src/main.rs), and the desktop finds its icon by it. */
const ID = "dev.witoldwozniak.projectile-committing"
const OLD_ID = "dev.witoldwozniak.command-center"

const { app, next, old, returned } = places()
/** Filled first and then put in place, so that a failure halfway leaves the installed app as it was. */
const fresh = `${app}.new`
/** The app in use stays, and takes the new version at its next start (`versions.ts`). */
const waits = process.argv.includes("--next")
/** The program for the phone and its page (`crates/phone-server`). Whoever has them keeps them with an update. */
const phone = process.argv.includes("--phone") || existsSync(join(app, "bin/projectile-committing-phone"))
const unknown = process.argv.slice(2).filter((word) => word !== "--phone" && word !== "--next")
if (unknown.length > 0) {
	console.error(`${unknown.join(" ")} isn't understood. The options are --phone, which installs what a phone needs too, and --next, which leaves the new version to the next start of the app.`)
	process.exit(1)
}

/** How much of a program's output is looked through when it fails. */
const LAST = 20_000

/** Runs it, shows what it writes, and ends everything when it fails. */
async function run(command: string[], cwd: string, before = "") {
	// Cargo shows how far it is only in a terminal, so it is told that there is one behind this program, or the updater.
	const { isTTY, columns } = process.stderr
	const progress = isTTY || waits ? { CARGO_TERM_COLOR: "always", CARGO_TERM_PROGRESS_WHEN: "always", CARGO_TERM_PROGRESS_WIDTH: String(columns || 80) } : {}
	// What the updater starts ends with it, also when that is killed.
	const bound = waits ? ["setpriv", "--pdeathsig", "TERM", ...command] : command
	const child = Bun.spawn(bound, { cwd, env: { ...process.env, ...progress }, stdio: ["ignore", "inherit", "pipe"] })
	const decoder = new TextDecoder()
	let last = ""
	for await (const part of child.stderr) {
		process.stderr.write(part)
		last = (last + decoder.decode(part, { stream: true })).slice(-LAST)
	}
	if ((await child.exited) === 0) return
	const why = noDownload(last) ?? `\`${command.join(" ")}\` failed. What it says is above.`
	fails(why, before)
}

/** Ends everything. What was put together so far would only take room. */
function fails(why: string, before = ""): never {
	rmSync(fresh, { recursive: true, force: true })
	console.error(`\n${why}\n${before || unchanged()}`)
	process.exit(1)
}

/** What stands in the folder that is built from. Asked first: somebody may change it while this builds. */
function whatIsBuilt(): Built {
	const git = (...args: string[]) => {
		const { exitCode, stdout } = Bun.spawnSync(["git", ...args], { cwd: repository, stdio: ["ignore", "pipe", "ignore"] })
		return exitCode === 0 ? stdout.toString().trim() : undefined
	}
	const commit = Bun.which("git") ? git("rev-parse", "HEAD") : undefined
	return { commit, changed: commit === undefined || git("status", "--porcelain") !== "", from: repository }
}

const unchanged = () => (existsSync(app) ? "The app that was installed before is still there, unchanged." : "The app isn't installed.")

/** Whether no team runs. */
async function rests() {
	const held = await hold(teamHolds)
	held?.close()
	return held !== undefined
}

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

const teamHolds = teamName(join(HOME, "control.sock"))
// Two at once would put one app together out of both.
const installs = await hold(`${teamHolds}-install`)
if (!installs) {
	console.error("Another installation of the app runs. Wait until that is done, then try again. Nothing was changed.")
	process.exit(1)
}
// It is held until the end, and doesn't put that off.
installs.unref()
/** Whatever went wrong that nobody expected, what is there now has to be said. */
process.on("uncaughtException", (problem: NodeJS.ErrnoException) => {
	if (problem.code === "ENOSPC") fails(`The disk is full. The app is put together in ${HOME}: make room there, then try again.`)
	fails(`Something went wrong that this command didn't expect: ${problem.message}`)
})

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
/** Whether the installed app puts a new version in place by itself. One from before that would read the files of two. */
const swaps = existsSync(join(app, "team/versions.ts"))
if (!swaps && existsSync(app) && !(await rests())) console.log("\nThe app is open. You can go on working in it. At the end it has to be closed once, so that the new version can take its place.")
mkdirSync(team, { recursive: true, mode: 0o700 })

// One build for all, because they share most of what is built. `cargo install` would build that each time, and warn of things
// that nobody can do anything about here.
const source = whatIsBuilt()
step(1, "the window, the program that delivers to agents and the one for voice. The first time this takes 10 to 20 minutes, and nothing may move for a minute or two.")
await run(["cargo", "build", "--release", "--locked", "--target-dir", built, "--package", "projectile-committing", "--package", "delivery", "--package", "voice", ...(phone ? ["--package", "phone-server"] : [])], repository)
mkdirSync(join(fresh, "bin"))
for (const program of ["projectile-committing", "projectile-committing-delivery", "projectile-committing-voice", ...(phone ? ["projectile-committing-phone"] : [])]) cpSync(join(built, "release", program), join(fresh, "bin", program))
for (const part of [...START, "config", "package.json", "bun.lock"]) cpSync(join(import.meta.dir, part), join(team, part), { recursive: true })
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

const icons = "icons/hicolor/scalable/apps"
const applications = "applications"
for (const folder of [icons, applications]) mkdirSync(join(fresh, "desktop", folder), { recursive: true })
cpSync(join(import.meta.dir, "desktop/icon.svg"), join(fresh, "desktop", icons, `${ID}.svg`))
writeFileSync(join(fresh, "desktop", applications, `${ID}.desktop`), menuEntry(ID, program))
writeNote(join(fresh, "built.json"), source)
// The names of folders change at once, and what is in the new files comes to the disk some time later. When the computer goes off in
// between, a new version with empty files would have the place of one that works.
if (Bun.spawnSync(["sync", "--file-system", fresh]).exitCode !== 0) fails("The new version can't be brought safely to the disk.")

/** Nobody starts the team as long as this is held. */
let held = await hold(teamHolds)
if (!held && !swaps && existsSync(app)) {
	if (!process.stdin.isTTY) fails("The app is open, and this older version can't be replaced while it runs. Close it, then run this again. What was built is kept, so that takes a moment.")
	console.log("\nThe new version is ready. Close the app now, and wait until its agents are done, or stop it with `bun start stop`. Ctrl+C leaves everything as it was.")
	while (!(held = await hold(teamHolds))) await Bun.sleep(500)
}
rmSync(next, { recursive: true, force: true })
if (existsSync(app) && (waits || !held)) {
	renameSync(fresh, next)
	console.log(`\nThe new version is installed, and is used the next time you open the app.${held ? "" : " The one that is open now goes on as it is."}`)
} else {
	rmSync(old, { recursive: true, force: true })
	if (existsSync(app)) {
		exchange(fresh, app)
		renameSync(fresh, old)
	} else renameSync(fresh, app)
	// Whatever was to be said about another version doesn't hold for this one.
	endFirstStart()
	rmSync(returned, { force: true })
	try {
		intoMenu(app)
		// The entry and the icon from before the program got its name.
		for (const old of [join(menuFolder(), applications, `${OLD_ID}.desktop`), join(menuFolder(), icons, `${OLD_ID}.svg`)]) rmSync(old, { force: true })
		console.log("\nProjectile Committing is installed, and in the app menu.")
	} catch (problem) {
		console.error(`\nProjectile Committing is installed, but it can't be put into the app menu: ${(problem as Error).message}\nThis starts it: ${program}`)
	}
}
held?.close()

process.off("SIGINT", stop)

// What Cargo built is only needed to build again.
if (process.stdin.isTTY && existsSync(built)) {
	const size = Bun.spawnSync(["du", "-sh", built]).stdout.toString().split("\t")[0]
	console.log(`\nThe files that Cargo needed for building take ${size}, in ${built}. Without them the next installation takes as long as this one.`)
	if (confirm("Delete them?")) await run(["cargo", "clean", "--target-dir", built], repository, "The app is installed. Only the files are still there.")
}
