// The files that a web page of the project gets: those in the project's folder that agents may read. The page has no way to
// the network, but whoever looks at it or takes a picture of it sees what it got.

import { type FileHandle, constants, open, readlink, realpath } from "node:fs/promises"
import { relative } from "node:path"
import { denied, match, type Rule } from "../setups/denied.ts"
import { inside, isIn } from "./files.ts"
import { Refusal } from "./layout.ts"

/** A page that needs more than this is not one to look at here. */
const LARGEST = 32 * 1024 * 1024

/** What a page without scripts can show. It has no use for anything else, so nothing else is handed out, whatever its name. */
const SHOWS = /\.(html?|css|svg|png|jpe?g|gif|webp|avif|bmp|ico|woff2?|ttf|otf|mp4|webm|mp3|m4a|ogg|wav)$/i
/** Words in the names of folders that hold secrets. "tokens" isn't one: a design has its colors in there. */
const SECRET = new Set(
	"env password passwords passwd pwd secret secrets credential credentials kubeconfig htpasswd wallet serviceaccount pem key keys keystore dump".split(" "),
)
/** The same for files that can be shown. "password-reset.html" is a page like any other. */
const LISTS = new Set(["passwords", "secrets", "credentials"])

/** Whether a file or a folder is named like something that holds a secret. A page can't ask, so in doubt it gets nothing. */
function secret(name: string, last: boolean) {
	if (name.startsWith(".")) return true
	// "clientSecret" and "client_secret" are the same two words.
	const words = name.replace(/([a-z0-9])([A-Z])/g, "$1 $2").toLowerCase().split(/[^a-z0-9]+/)
	return words.some((word, at) => (last ? LISTS.has(word) : SECRET.has(word) || SECRET.has(word + (words[at + 1] ?? ""))))
}

/** Whether these rules let an agent read anything. */
function reads(rules: readonly Rule[]) {
	const about = rules.filter(({ action }) => match("read", action))
	const all = about.findLastIndex(({ resource }) => /^\*+$/.test(resource))
	return about.slice(Math.max(all, 0)).some(({ effect }) => effect !== "deny")
}

/** The content of `path`, or the reason why the page doesn't get it. `rules` has those of each agent. */
export async function beside(directory: string, path: string, rules: () => Promise<readonly (readonly Rule[])[]>): Promise<Uint8Array> {
	if (process.platform !== "linux") throw new Refusal("Files beside a page are given only by a server on Linux: only there it can tell which file it opened.")
	const root = await realpath(directory)
	const asked = await inside(directory, path)
	// It waits for nothing, such as a pipe that somebody put there after the look above.
	const file = await open(`${directory}/${asked}`, constants.O_RDONLY | constants.O_NONBLOCK)
	try {
		return await read(file, root, path, asked, rules)
	} finally {
		await file.close()
	}
}

async function read(file: FileHandle, root: string, path: string, asked: string, rules: () => Promise<readonly (readonly Rule[])[]>) {
	// Which file this is in the end. What has the name can be another one a moment later, and this can't.
	// Its path is only compared, because looking it up would be another moment again.
	const real = await readlink(`/proc/self/fd/${file.fd}`)
	if (!isIn(root, real)) throw new Refusal(`${JSON.stringify(path)} is outside the project.`)
	const own = relative(root, real)
	const names = new Set([path, asked, own])
	const no = () => new Refusal(`A page doesn't get ${JSON.stringify(path)}: agents may not read it, or its name says that it holds a secret.`)
	if (![...names].every((name) => SHOWS.test(name))) throw new Refusal(`A page doesn't get ${JSON.stringify(path)}: it gets pages, styles, pictures, fonts, sound and films only.`)
	for (const name of names) if (name.split("/").some((part, at, all) => secret(part, at === all.length - 1))) throw no()
	// An agent that reads nothing at all, such as the one that writes titles, says nothing about this file.
	const every = (await rules()).filter(reads)
	if (every.length === 0) throw new Refusal("No agent may read files here, or their rules aren't known. So a page gets nothing.")
	// OpenCode compares a file of the project by its name in there. A rule that names it by its full path counts here too.
	const full = [...names].map((name) => `${root}/${name}`)
	// Where an agent has to ask, nobody would be asked for a page.
	const strict = (rules: readonly Rule[]) => rules.map((rule) => (rule.effect === "ask" ? { ...rule, effect: "deny" as const } : rule))
	const forbids = (every: readonly Rule[], rules = strict(every)) =>
		denied(rules, { action: "read", resources: [...names] }) || denied(rules.filter(({ resource }) => resource.startsWith("/")), { action: "read", resources: full })
	if (every.some((rules) => forbids(rules))) throw no()

	const is = await file.stat()
	if (!is.isFile()) throw new Refusal(`${JSON.stringify(path)} is not a file, once it was open.`)
	if (is.size > LARGEST) throw new Refusal(`${JSON.stringify(path)} is too large for a page here.`)
	return file.readFile()
}
