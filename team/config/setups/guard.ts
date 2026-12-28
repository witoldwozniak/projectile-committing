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
export const names = (command: string, folder: string) => touches(command, folder, (word, at, whole) => SURROUNDINGS.test(word) || (!word.includes("\0") && isKept(word, at, whole)))

const SHELL = /^((ba|z|da|k|mk|a|fi)?sh|eval|su|watch|busybox)$/

/** Programs, and commands of Git, that leave alone what they name. */
const LEAVES = /^(ls|ll|cat|head|tail|wc|grep|egrep|fgrep|rg|stat|file|diff|cmp|test|\[|\[\[|echo|printf|which|git (add|blame|commit|diff|grep|log|ls-files|show|status))( |$)/

/** Whether a command may change a file that `isOne` says yes to. */
export const changes = (command: string, folder: string, isOne: (path: string, whole: boolean) => boolean) =>
	touches(command, folder, (word, at, whole) => !word.includes("\0") && isOne(resolve(at, tilde(word)), whole), true)

function touches(command: string, folder: string, hit: (word: string, at: string, whole: boolean) => boolean, changing = false): boolean {
	let at = folder
	return read(command).commands.some(({ words, targets, input }) => {
		const [head, ...rest] = words
		// What another shell is given to run: `sh -c '…'`, `bash <<< '…'`.
		if (words.some(({ text }) => SHELL.test(basename(text)))) {
			const inside = [...rest.map(({ text }) => text).filter((text) => /\s/.test(text)), ...input]
			if (inside.some((text) => text !== command && touches(text, at, hit, changing))) return true
		}
		const leaves = changing && LEAVES.test(words.map(({ text }) => text).join(" "))
		const all = [...(leaves ? [] : rest), ...targets].flatMap(({ text }) => {
			const word = text.replaceAll("\0/.config/", "~/.config/").replaceAll("\0/.local/", "~/.local/")
			// Also behind an option or a name: `--output=…`, `of=…`.
			return word.includes("=") ? [word, word.slice(word.indexOf("=") + 1)] : [word]
		})
		if (head?.text === "cd" && rest[0]?.fixed) {
			at = resolve(at, tilde(rest[0].text))
			return !changing && hit(".", at, false)
		}
		// Taking away or moving a folder takes what is in it.
		const whole = head !== undefined && /^(rm|mv|rsync|chmod|chown)$/.test(basename(head.text))
		if (all.some((word) => word !== "" && hit(word, at, whole))) return true
		// In the folder itself, every command that isn't known to leave things alone may change them.
		return !leaves && words.length > 0 && hit(".", at, false)
	})
}

const tilde = (path: string) => (path === "~" || path.startsWith("~/") ? join(homedir(), path.slice(1)) : path)

/** The path without links, as far as it exists. */
export function real(path: string): string {
	try {
		return realpathSync(path)
	} catch {
		return dirname(path) === path ? path : join(real(dirname(path)), basename(path))
	}
}
