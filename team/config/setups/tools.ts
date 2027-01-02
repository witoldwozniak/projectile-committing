// What is known of each tool on this computer: whether it is there, how old it is, and whether it is signed in. All of it
// is asked of the tool itself, with what its documentation says (`known.json`). What can't be told is `null`.

import { KNOWN, type Known, type Sign } from "./judge.ts"
import { type Env, type Ran, run } from "./run.ts"

export interface Tool {
	name: string
	/** `null`: it isn't installed. `token`: it uses one that it was given, so a sign-in of the user changes nothing. */
	installed: { version: string | null; signed_in: boolean | null; token: boolean; old: boolean } | null
}

const LIMIT = 15_000

export async function look(name: string, cwd: string, env: Env, hide: string[]): Promise<Tool> {
	const known = KNOWN.find((tool) => tool.name === name)
	const program = Bun.which(name, { PATH: env.PATH ?? "" })
	if (!program) return { name, installed: null }
	// Nothing is run of a tool that the app doesn't know: it could do anything.
	if (!known) return { name, installed: { version: null, signed_in: null, token: false, old: false } }
	// One that hands over to a copy in the project is asked outside of it.
	const ask = (words: string[]) => run([program, ...words], { cwd: known.runs ? (env.HOME ?? cwd) : cwd, env, limit: LIMIT, hide })
	const [version, signed_in] = await Promise.all([ask(known.version).then(versionIn), known.signed_in ? ask(known.signed_in.run).then((ran) => signedIn(known, ran)) : null])
	return { name, installed: { version, signed_in, token: known.token?.variables.some((variable) => env[variable]) ?? false, old: old(known, version) } }
}

function versionIn(ran: Ran): string | null {
	return ran.exit === 0 ? (/\d+\.\d+(\.\d+)?/.exec(ran.out)?.[0] ?? null) : null
}

function signedIn({ signed_in }: Known, ran: Ran): boolean | null {
	if (ran.exit === undefined || !signed_in) return null
	const fits = ({ exit, says }: Sign) => (exit === undefined || ran.exit === exit) && (says === undefined || new RegExp(says, "m").test(ran.out))
	if (fits(signed_in.yes)) return true
	return fits(signed_in.no) ? false : null
}

function old({ oldest }: Known, version: string | null) {
	if (!oldest || !version) return false
	return Bun.semver.order(whole(version), whole(oldest)) < 0
}

const whole = (version: string) => (version.split(".").length === 2 ? `${version}.0` : version)
