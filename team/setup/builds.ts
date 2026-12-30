// What an update of the app is built with (`../update/`). The app runs without any of it.

import { existsSync, mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { BLOOD, blood as found, forBuilding, hasClang, INSTALLER, installer, noDownload, rust as rustOf } from "../needs.ts"
import { Problem } from "../problem.ts"
import { check, install, type Program } from "./programs.ts"
import type { At, Row } from "./rows.ts"

const FOR = "Only updates of the app need it: they are built on this computer."

const CC: Program = { program: "cc", is: "a C compiler", packages: { fedora: "gcc", debian: "gcc" } }
const CLANG: Program = { program: "clang", is: "Clang 16 or newer", packages: { fedora: "clang", debian: "clang" } }
const LLD: Program = { program: "ld.lld", is: "the linker `lld`", packages: { fedora: "lld", debian: "lld" } }
const RUSTUP: Program = { program: "rustup-init", is: "Rust's installer `rustup`", packages: { fedora: "rustup", debian: "rustup" } }

/** `at`, with programs looked for where a build looks for them. */
const building = (at: At): At => ({ ...at, computer: forBuilding(at.computer) })

export const compilers: Row = {
	id: "compilers",
	group: "extra",
	title: "Compilers for updates",
	why: FOR,
	async check(at) {
		const state = check(at, [CC, CLANG, LLD])
		// It is there, but older than what builds the app. No package of this system would change that.
		if (state.state === "there" && !hasClang(at.computer)) return { state: "missing", says: "The Clang of this system is too old: updates need 16 or newer." }
		return state
	},
	do: (at, _, say) => install(at, [CC, CLANG, LLD], say),
}

export const rust: Row = {
	id: "rust",
	group: "extra",
	title: "Rust for updates",
	why: FOR,
	async check(outer) {
		const at = building(outer)
		const { cargo, ours } = rustOf(at.computer)
		if (ours) return { state: "there" }
		const packaged = check(at, [RUSTUP])
		// On Debian and Ubuntu the package is all of it.
		if (packaged.state === "missing" && packaged.button === undefined) return packaged
		const other = cargo ? ` The Rust at ${cargo} stays as it is, but it can't get the version that the app names.` : ""
		const first = packaged.shows ? `${packaged.shows} Then it ` : "It "
		return { state: "missing", says: `Missing: Rust, as \`rustup\` installs it.${other}`, button: "Install", shows: `${first}runs: ${SETS_UP.join(" ")}. That puts Rust into ~/.cargo and ~/.rustup. The first update downloads the version that it needs.` }
	},
	async do(outer, _, say) {
		const at = building(outer)
		if (check(at, [RUSTUP]).state === "missing") await install(at, [RUSTUP], say)
		// It would stop at another Rust, which doesn't get in the way here.
		const { code, errors } = await at.run(SETS_UP, say, { env: { RUSTUP_INIT_SKIP_PATH_CHECK: "yes" } })
		if (code !== 0) throw new Problem(noDownload(errors) ?? "`rustup-init` couldn't install Rust. What it said is below.")
		if (!rustOf(at.computer).ours) throw new Problem("`rustup-init` ended well, but its Rust can't be found in ~/.cargo/bin.")
	},
}
/** It changes nothing about the user's terminals, and takes no version of Rust yet: that is what the app's own file says. */
const SETS_UP = ["rustup-init", "-y", "--no-modify-path", "--profile", "minimal", "--default-toolchain", "none"]

export const blood: Row = {
	id: "blood",
	group: "extra",
	title: "Blood for updates",
	why: `What keeps your tasks is written in it. ${FOR}`,
	async check(at) {
		if (found(at.computer)) return { state: "there" }
		return { state: "missing", says: `Missing: Blood ${BLOOD}.`, button: "Install", shows: `Runs Blood's own installer, ${INSTALLER}, after comparing it with the one that this app knows. It puts Blood into ~/.blood.` }
	},
	async do(at, _, say) {
		const folder = mkdtempSync(join(tmpdir(), "projectile-committing-blood-"))
		try {
			const command = await installer(at.computer, folder, (address) => at.fetch(address, {})).catch((problem: Error) => {
				throw new Problem(`Blood's installer didn't come: ${problem.message}`)
			})
			const { code, errors } = await at.run(command, say)
			if (code !== 0) throw new Problem(noDownload(errors) ?? "Blood's installer failed. What it said is below.")
			if (!found(at.computer)) throw new Problem(`Blood's installer ended well, but Blood ${BLOOD} isn't there.`)
		} finally {
			if (existsSync(folder)) rmSync(folder, { recursive: true })
		}
	},
}
