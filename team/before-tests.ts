// Bun loads this before the tests (bunfig.toml). sign-ins.ts says what it is for.

import { afterAll, afterEach } from "bun:test"
import { guard } from "./sign-ins.ts"

const { folder, started, remove } = guard()
process.env.PATH = `${folder}:${process.env.PATH}`

function none() {
	const found = started()
	if (found.length > 0) throw new Error(`A real program with the user's sign-ins would have been started: ${found.join(", ")}. Put a stand-in before it on the PATH (standIns in team/sign-ins.ts).`)
}
afterEach(none)
// A server may start one only after the test that caused it. This is called once, after all files.
afterAll(() => {
	try {
		none()
	} finally {
		remove()
	}
})
