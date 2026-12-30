// For tests: a version of the installed app, laid out as the installer leaves it, without building anything.

import { chmodSync, cpSync, mkdirSync, symlinkSync, writeFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { launcher, menuEntry, START } from "./desktop/files.ts"

/** Puts the version `commit` into `folder`. Its place is `app` once it is used, and `window` is the script of its window. */
export function layOut(folder: string, app: string, commit: string, window: string) {
	const copy = (from: string, to: string) => {
		mkdirSync(dirname(join(folder, to)), { recursive: true })
		cpSync(join(import.meta.dir, from), join(folder, to), { recursive: true })
	}
	for (const file of [...START, "config", "package.json"]) copy(file, join("team", file))
	copy("../crates/delivery/plugin", "crates/delivery/plugin")
	symlinkSync(join(import.meta.dir, "node_modules"), join(folder, "team/node_modules"))
	mkdirSync(join(folder, "desktop/applications"), { recursive: true })
	writeFileSync(join(folder, "desktop/applications/app.desktop"), menuEntry(commit, "/app"))
	writeFileSync(join(folder, "built.json"), JSON.stringify({ commit, changed: false, from: "/" }))
	writeFileSync(join(folder, "projectile-committing"), launcher(app, process.execPath))
	mkdirSync(join(folder, "bin"))
	writeFileSync(join(folder, "bin/projectile-committing"), `#!/bin/sh\n${window}\n`)
	for (const file of ["projectile-committing", "bin/projectile-committing"]) chmodSync(join(folder, file), 0o755)
}
