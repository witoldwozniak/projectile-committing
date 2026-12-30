// What an update is built with: a home of its own, in which nothing of the user's counts. Cargo, Bun and others read settings from
// the user's home that can name any program to run, and an agent may be allowed to edit files there without a question. So a
// build has its own Rust, Blood and settings in the app's folder, where no agent may write, and besides them only the programs of
// the system, which take an administrator to change.

import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { blood, installer, INSTALLER_SHA256, noDownload, SYSTEM, type Computer } from "../needs.ts"
import { Problem } from "../problem.ts"
import type { Run } from "./source.ts"

/** Rust's own installer. It checks what it downloads itself. */
const RUSTUP = "https://static.rust-lang.org/rustup/archive/1.29.4/x86_64-unknown-linux-gnu/rustup-init"
const RUSTUP_SHA256 = "dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13"

/** Where the installers come from, and what they have to be. The tests have their own. */
export interface Sources {
	get(address: string): Promise<Response>
	rustup: string
	blood: string
}
export const SOURCES: Sources = { get: (address) => fetch(address), rustup: RUSTUP_SHA256, blood: INSTALLER_SHA256 }

const homeOf = (folder: string) => join(folder, "home")
const temporaryOf = (folder: string) => join(homeOf(folder), "tmp")
const cargoOf = (folder: string) => join(homeOf(folder), ".cargo/bin/cargo")

/** The variables that name all this to a build. `folder` is the updater's, and `user` the home of the user, where the app is. */
export function toolVariables(folder: string, user: string, system = SYSTEM) {
	const home = homeOf(folder)
	return {
		HOME: home,
		// `../home.ts` finds the app with it.
		PROJECTILE_COMMITTING_USER_HOME: user,
		PATH: [join(home, "bin"), join(home, ".cargo/bin"), system].join(":"),
		TMPDIR: temporaryOf(folder),
	}
}

/** Gets what isn't there yet for building what is in `source`. Returns the variables that the build needs for it. */
export async function getTools(folder: string, source: string, computer: Computer, run: Run, sources = SOURCES) {
	const home = homeOf(folder)
	// What a build left there that was cut off.
	rmSync(temporaryOf(folder), { recursive: true, force: true })
	for (const each of [temporaryOf(folder), join(home, "bin")]) mkdirSync(each, { recursive: true, mode: 0o700 })
	const does = async (command: string[], what: string) => {
		const { code, errors } = await run(command, source)
		if (code !== 0) throw new Problem(noDownload(errors) ?? `${what} couldn't be installed for the update. The log says why.`)
	}
	if (!existsSync(cargoOf(folder))) {
		const file = join(temporaryOf(folder), "rustup-init")
		writeFileSync(file, await checked(RUSTUP, sources), { mode: 0o700 })
		await does([file, "-y", "--no-modify-path", "--profile", "minimal", "--default-toolchain", "none"], "Rust")
	}
	const { channel } = (Bun.TOML.parse(readFileSync(join(source, "rust-toolchain.toml"), "utf8")) as { toolchain: { channel: string } }).toolchain
	// The version and the parts that this file names. It does nothing when they are there.
	await does([join(home, ".cargo/bin/rustup"), "toolchain", "install", "--no-self-update"], `Rust ${channel}`)
	if (!blood({ ...computer, home, which: () => null })) {
		const command = await installer({ ...computer, which: () => null }, temporaryOf(folder), sources.get, sources.blood).catch((problem: Error) => {
			throw new Problem(`Blood's installer didn't come: ${problem.message}`)
		})
		await does(command, "Blood")
	}
	writeFileSync(join(home, "bin/cargo"), fromOutside(cargoOf(folder)))
	chmodSync(join(home, "bin/cargo"), 0o755)
	return { RUSTUP_TOOLCHAIN: channel }
}

/** Removes the versions of Rust that no build needs any more. Each takes more than 500 MB. */
export function tidyTools(folder: string, channel: string) {
	const all = join(homeOf(folder), ".rustup/toolchains")
	if (!existsSync(all)) return
	for (const name of readdirSync(all)) if (name !== channel && !name.startsWith(`${channel}-`)) rmSync(join(all, name), { recursive: true, force: true })
}

async function checked(address: string, { get, rustup }: Sources) {
	const response = await get(address).catch((problem: Error) => {
		throw new Problem(`Rust's installer didn't come: ${problem.message}`)
	})
	if (!response.ok) throw new Problem(`Rust's installer didn't come: ${address} answered ${response.status}.`)
	const bytes = await response.bytes()
	if (new Bun.CryptoHasher("sha256").update(bytes).digest("hex") !== rustup) throw new Problem(`${address} isn't the installer that this app knows, so it wasn't run.`)
	return bytes
}

/** Stands before Cargo. That one also reads `.cargo/config.toml` in every folder above the one that it runs in, up to the user's
 * home and beyond. In `/` there is only what an administrator wrote, and the app's own settings are named:
 * https://doc.rust-lang.org/cargo/reference/config.html#hierarchical-structure */
const fromOutside = (cargo: string) => `#!/bin/sh
# Written by team/update/tools.ts.
here=$PWD
cd / || exit 1
case "$1" in
# It says something about itself, or builds what is in no folder.
"" | -* | +* | install) exec '${cargo}' "$@" ;;
esac
command=$1
shift
if [ -e "$here/.cargo/config.toml" ]; then set -- --config "$here/.cargo/config.toml" "$@"; fi
exec '${cargo}' "$command" --manifest-path "$here/Cargo.toml" "$@"
`
