// The user's name and address, as Git knows them. The team's commits carry them.

import { Problem } from "../problem.ts"
import type { At, Row } from "./rows.ts"

const KEYS = { name: "user.name", email: "user.email" }

export interface Author {
	name: string
	email: string
}

/** What Git's settings of this user say. A name or an address that isn't there is empty. */
export async function author(at: Pick<At, "run">): Promise<Author> {
	const read = async (key: string) => {
		const { code, out, errors } = await at.run(["git", "config", "--global", key])
		// 1: it isn't set. Anything else is wrong with the settings.
		if (code !== 0 && code !== 1) throw new Problem(`\`git config --global ${key}\` failed.\n\n${errors.trim()}`)
		return out.trim()
	}
	return { name: await read(KEYS.name), email: await read(KEYS.email) }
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
			shows: "It is saved in Git's settings for all that you do on this computer.",
			fields: [
				{ id: "name", label: "Name", value: name },
				{ id: "email", label: "Email address", value: email },
			],
		}
	},
	async do(at, given) {
		const [name, email] = [given.name?.trim() ?? "", given.email?.trim() ?? ""]
		// Git leaves these characters out of a commit, or takes the value for an option.
		if (!name || /[<>\n]/.test(name) || name.startsWith("-")) throw new Problem("Write your name, without < and >.")
		if (!/^[^\s<>@-][^\s<>@]*@[^\s<>@]+$/.test(email)) throw new Problem("Write an email address, such as you@example.com.")
		for (const [key, value] of [[KEYS.name, name], [KEYS.email, email]] as const) {
			const { code, errors } = await at.run(["git", "config", "--global", "--replace-all", key, value])
			if (code !== 0) throw new Problem(`Git couldn't save it. ${errors.trim()}`)
		}
	},
}
