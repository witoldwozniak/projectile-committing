// What keeps the team's agents within their rules: the settings, roles and plugins in ./config, and OpenCode itself. The server
// reads them again when they change, and for each project that is opened for the first time. Without them it would let every agent do
// everything. So the team ends as soon as anything there is gone or changed while it runs.

import { type FSWatcher, lstatSync, readdirSync, statSync, watch } from "node:fs"
import { dirname, join } from "node:path"

/** How often everything is looked at, whatever the system tells of. */
const LOOKS_MS = 2000

export interface Rules {
	/** Looks at the disk now, and returns the path of what changed since the beginning. A server that ended may have been killed right
	 * after a change, faster than anybody was told. */
	changed(): string | undefined
	end(): void
}

/** Calls `changed` once, with a path, when something in `folders` or one of `files` is gone, new or another than now. It throws
 * when something isn't there to begin with. */
export function watchRules(folders: string[], files: string[], changed: (path: string) => void, every = LOOKS_MS): Rules {
	const all = () => {
		const found = new Map<string, string>()
		const look = (folder: string) => {
			found.set(folder, String(lstatSync(folder).ino))
			for (const entry of readdirSync(folder, { withFileTypes: true })) {
				const path = join(folder, entry.name)
				if (entry.isDirectory()) look(path)
				else {
					// Nobody can set the time of the last change to the file's data back without changing this one.
					const { ino, size, ctimeMs } = statSync(path)
					found.set(path, `${ino} ${size} ${ctimeMs}`)
				}
			}
		}
		for (const folder of folders) look(folder)
		for (const path of files) {
			// These can be the same file as one that Bun keeps for the next installation. Each such name changes that time.
			const { ino, size, mtimeMs } = statSync(path)
			found.set(path, `${ino} ${size} ${mtimeMs}`)
		}
		return found
	}
	const before = all()
	const watchers: FSWatcher[] = []
	const end = () => {
		clearInterval(timer)
		for (const each of watchers.splice(0)) each.close()
	}
	let over = false
	const differs = () => {
		try {
			const now = all()
			return [...before].find(([path, was]) => now.get(path) !== was)?.[0] ?? [...now.keys()].find((path) => !before.has(path))
		} catch (problem) {
			return (problem as NodeJS.ErrnoException).path ?? folders[0]!
		}
	}
	const look = () => {
		if (over) return
		const what = differs()
		if (what === undefined) return
		over = true
		end()
		changed(what)
	}
	const timer = setInterval(look, every)
	// The system tells at once. Whoever moves a folder is seen from the one that it is in.
	const inside = [...before.keys()].filter((path) => !files.includes(path) && statSync(path).isDirectory())
	for (const folder of new Set([...inside, ...[...folders, ...files].flatMap((path) => [dirname(path), dirname(dirname(path))])])) {
		const watcher = watch(folder, look)
		watcher.on("error", look)
		watchers.push(watcher)
	}
	return {
		changed: differs,
		end() {
			over = true
			end()
		},
	}
}
