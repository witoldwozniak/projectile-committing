// Keeps agents from changing what they are held to: the setup, the sign-ins of the tracker and of Proton Pass, and what
// `direnv` may load. Like the judge, it reads what a command says and is no wall against a program that hides it.

import { realpathSync } from "node:fs"
import { homedir } from "node:os"
import { basename, dirname, isAbsolute, join, resolve } from "node:path"
import { read } from "./read.ts"
import { passFolder } from "./secrets.ts"
import { configFolder, dataFolder } from "./setup.ts"

const data = () => (process.env.XDG_DATA_HOME && isAbsolute(process.env.XDG_DATA_HOME) ? process.env.XDG_DATA_HOME : join(homedir(), ".local/share"))

const kept = () => [configFolder(), join(dataFolder(), "tracker.json"), passFolder(), join(data(), "direnv/allow")]

export const WHY = "This belongs to the setup, which only the user changes, on its page in the app."

/** What a program was started with. That of the server holds its sign-ins. */
const SURROUNDINGS = /^\/proc\/.*environ$/

/** Whether a file or folder is one that agents may not touch, or holds one when `whole` is set. */
export function isKept(path: string, folder: string, whole = false): boolean {
	if (SURROUNDINGS.test(path)) return true
	const asked = real(resolve(folder, tilde(path).replace(/\/\*+$/, "")))
	return kept().some((one) => {
		const at = real(one)
		return asked === at || asked.startsWith(`${at}/`) || (whole && at.startsWith(asked === "/" ? "/" : `${asked}/`))
	})
}

/** Whether a command names one of them. */
export function names(command: string, folder: string): boolean {
	let at = folder
	return read(command).commands.some(({ words, targets }) => {
		const [head, ...rest] = words
		const all = [...rest, ...targets].flatMap(({ text }) => {
			const word = text.replaceAll("\0/.config/", "~/.config/").replaceAll("\0/.local/", "~/.local/")
			// Also behind an option or a name: `--output=…`, `of=…`.
			return word.includes("=") ? [word, word.slice(word.indexOf("=") + 1)] : [word]
		})
		if (head?.text === "cd" && rest[0]?.fixed) at = resolve(at, tilde(rest[0].text))
		// Taking away or moving a folder takes what is in it.
		const whole = head !== undefined && /^(rm|mv|rsync|chmod|chown)$/.test(basename(head.text))
		return all.some((word) => word !== "" && (SURROUNDINGS.test(word) || (!word.includes("\0") && isKept(word, at, whole)))) || isKept(".", at)
	})
}

const tilde = (path: string) => (path === "~" || path.startsWith("~/") ? join(homedir(), path.slice(1)) : path)

/** The path without links, as far as it exists. */
function real(path: string): string {
	try {
		return realpathSync(path)
	} catch {
		return dirname(path) === path ? path : join(real(dirname(path)), basename(path))
	}
}
