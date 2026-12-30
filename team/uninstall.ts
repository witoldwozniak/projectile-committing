// Removes the installed app. What the user made with it stays, unless they say of each part that it may go too.

import { existsSync, lstatSync, realpathSync, rmSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"
import { ended, hold, send, teamName, works, type Work } from "./control.ts"
import { HOME, OLD_HOME } from "./home.ts"
import { Problem } from "./problem.ts"
import { menuFolder, places } from "./versions.ts"

/** The names of the entry and the icon, the one from before the program got its name too. */
const IDS = ["dev.witoldwozniak.projectile-committing", "dev.witoldwozniak.command-center"]

const LOSES: Record<Work, string> = {
	works: " Agents are at work, and what they do right now is cut off.",
	unknown: " It can't be read whether agents are at work. What they do right now would be cut off.",
	rests: "",
}

/** One that isn't a full path counts for nothing, as the rules of the desktops say. */
const folder = (name: string, usual: string) => (process.env[name]?.startsWith("/") ? process.env[name] : join(homedir(), usual))

/** What the user made, or may want to keep. */
const STAYS = [
	{
		path: HOME,
		what: "Your conversations, tasks, reminders and what was undone, and the sign-ins of your AI providers, which lie there without encryption. The separate copies of your projects that agents work in are there too: what they changed and nobody took over yet would be gone.",
	},
	{ path: join(folder("XDG_CONFIG_HOME", ".config"), "projectile-committing"), what: "Your settings, what agents may do in each project, and what you wrote and didn't send." },
	{ path: join(folder("XDG_CACHE_HOME", ".cache"), "projectile-committing"), what: "Copies that the app makes again when it needs them." },
]

/** Where a folder really is. The user may have put it on another disk and left a link. */
const real = (path: string) => (existsSync(path) ? realpathSync(path) : path)

const there = (path: string) => lstatSync(path, { throwIfNoEntry: false }) !== undefined

function sizeOf(path: string) {
	return Bun.spawnSync(["du", "-sh", path]).stdout.toString().split("\t")[0]
}

async function main() {
	if (process.argv.length > 2) throw new Problem("This takes no options. It asks before it deletes anything that you made.")
	const { app, next, old, first, log, before, returned } = places()
	const control = join(HOME, "control.sock")
	const work = await works(control)
	if (work !== undefined) {
		if (!confirm(`The app is open, and has to end for this.${LOSES[work]} End it?`)) throw new Problem("Nothing was removed.")
		await send(control, { kind: "stop" })
		await ended(control)
	}
	// Nobody starts or installs it meanwhile.
	const held = [await hold(teamName(control)), await hold(`${teamName(control)}-install`)]
	if (held.includes(undefined)) throw new Problem("The app is just being started or installed. Wait until that is done, then try again. Nothing was removed.")
	const [entries, icons] = [join(menuFolder(), "applications"), join(menuFolder(), "icons/hicolor/scalable/apps")]
	const ours = [...IDS.flatMap((id) => [join(entries, `${id}.desktop`), join(icons, `${id}.svg`)]), app, next, old, `${app}.new`, `${app}.between`, first, log, before, returned]
	const gone = ours.filter(there)
	for (const path of gone) rmSync(path, { recursive: true, force: true })
	console.log(gone.length > 0 ? "The app is removed." : "The app wasn't installed.")

	const stay = []
	for (const { path, what } of STAYS) {
		if (!there(path)) continue
		const place = real(path)
		console.log(`\n${what}\nThis is in ${place}${existsSync(place) ? `, ${sizeOf(place)}` : ", which isn't there now"}.`)
		if (!existsSync(place) || !confirm("Delete it for good?")) {
			stay.push(place)
			continue
		}
		rmSync(place, { recursive: true, force: true })
		// The link, when it was one.
		rmSync(path, { recursive: true, force: true })
		// The old name leads to it.
		if (path === HOME && lstatSync(OLD_HOME, { throwIfNoEntry: false })?.isSymbolicLink()) rmSync(OLD_HOME)
	}
	if (stay.length > 0) console.log(`\nThese stay:\n${stay.map((path) => `  ${path}`).join("\n")}`)
	console.log(`
This command can't remove what lies elsewhere:
  - the tokens that you made for the agents, at https://github.com/settings/tokens and in Proton Pass
  - what only building the app needed, in ~/.blood and ~/.cache/seer, and this clone
  - ~/.cache/opencode, because another OpenCode on this computer uses it too`)
}

try {
	await main()
	process.exit(0)
} catch (problem) {
	if (!(problem instanceof Problem)) throw problem
	console.error(problem.message)
	process.exit(1)
}
