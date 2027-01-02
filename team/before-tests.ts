// Bun loads this before the tests (bunfig.toml). sign-ins.ts says what it is for.

import { afterAll, afterEach } from "bun:test"
import { guard } from "./sign-ins.ts"

const { folder, started, remove } = guard()
const launched = { ...process.env }
process.env.PATH = `${folder}:${process.env.PATH}`

// Without an `env`, these three use the one that Bun was launched with, and with it the PATH of whoever runs the tests. All else,
// such as `Bun.$` and `node:child_process`, looks at `process.env`.
const env = () => ({ ...launched, PATH: process.env.PATH })
type Any = (...given: any[]) => any
for (const name of ["spawn", "spawnSync"] as const) {
	const real = Bun[name] as Any
	const guarded: Any = (first, more) => (Array.isArray(first) ? real(first, { ...more, env: more?.env ?? env() }) : real({ ...first, env: first?.env ?? env() }))
	Object.assign(Bun, { [name]: guarded })
}
const which = Bun.which
Object.assign(Bun, { which: ((program, options) => which(program, { ...options, PATH: options?.PATH ?? process.env.PATH })) satisfies typeof Bun.which })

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
