// The programs of the system that an update of the app is built with. It brings the rest itself (`../update/tools.ts`), and the
// app runs without any of it.

import { forBuilding, hasClang } from "../needs.ts"
import { check, install, type Program } from "./programs.ts"
import type { At, Row } from "./rows.ts"

const FOR = "Only updates of the app need it: they are built on this computer."

const CC: Program = { program: "cc", is: "a C compiler", packages: { fedora: "gcc", debian: "gcc" } }
const CLANG: Program = { program: "clang", is: "Clang 16 or newer", packages: { fedora: "clang", debian: "clang" } }
const LLD: Program = { program: "ld.lld", is: "the linker `lld`", packages: { fedora: "lld", debian: "lld" } }

/** `at`, with programs looked for where a build looks for them. */
const building = (at: At): At => ({ ...at, computer: forBuilding(at.computer) })

export const compilers: Row = {
	id: "compilers",
	group: "extra",
	title: "Compilers for updates",
	why: FOR,
	async check(outer) {
		const at = building(outer)
		const state = check(at, [CC, CLANG, LLD])
		// It is there, but older than what builds the app. No package of this system would change that.
		if (state.state === "there" && !hasClang(at.computer)) return { state: "missing", says: "The Clang of this system is too old: updates need 16 or newer." }
		return state
	},
	do: (at, _, say) => install(building(at), [CC, CLANG, LLD], say),
}
