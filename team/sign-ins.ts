// Keeps the tests away from the real programs that hold the user's sign-ins, such as `pass-cli` and `gh`. A test's server has
// a home of its own, but the `PATH` of whoever runs it, and it asks each tool whether it is signed in. The real `pass-cli`
// leaves a key in the kernel's keyring for every home that it meets (config/setups/README.md, "What `pass-cli` leaves behind").
//
// Bun loads before-tests.ts before the tests. It puts programs in front of the real ones that do nothing but write down that
// they were started, and then the test fails. What a test wants to have there comes before them on its `PATH`: `standIns`
// makes some that only say that nobody is signed in.
//
// Not seen is what goes past that `PATH`: a program that is called by its full path (`/usr/bin/gh`), and one that is started with
// a `PATH` that is written out (`/usr/bin:/bin`) or with an `env` that has none. Bun also reads only the bunfig.toml of the folder
// that it is started in. This folder, the repository's root, dev/ and crates/phone/ have one, and no other folder is guarded.

import { appendFileSync, chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import known from "./config/setups/known.json"

/** Every tool that the app knows a sign-in of. */
export const SIGN_INS = known.filter((tool) => "sign_in" in tool).map(({ name }) => name)

function programs(folder: string, script: (name: string) => string) {
	mkdirSync(folder, { recursive: true })
	for (const name of SIGN_INS) {
		const path = join(folder, name)
		// One that the test made itself stays.
		if (existsSync(path)) continue
		writeFileSync(path, `#!/bin/sh\n${script(name)}\n`)
		chmodSync(path, 0o755)
	}
}

/** Puts a program into `folder` for each tool with a sign-in that isn't there yet. It says a version, and fails otherwise, as
 * one that nobody is signed in to. */
export const standIns = (folder: string) => programs(folder, (name) => `case "$*" in --version|version) echo "${name} 9.9.9";; *) echo "nobody is signed in to this stand-in" >&2; exit 1;; esac`)

/** `path` without the folders that have one of these programs, for a test in which it isn't installed. */
export const without = (names: string[], path = process.env.PATH ?? "") => path.split(":").filter((folder) => !names.some((name) => existsSync(join(folder, name)))).join(":")

/** A folder for the front of the `PATH`, and what was started in it since the last time that somebody asked. */
export function guard() {
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-sign-ins-"))
	const log = join(folder, "started.log")
	appendFileSync(log, "")
	programs(folder, (name) => `echo "${name} $*" >> '${log}'\necho "${name}: a test started this without a stand-in (team/sign-ins.ts)" >&2\nexit 97`)
	let seen = 0
	return {
		folder,
		started() {
			const all = readFileSync(log, "utf8").split("\n").filter(Boolean)
			const found = all.slice(seen)
			seen = all.length
			return found
		},
		remove: () => rmSync(folder, { recursive: true, force: true }),
	}
}
