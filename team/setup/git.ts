// The user's name and address, as Git knows them. The team's commits carry them.

import { mkdirSync } from "node:fs"
import { join } from "node:path"
import { Problem } from "../problem.ts"
import type { At, Row } from "./rows.ts"

const KEYS = { name: "user.name", email: "user.email" }

export interface Author {
	name: string
	email: string
}

/** Where the name for the team alone is, in the format of Git's own settings. Those of the user are only read: what is written
 * there could change who their other commits are by, such as those in the folders of an employer. */
const own = (at: Pick<At, "home">) => join(at.home, "author")

async function read(at: Pick<At, "run">, key: string, from: string[] = []) {
	// From the root folder, so that no project's settings count.
	const { code, out, errors } = await at.run(["git", "-C", "/", "config", ...from, "--get", key])
	// 1: it isn't set. Anything else is wrong with the settings.
	if (code !== 0 && code !== 1) throw new Problem(`Git's settings can't be read (\`git config ${key}\`).\n\n${errors.trim()}`)
	return out.trim()
}

/** Who the team's commits are by: what was saved for the team alone, and otherwise what Git knows, also from files that its
 * settings include. What isn't known is empty. */
export async function author(at: Pick<At, "run" | "read" | "home">): Promise<Author> {
	const of = async (key: string) => (at.read(own(at)) === undefined ? "" : await read(at, key, ["--file", own(at)])) || (await read(at, key))
	return { name: await of(KEYS.name), email: await of(KEYS.email) }
}

export const git: Row = {
	id: "git",
	group: "start",
	title: "Your name and address for Git",
	why: "They stand in every commit of the team, and whoever sees the commits sees them.",
	async check(at) {
		if (!at.computer.which("git")) return { state: "unknown", says: "Git has to be installed first." }
		const { name, email } = await author(at)
		const missing = [...(name ? [] : ["name"]), ...(email ? [] : ["email address"])]
		return {
			state: missing.length > 0 ? "missing" : "there",
			says: missing.length > 0 ? `Git doesn't know your ${missing.join(" and ")} yet.` : `${name} <${email}>`,
			button: "Save",
			shows: "It is saved for the team alone. Git's own settings stay as they are.",
			fields: [
				{ id: "name", label: "Name", value: name },
				{ id: "email", label: "Email address", value: email },
			],
		}
	},
	async do(at, given) {
		const [name, email] = [given.name?.trim() ?? "", given.email?.trim() ?? ""]
		// Git leaves these characters out of a commit, or takes the value for an option.
		if (!name || /[<>\p{Cc}]/u.test(name) || name.startsWith("-")) throw new Problem("Write your name, without < and >.")
		if (!/^[^\s<>@-][^\s<>@]*@[^\s<>@]+$/.test(email)) throw new Problem("Write an email address, such as you@example.com.")
		// Of some names nothing is left in a commit, and then each one fails.
		const tried = await at.run(["git", "-C", "/", "-c", `${KEYS.name}=${name}`, "-c", `${KEYS.email}=${email}`, "var", "GIT_AUTHOR_IDENT"])
		if (tried.code !== 0) throw new Problem(`Git doesn't take that for a name. ${tried.errors.trim()}`)
		mkdirSync(at.home, { recursive: true, mode: 0o700 })
		for (const [key, value] of [[KEYS.name, name], [KEYS.email, email]] as const) {
			const { code, errors } = await at.run(["git", "-C", "/", "config", "--file", own(at), "--replace-all", key, value])
			if (code !== 0) throw new Problem(`Git couldn't save it. ${errors.trim()}`)
		}
	},
}
