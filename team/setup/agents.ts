// The agents' own sign-in at Proton Pass, with which the secrets of projects are read (../config/setups/secrets.ts). It opens the
// items that a project names and nothing else.
//
// Each click makes a new one and deletes the one before at the end. So the old one works until the new one does, and whatever no
// project names any more is closed by that. An access can't be taken back in another way that `pass-cli` describes.

import { rmSync } from "node:fs"
import { join } from "node:path"
import { clearTrials, itemOf, KEY_IN_FOLDER, markOf, type Opens, OPENS, opensIn, trialFolder } from "../config/setups/opens.ts"
import { Problem } from "../problem.ts"
import { knows, names, PASS, pass, passed, Refused, reread, RPC, save, server, type Place } from "./proton.ts"
import { type At, CHANGED, type Row } from "./rows.ts"

/** The name of the one that the user made by hand, and how those begin that are made here. */
const NAME = "projectile-committing"
const OURS = /^projectile-committing(-\d{8}-\d{6})?$/
const MONTHS = 3
/** The server tries the token at Proton Pass, reads the list of agents and signs in anew. */
const CHECK_MS = 120_000
/** This many days before its end a new one is offered. */
const SOON = 7
const DAY_MS = 24 * 60 * 60 * 1000
/** Agents get GitHub's token by themselves, and where their own is they never need to look. */
const NEVER = ["pass://Agents/command-center-github"]

const noted = (at: At) => opensIn(at.read(join(at.home, OPENS)))
const note = (at: At, opens: Opens) => at.write(join(at.home, OPENS), JSON.stringify(opens))

const placeOf = (reference: string): Place => {
	const [vault, item, field] = reference.slice("pass://".length).split("/") as [string, string, string]
	return { vault, item, field }
}
const shown = (items: string[]) => items.map((item) => `${placeOf(item).item} (in ${placeOf(item).vault})`).join(", ")

/** What the sign-in is for, as the server keeps it. */
interface Wanted {
	/** Where its token is saved. */
	place: string
	/** Where each secret is that a project names. */
	secrets: string[]
}

/** Only the server knows what counts, so without its answer nothing is made. Both come in one, so that they belong together. */
async function wants(at: At) {
	try {
		return (await server<{ output: Wanted }>(at, `${RPC}/token_place`, {})).output
	} catch (problem) {
		throw new Problem(`The team's server can't be asked which secrets your projects name, so a sign-in for agents can't be made now. ${(problem instanceof Refused && problem.why) || (problem as Error).message}`)
	}
}

const itemsOf = ({ secrets }: Wanted) => [...new Set(secrets.map(itemOf))]
const DELETES = `the agents "${NAME}" and "${NAME}-…" that were there before are deleted at Proton Pass`

/** All that a click does. It stands beside the button before, and nothing else is ever done. */
function does(wanted: Wanted) {
	const items = itemsOf(wanted)
	if (items.length === 0) return `With your sign-in at Proton Pass, ${DELETES}.`
	return `With your sign-in at Proton Pass this makes a sign-in for agents that opens these items and nothing else: ${shown(items)}. It counts for ${MONTHS} months. It is tried, saved as ${wanted.place}, and the team uses it at once. Then ${DELETES}.`
}

/** What the server knows about the sign-in that counts now. */
interface Agents {
	token: boolean
	ends: string | null
	/** `null`: it wasn't made here, or nobody knows. */
	opens: string[] | null
}

export const agents: Row = {
	id: "agents_pass",
	group: "extra",
	title: "Secrets for agents",
	why: "Agents have a sign-in of their own at Proton Pass. It opens the items that your projects name as secrets, and never yours.",
	async check(at) {
		if (!at.server) return { state: "unknown", says: "This shows once the team runs." }
		const wanted = await wants(at)
		const { output } = await server<{ output: { agents: Agents } }>(at, `${RPC}/version`, {})
		const { token, ends, opens } = output.agents
		const items = itemsOf(wanted)
		const { unsaved, old } = noted(at) ?? {}
		const left = unsaved ? [`An agent "${unsaved}" was made at Proton Pass, and its token may not have been saved.`] : []
		if (old) left.push("A sign-in from before couldn't be deleted, and may open more.")
		if (items.length === 0 && !token && left.length === 0) return { state: "there", says: "No project names a secret, so agents need no sign-in." }
		if (items.length === 0) {
			// Nothing is left that it is for.
			if (opens?.length === 0 && left.length === 0) return { state: "there", says: "No project names a secret, and agents can open none." }
			return { state: "missing", says: [...left, "No project names a secret any more, and agents may still open some."].join(" "), button: "Close it", shows: does(wanted) }
		}
		const days = ends === null ? Infinity : (Date.parse(ends) - Date.now()) / DAY_MS
		const [adds, closes] = [items.filter((item) => !opens?.includes(item)), (opens ?? []).filter((item) => !items.includes(item))]
		const isRight = token && opens !== null && adds.length + closes.length === 0 && left.length === 0
		if (isRight && days > SOON) return { state: "there", says: `Agents can open: ${shown(items)}.${ends === null ? "" : ` Until ${ends}.`}` }
		const says = [
			...left,
			...(!token
				? ["Agents have no sign-in, so no command of an agent runs in a project that names a secret."]
				: opens === null
					? ["The sign-in that agents have wasn't made here. It may open a whole vault, which is more than your projects need."]
					: [...(adds.length > 0 ? [`Agents can't open these yet: ${shown(adds)}.`] : []), ...(closes.length > 0 ? [`No project names these any more: ${shown(closes)}.`] : [])]),
			...(token && days <= SOON ? [days < 0 ? `It ended on ${ends}.` : `It ends on ${ends}.`] : []),
		]
		return {
			state: token && opens === null ? "unknown" : "missing",
			says: says.join(" "),
			button: token ? "Replace it" : "Make it",
			shows: does(wanted),
		}
	},
	async do(at, _, say, saw) {
		if (!at.server) throw new Problem("The team doesn't run. Start it, then try again.")
		if (!at.computer.which(PASS)) throw new Problem("Install pass-cli first: the secrets are in Proton Pass.")
		const now = await wants(at)
		// Another window may have changed it since the look right before this.
		if (does(now) !== saw) throw new Problem(CHANGED)
		const { secrets: wanted, place: own } = now
		const never = wanted.find((reference) => [...NEVER, itemOf(own)].includes(itemOf(reference)))
		if (never) throw new Problem(`A project names ${never} as a secret. That is a sign-in of the team, which agents may not open. Take it out on the page "Environment".`)
		if (wanted.length === 0) {
			await clear(at)
			return note(at, { mark: "none", items: [] })
		}
		const name = `${NAME}-${new Date().toISOString().slice(0, 19).replace(/[-:]/g, "").replace("T", "-")}`
		const before = noted(at) ?? { mark: "", items: [] }
		// Written down first, so that nothing is forgotten when this is cut off.
		note(at, { ...before, unsaved: name })
		const items = itemsOf(now)
		let token: string
		try {
			token = await made(at, name)
			await opened(at, name, items)
			say("The sign-in is made.")
			await tried(at, token, wanted)
			say("It opens each of them.")
			await save(at, token, placeOf(own), "Agents of Projectile Committing read the secrets of projects with it.")
		} catch (problem) {
			// The old one still works, and nobody has the new one.
			const { code } = await pass(at, ["agent", "delete", name])
			if (code !== 0) throw new Problem(`${(problem as Error).message}\n\nThe agent "${name}" may still be there at Proton Pass, without a saved token. The next click makes a new one and deletes it.`)
			note(at, before)
			throw problem
		}
		await reread(at, token, placeOf(own))
		say("It is saved in Proton Pass.")
		await server(at, `${RPC}/check_sign_in`, {}, CHECK_MS).catch(() => {
			throw new Problem("The new sign-in is saved, but the team that runs didn't take it. It works from the next start of the app. The one before wasn't deleted.")
		})
		const opens = { mark: markOf(token), items }
		note(at, { ...opens, old: true })
		knows(at).signedIn = true
		await clear(at, name)
		note(at, opens)
	},
}

/** Makes an agent that can open nothing yet, and returns its token. */
async function made(at: At, name: string) {
	const out = await passed(at, "Proton Pass didn't make the sign-in.", ["agent", "create", name, "--expiration", `${MONTHS}m`])
	try {
		const token = /^(?:PROTON_PASS_PERSONAL_ACCESS_TOKEN=)?(pst_\S+)$/.exec((JSON.parse(out) as { token: string }).token)?.[1]
		if (token) return token
	} catch {}
	throw new Problem("This app doesn't understand what pass-cli says about the new sign-in. Is pass-cli newer than the app?")
}

async function opened(at: At, name: string, items: string[]) {
	const vaults = names(await passed(at, "Your vaults can't be listed.", ["vault", "list", "--output", "json"]), "vaults", "name")
	for (const reference of items) {
		const { vault, item } = placeOf(reference)
		// With IDs in their place nobody could tell which item it is, and that could be a sign-in of the team.
		if (!vaults.includes(vault)) throw new Problem(`You have no vault called ${vault} at Proton Pass. A secret has to stand on the page "Environment" with the names of its vault and item, not with their IDs.`)
		await passed(at, `${reference} can't be opened for agents. Look whether it is there.`, ["agent", "access", "grant", name, `--vault-name=${vault}`, `--item-title=${item}`, "--role", "viewer"])
	}
}

/** Reads each secret with the new sign-in, in a folder of its own that is gone afterwards. The values go nowhere. */
async function tried(at: At, token: string, wanted: string[]) {
	clearTrials(at.home)
	const folder = trialFolder(at.home)
	const own = { PROTON_PASS_SESSION_DIR: folder, ...KEY_IN_FOLDER, PROTON_PASS_AGENT_REASON: "Projectile Committing tries whether agents can read it" }
	try {
		await passed(at, "Proton Pass doesn't take the new sign-in.", ["login"], undefined, { ...own, PROTON_PASS_PERSONAL_ACCESS_TOKEN: token })
		for (const reference of wanted) await passed(at, `Agents can't read ${reference} with the new sign-in, so the one before stays.`, ["item", "view", reference], undefined, own)
		await pass(at, ["logout"], undefined, own)
	} finally {
		rmSync(folder, { recursive: true, force: true })
	}
}

/** Deletes the sign-ins for agents that this app or its commands made before, all but `stays`. */
async function clear(at: At, stays?: string) {
	const listed = await passed(at, `${stays ? "The new sign-in works, but the" : "The"} ones from before can't be listed, so they weren't deleted.`, ["agent", "list", "--output", "human"])
	const old = [...listed.matchAll(/^\s*- \[[^\]]*\]: (.+) \(expires: [^)]*\)\s*$/gm)].map(([, name]) => name!).filter((name) => OURS.test(name) && name !== stays)
	for (const name of old) await passed(at, `${stays ? "The new sign-in works, but the" : "The"} agent "${name}" from before couldn't be deleted.`, ["agent", "delete", name])
}
