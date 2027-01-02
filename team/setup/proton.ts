// What the rows about accounts have in common: `pass-cli` with the user's own sign-in, and the team's server.
//
// Whatever is secret goes to `pass-cli` over its input or in a variable of its own, and never on its command line. No word of a
// program or a service is passed on with a token in it.

import { join } from "node:path"
import { Problem } from "../problem.ts"
import type { At, How } from "./rows.ts"

export const PASS = "pass-cli"
/** How long Proton Pass may take to answer. */
const PASS_MS = 30_000
/** How long GitHub and the team's server may take. */
export const ANSWER_MS = 15_000

/** What the last click found out. */
interface Known {
	signedIn?: boolean
	/** Proton wants a second password, and `pass-cli` asks for that only in a terminal. */
	extra?: boolean
	/** The token that was there before still opens what it opened. */
	replaced?: boolean
}
const known = new WeakMap<At, Known>()
export const knows = (at: At) => known.get(at) ?? known.set(at, {}).get(at)!

/** Without a token of GitHub or of agents in it: whoever is given one can repeat it when something goes wrong. */
export const hidden = (words: string) => words.replace(/github_pat_\w*|pst_[^\s"'\\,]*/g, "[hidden]")
/** What a program said about why it failed, without addresses: a page to sign in on is for the user alone. It is cut last, so
 * that no half of something hidden is left. */
export const said = (errors: string) => hidden(errors).trim().replace(/https?:\/\/\S+/g, "(an address)").slice(-600)

export const pass = (at: At, args: string[], input?: string, env?: How["env"]) => at.run([PASS, ...args], undefined, { input, env, limit: PASS_MS })

/** The answer of `pass-cli`, or a {@link Problem} that begins with `what`. */
export async function passed(at: At, what: string, args: string[], input?: string, env?: How["env"]) {
	const { code, out, errors } = await pass(at, args, input, env)
	if (code !== 0) throw new Problem(`${what} ${said(errors) || "Proton Pass didn't say why."}`)
	return out
}

/** The names in a list of `pass-cli`. */
export function names(out: string, of: "vaults" | "items", key: "name" | "title") {
	try {
		const found = JSON.parse(out)
		const all = (Array.isArray(found) ? found : found[of]).map((one: Record<string, unknown>) => one[key])
		if (all.every((name: unknown) => typeof name === "string")) return all as string[]
	} catch {}
	throw new Problem(`This app doesn't understand how pass-cli lists ${of}, so nothing was changed. Is pass-cli newer than the app?`)
}

/** The vault for the team's own sign-ins. It is made when it isn't there. */
export const USUAL = "Agents"

/** Where a token is kept: `pass://vault/item/field`. */
export interface Place {
	vault: string
	item: string
	field: string
}

/** Puts it where the start reads it. One that was there keeps its item, under another name. Returns whether there was one. */
export async function save(at: At, token: string, { vault, item, field }: Place, note: string) {
	const vaults = names(await passed(at, "Your vaults can't be listed.", ["vault", "list", "--output", "json"]), "vaults", "name")
	if (!vaults.includes(vault)) {
		// Another one is the user's choice, and it may stand there by its ID.
		if (vault !== USUAL) throw new Problem(`You have no vault called ${vault} at Proton Pass, where the token is to be saved.`)
		await passed(at, `The vault ${vault} can't be made.`, ["vault", "create", "--name", vault])
	}
	const items = names(await passed(at, `The vault ${vault} can't be read.`, ["item", "list", `--vault-name=${vault}`, "--output", "json"]), "items", "title")
	const had = items.filter((title) => title === item).length
	if (had > 1) throw new Problem(`The vault ${vault} has several items called ${item}. Rename all but one in Proton Pass, then try again.`)
	const rename = (from: string, to: string) =>
		passed(at, `The old item can't be renamed.`, ["item", "update", `--vault-name=${vault}`, `--item-title=${from}`, `--field=title=${to}`])
	const old = `${item}, replaced ${new Date().toISOString().slice(0, 19).replace("T", " ")}`
	if (had) await rename(item, old)
	try {
		const made = { title: item, note, extra_fields: [{ kind: "hidden", title: field, value: token }] }
		await passed(at, "Proton Pass didn't save the token.", ["item", "create", "note", `--vault-name=${vault}`, "--from-template", "-"], JSON.stringify(made))
	} catch (problem) {
		// The next start would find none.
		if (had)
			await rename(old, item).catch(() => {
				throw new Problem(`${(problem as Error).message}\n\nThe token that was there is called "${old}" in the vault ${vault} now. Name it ${item} again in Proton Pass: the start looks for that name.`)
			})
		throw problem
	}
	return had > 0
}

/** Makes sure that what {@link save} saved can be read by the start. */
export async function reread(at: At, token: string, { vault, item, field }: Place) {
	const kept = await passed(at, "The token was saved, but can't be read again.", ["item", "view", `pass://${vault}/${item}/${field}`])
	if (kept.trim() !== token) throw new Problem(`The token was saved, but ${item} in the vault ${vault} holds something else. Look at it in Proton Pass.`)
}

/** The team's server didn't do it. `why` is in its own words. They can repeat what it was asked, so nobody may say them who gave
 * it a secret. */
export class Refused extends Problem {
	constructor(status: number, readonly why: string | undefined) {
		super(`The team's server answered ${status}.`)
	}
}

/** Asks the team's server. */
export async function request<T>(at: At, method: string, path: string, body?: object, limit = ANSWER_MS): Promise<T> {
	const { url, password } = at.server!
	const query = new URLSearchParams({ "location[directory]": join(at.home, "project") })
	const response = await at.fetch(`${url}/api/${path}?${query}`, {
		method,
		redirect: "error",
		signal: AbortSignal.timeout(limit),
		headers: { authorization: `Basic ${btoa(`opencode:${password}`)}`, ...(body && { "content-type": "application/json" }) },
		body: body && JSON.stringify(body),
	})
	if (!response.ok) {
		const { type, message } = ((await response.json().catch(() => undefined)) ?? {}) as { type?: string; message?: string }
		throw new Refused(response.status, type === "refused" ? message : undefined)
	}
	return (response.status === 204 ? undefined : await response.json()) as T
}

/** The same, for a list, or with `input` for a call of a plugin. */
export const server = <T>(at: At, path: string, input?: object, limit?: number) => request<T>(at, input ? "POST" : "GET", path, input && { input }, limit)

/** The calls of the plugin for setups. */
export const RPC = "rpc/projectile-committing.setups"
