// Removes the installed app. It says first what goes and what stays, and does nothing without a yes. What the user made with it
// stays, unless they say of each part that it may go too. No folder goes that isn't provably the app's.

import { existsSync, lstatSync, readdirSync, readlinkSync, readSync, rmSync } from "node:fs"
import { dirname, isAbsolute, join, normalize, resolve } from "node:path"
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

const there = (path: string) => lstatSync(path, { throwIfNoEntry: false })

/** The app's old name for its data is a link to the new one. Another link there is somebody else's. */
const oldName = () => there(OLD_HOME)?.isSymbolicLink() && resolve(dirname(OLD_HOME), readlinkSync(OLD_HOME)) === HOME

/** The user's own folder, as the system names it. Nothing is looked for in one that is empty, `/`, or not theirs. */
function userFolder() {
	const home = process.env.HOME ?? ""
	const found = isAbsolute(home) && normalize(home) === home.replace(/\/+$/, "") ? there(home.replace(/\/+$/, "") || "/") : undefined
	if (home.replace(/\/+$/, "") === "" || !found?.isDirectory() || found.uid !== process.getuid!())
		throw new Problem(`HOME is "${home}", and that isn't a folder of your own. Nothing was removed.`)
	return home.replace(/\/+$/, "")
}

/** Why `path` can't be taken for a folder of the app, or nothing when it can: the way to it from `home` has no link, it is the
 * user's, and one of `marks`, which only the app makes, is in it. */
function doubts(path: string, home: string, marks: string[]) {
	if (!path.startsWith(`${home}/`) || normalize(path) !== path) return `it isn't in ${home}`
	for (let at = path; at !== home; at = dirname(at)) {
		const found = there(at)
		if (found?.isSymbolicLink()) return `${at} is a link to another place`
		if (!found?.isDirectory() || found.uid !== process.getuid!()) return `${at} isn't a folder of yours`
	}
	const inside = readdirSync(path)
	if (!marks.some((mark) => inside.includes(mark))) return "nothing in it shows that it belongs to the app"
}

/** One that isn't a full path counts for nothing, as the rules of the desktops say. */
const folder = (home: string, name: string, usual: string) => (process.env[name]?.startsWith("/") ? process.env[name] : join(home, usual))

const sizeOf = (path: string) => Bun.spawnSync(["du", "-sh", path]).stdout.toString().split("\t")[0]
const list = (paths: string[]) => paths.map((path) => `  ${path}`).join("\n")

/** Asks, and takes one line for the answer. Only a yes counts as one, and the end of the input is a no. Bun's own `confirm` loses the
 * answers that came together with the first, in some of its versions. */
function agrees(question: string) {
	process.stdout.write(`${question} [y/N] `)
	const [letter, line] = [Buffer.alloc(1), [] as number[]]
	while (readSync(0, letter) === 1 && letter[0] !== 10) line.push(letter[0]!)
	return /^y(es)?$/i.test(Buffer.from(line).toString().trim())
}

async function main() {
	if (process.argv.length > 2) throw new Problem("This takes no options. It says what it does, and asks before that.")
	const home = userFolder()
	const { app, next, old, first, log, before, returned } = places()
	/** What the user made, or may want to keep, and what shows that it is the app's. */
	const parts = [
		{
			path: HOME,
			marks: ["tracker.sqlite", "tracker.json", "delivery.json", "data"],
			what: "Your conversations, tasks and reminders, and the sign-ins of your AI providers, which lie there without encryption. The separate copies of your projects that agents work in are there too: what they changed and nobody took over yet would be gone. Your projects themselves are elsewhere, and stay.",
		},
		{ path: join(folder(home, "XDG_CONFIG_HOME", ".config"), "projectile-committing"), marks: ["settings.json", "window.json", "setups.json", "voice.json"], what: "Your settings, what agents may do in each project, and what you wrote and didn't send." },
		{ path: join(folder(home, "XDG_CACHE_HOME", ".cache"), "projectile-committing"), marks: ["builds"], what: "Copies that the app makes again when it needs them." },
	]
		.filter(({ path }) => there(path))
		.map((part) => ({ ...part, doubt: doubts(part.path, home, part.marks) }))

	const [entries, icons] = [join(menuFolder(), "applications"), join(menuFolder(), "icons/hicolor/scalable/apps")]
	const doubt = there(HOME) ? doubts(HOME, home, ["app", "app.next", "app.old", ...parts[0]!.marks]) : undefined
	// The updater's folder has only what it fetched and built, and takes the most room.
	const versions = [app, next, old, `${app}.new`, `${app}.between`, first, log, before, returned, join(HOME, "update")]
	const goes = [...IDS.flatMap((id) => [join(entries, `${id}.desktop`), join(icons, `${id}.svg`)]), ...(doubt === undefined ? versions : [])].filter(there)
	const kept = doubt === undefined ? [] : versions.filter((path) => existsSync(path))
	if (kept.length > 0) console.log(`This command leaves the app itself alone, because ${doubt}. Remove it yourself if it is yours:\n${list(kept)}\n`)

	console.log(goes.length > 0 ? `This goes:\n${list(goes)}` : "The app isn't installed.")
	if (parts.length > 0) console.log(`\nThis stays, unless you say afterwards that it may go too:\n${list(parts.map(({ path }) => (path === HOME && oldName() ? `${path}, and ${OLD_HOME}, the link of its old name` : path)))}`)
	console.log(`
This command can't remove what lies elsewhere:
  the tokens that you made for the agents, at https://github.com/settings/tokens and in Proton Pass
  what only building the app needed, in ~/.blood and ~/.cache/seer, and this clone
  ~/.cache/opencode, because another OpenCode on this computer uses it too
`)
	const control = join(HOME, "control.sock")
	const work = await works(control)
	const open = work === undefined ? "" : ` The app is open, and ends for this.${LOSES[work]}`
	if (goes.length > 0 || work !== undefined) {
		if (!agrees(`Remove the app?${open}`)) throw new Problem("Nothing was removed.")
	}
	if (work !== undefined) {
		await send(control, { kind: "stop" })
		await ended(control)
	}
	// Nobody starts or installs it meanwhile.
	const held = [await hold(teamName(control)), await hold(`${teamName(control)}-install`)]
	if (held.includes(undefined)) throw new Problem("The app is just being started or installed. Wait until that is done, then try again. Nothing was removed.")
	for (const path of goes) rmSync(path, { recursive: true, force: true })
	if (goes.length > 0) console.log("The app is removed.")

	const stays: string[] = []
	for (const { path, marks, what, doubt: before } of parts) {
		if (before !== undefined) {
			console.log(`\n${path} stays, because ${before}.`)
			stays.push(path)
			continue
		}
		console.log(`\n${what}\nThis is in ${path}, ${sizeOf(path)}.`)
		// It is looked at again: the question may have stood there for long.
		const [wants, now] = [agrees("Delete it for good?"), doubts(path, home, marks)]
		if (!wants || now !== undefined) {
			if (wants) console.log(`It stays, because ${now}.`)
			stays.push(path)
			continue
		}
		const link = path === HOME && oldName()
		rmSync(path, { recursive: true, force: true })
		if (link) rmSync(OLD_HOME)
	}
	if (stays.length > 0) console.log(`\nThese stay:\n${list(stays)}`)
}

try {
	await main()
	process.exit(0)
} catch (problem) {
	if (!(problem instanceof Problem)) throw problem
	console.error(problem.message)
	process.exit(1)
}
