// The files that a web page of the project gets: those in the project's folder that agents may read. The page has no way to
// the network, but whoever looks at it or takes a picture of it sees what it got.

import { type FileHandle, constants, open, realpath } from "node:fs/promises"
import { denied, match, type Rule } from "../setups/denied.ts"
import { inside } from "./files.ts"
import { Refusal } from "./layout.ts"

/** A page that needs more than this is not one to look at here. */
const LARGEST = 32 * 1024 * 1024

/** Names of files that hold secrets. Agents ask before they read some of these, and a page can't ask. */
const SECRET = /^(\..*|.*\.env(\..*)?|id_(rsa|dsa|ecdsa|ed25519)|credentials(\..*)?|secrets?(\..*)?|.*\.(pem|key|pfx|p12|kdbx|keystore|jks))$/i

/** Whether these rules let an agent read anything. */
function reads(rules: readonly Rule[]) {
	const about = rules.filter(({ action }) => match("read", action))
	const all = about.findLastIndex(({ resource }) => /^\*+$/.test(resource))
	return about.slice(Math.max(all, 0)).some(({ effect }) => effect !== "deny")
}

/** The content of `path`, or the reason why the page doesn't get it. `rules` has those of each agent. */
export async function beside(directory: string, path: string, rules: () => Promise<readonly (readonly Rule[])[]>): Promise<Uint8Array> {
	const root = await realpath(directory)
	const asked = await inside(directory, path)
	// Where it leads in the end, so a link with a harmless name is no way to another file.
	const real = await realpath(`${directory}/${asked}`)
	const own = await inside(root, real)
	const names = new Set([path, asked, own])
	const no = () => new Refusal(`A page doesn't get ${JSON.stringify(path)}: agents may not read it, or its name says that it holds a secret.`)
	for (const name of names) if (name.split("/").some((part) => SECRET.test(part))) throw no()
	// An agent that reads nothing at all, such as the one that writes titles, says nothing about this file.
	const every = (await rules()).filter(reads)
	if (every.length === 0) throw new Refusal("No agent may read files here, or their rules aren't known. So a page gets nothing.")
	// OpenCode compares a file of the project by its name in there. A rule that names it by its full path counts here too.
	const full = [...names].map((name) => `${root}/${name}`)
	const forbids = (rules: readonly Rule[]) =>
		denied(rules, { action: "read", resources: [...names] }) || denied(rules.filter(({ resource }) => resource.startsWith("/")), { action: "read", resources: full })
	if (every.some(forbids)) throw no()

	let file: FileHandle | undefined
	try {
		// A link that somebody puts there after the look above isn't followed.
		file = await open(real, constants.O_RDONLY | constants.O_NOFOLLOW)
		const { size } = await file.stat()
		if (size > LARGEST) throw new Refusal(`${JSON.stringify(path)} is too large for a page here.`)
		return await file.readFile()
	} finally {
		await file?.close()
	}
}
