// Keeps agents from changing what they are held to: the setup, the sign-ins of the tracker and of Proton Pass, and what
// `direnv` may load. Like the judge, it reads what a command says and is no wall against a program that hides it.

import { existsSync, readdirSync, realpathSync } from "node:fs"
import { homedir } from "node:os"
import { basename, dirname, isAbsolute, join, resolve } from "node:path"
import { FED, HOLE, read, type Simple, type Word } from "./read.ts"
import type { Env } from "./run.ts"

export const WHY = "This belongs to the setup, which only the user changes, on its page in the app."
export const PERHAPS = "It isn't clear from the text whether this touches the setup, which only the user changes. Write the path plainly, without variables, and it doesn't have to be asked for."

/** Certain, or only possible. */
export type Touch = "deny" | "ask"

/** What a program was started with. That of the server holds its sign-ins. */
const SURROUNDINGS = /^\/proc\/.*environ$/
/** Stands for all of those, where a pattern is compared. */
const PROCESSES = ["/proc/self/environ", "/proc/1/environ", "/proc/1/task/1/environ"]
/** As many files of a folder are looked at. One with more counts as having every name. */
const MOST = 2000

/** Paths that are watched over: files, and folders with all that is in them. */
export class Paths {
	readonly #real = new Map<string, string>()
	#files: string[] | undefined
	readonly given: string[]
	/** Without links. */
	readonly paths: string[]

	constructor(
		given: string[],
		readonly home: string,
	) {
		this.given = given
		this.paths = [...new Set(given.map(real))]
	}

	/** Whether a path is one of them or in one, or holds one when `whole` is set. */
	has(path: string, whole: boolean) {
		// The folder is the same for many files, and finding out what is behind a link takes time.
		const folder = dirname(path)
		const at = this.#real.get(folder) ?? real(folder)
		this.#real.set(folder, at)
		const asked = existsSync(path) ? real(path) : join(at, basename(path))
		return this.paths.some((one) => asked === one || asked.startsWith(`${one}/`) || (whole && within(one, asked)))
	}

	/** The files that are in them now, or `undefined` when they are too many. */
	get files(): string[] | undefined {
		this.#files ??= this.paths.filter((path) => existsSync(path)).flatMap((path) => [path, ...inside(path)])
		return this.#files.length > MOST ? undefined : this.#files
	}

	/** Whether a pattern with wildcards or holes fits one of them, by what is there now. */
	fits(pattern: string, whole: boolean): boolean {
		const fitting = expression(pattern)
		const open = pattern.includes(HOLE)
		// What a variable stands for may not be there yet.
		const there = open ? [...this.paths, ...(this.files ?? [])] : (this.files ?? this.paths)
		return there.some((path) => fitting.test(path) || (whole && above(path).some((folder) => fitting.test(folder))))
	}

	tilde(path: string) {
		return path === "~" || path.startsWith("~/") ? join(this.home, path.slice(1)) : path
	}
}

/** What agents may not touch at all. */
export class Kept extends Paths {
	constructor(env: Env = process.env) {
		const home = env.HOME ?? homedir()
		const folders = (set: string | undefined, usual: string) => [...new Set([...(set && isAbsolute(set) ? [set] : []), join(home, usual)])]
		const config = folders(env.XDG_CONFIG_HOME, ".config")
		// The team's own project is in the data folder too, so only the sign-ins there are kept.
		// `direnv` loads what its settings trust, and what stands in its own folder, without asking.
		super([...config.flatMap((folder) => [join(folder, "projectile-committing"), join(folder, "direnv")]), ...["tracker.json", "proton-pass"].map((name) => join(home, ".local/share/projectile-committing", name)), ...folders(env.XDG_DATA_HOME, ".local/share").map((folder) => join(folder, "direnv/allow"))], home)
	}
}

/** Whether a file or folder is one that agents may not touch, or holds one when `whole` is set. */
export function isKept(path: string, folder: string, whole = false, kept = new Kept()): boolean {
	const asked = resolve(folder, kept.tilde(path).replace(/\/\*+$/, "") || "/")
	return SURROUNDINGS.test(asked) || kept.has(asked, whole)
}

/** Whether a command names what agents may not touch. */
export const names = (command: string, folder: string, kept = new Kept()): Touch | undefined => touches(command, folder, kept, false)

/** Whether a command may change one of `files`, or something in it. */
export const changes = (command: string, folder: string, files: string[], home = homedir()) => touches(command, folder, new Paths(files, home), true) !== undefined

const SHELL = /^((ba|z|da|k|mk|a|fi)?sh|eval|su|watch|busybox|trap|env)$/
const CODE = /^(python|pypy|node|nodejs|bun|deno|perl|ruby|php|lua)[\d.]*$/
/** Programs, and commands of Git, that leave alone what they name. */
const LEAVES = /^(ls|ll|cat|head|tail|wc|grep|egrep|fgrep|rg|stat|file|diff|cmp|test|\[|\[\[|echo|printf|which|git (add|blame|commit|diff|grep|log|ls-files|show|status))( |$)/
/** Programs that take what is in a folder when they are given the folder. */
const WHOLE = /^(rm|mv|rsync|chmod|chown)$/
const COPIES = /^(cp|ln|tar|zip|7z|scp|rclone|restic)$/

function touches(command: string, folder: string, paths: Paths, changing: boolean): Touch | undefined {
	const { commands } = read(command)
	/** Where the command is. It can have holes and wildcards in it. */
	let at = folder
	let open = false
	const spoken = (words: Word[]) => words.map(({ text }) => text).join(" ")
	/** What comes out of `find` goes into one of these. */
	const passes = commands.some(({ words }) => /^(xargs|parallel|read)$/.test(basename(words[0]?.text ?? "")) && !(changing && words.slice(1).some((_, index) => LEAVES.test(spoken(words.slice(index + 1))))))

	const hit = (word: Word, whole: boolean): Touch | undefined => {
		// The folders of the user stand for themselves, however they are named.
		const text = paths.tilde(word.text.replaceAll(`${HOLE}/.config/`, "~/.config/").replaceAll(`${HOLE}/.local/`, "~/.local/").replace(new RegExp(`^${HOLE}(?=/\\.(config|local)$)`), whole ? HOLE : "~"))
		if (text === "" || text.includes(FED)) return undefined
		const path = settled(text.startsWith(HOLE) ? `/${text}` : resolve(at, text))
		if (!changing && (SURROUNDINGS.test(path) || (path.startsWith("/proc/") && !word.fixed && PROCESSES.some((one) => expression(path).test(one))))) return "deny"
		if (!open && (word.fixed || !/[*?[{\0]/.test(text))) return paths.has(path, whole) ? "deny" : undefined
		// A name that stands there plainly has to fit, or everything would.
		const known = path.slice(path.startsWith(paths.home) ? paths.home.length : 0).split("/")
		if (path.includes(HOLE) && !known.some((part) => part !== "" && !/[*?[{\0]/.test(part))) return undefined
		return paths.fits(path, whole) ? (path.includes(HOLE) ? "ask" : "deny") : undefined
	}
	const plain = (text: string): Word => ({ text, fixed: true, sure: true })

	const one = ({ words, targets, input, values }: Simple): Touch | undefined => {
		const [head, ...rest] = words
		const name = basename(head?.text ?? "")
		const found: (Touch | undefined)[] = [...targets, ...values].map((word) => hit(word, false))
		// What another shell is given to run: `sh -c '…'`, `bash <<< '…'`.
		if (words.some(({ text }) => SHELL.test(basename(text)))) for (const text of [...rest.map(({ text }) => text).filter((text) => /\s/.test(text)), ...input]) if (text !== command) found.push(touches(text, at, paths, changing))
		if (!changing && CODE.test(name)) for (const text of [...rest.map(({ text }) => text), ...input]) if (paths.given.some((path) => text.includes(path.split("/").slice(-2).join("/")))) found.push("deny")
		if (/^(cd|pushd)$/.test(name)) {
			const to = rest.find(({ text }) => text === "-" || !text.startsWith("-")) ?? plain("~")
			open ||= !to.fixed || to.text === "-"
			at = to.text === "-" ? `/${HOLE}` : to.text.startsWith(HOLE) ? `/${to.text}` : resolve(at, paths.tilde(to.text))
			if (!changing) found.push(hit(plain("."), false))
			return worst(found)
		}
		if (!changing && name === "ps" && surroundings(rest)) found.push("deny")
		if (/^(find|fd|fdfind)$/.test(name)) return worst([...found, search(name, rest), ...(changing ? [] : rest.map((word) => hit(word, false)))])
		const leaves = changing && LEAVES.test(spoken(words))
		if (leaves) return worst(found)
		// Taking away or moving a folder takes what is in it.
		const whole = WHOLE.test(name) || (!changing && COPIES.test(name))
		for (const word of rest) {
			found.push(hit(word, whole))
			// Also behind an option or a name: `--output=…`, `of=…`.
			const value = word.text.indexOf("=")
			if (value >= 0) found.push(hit({ ...word, text: word.text.slice(value + 1) }, whole))
		}
		if (!changing) found.push(searched(name, rest))
		// In the folder itself, every command that isn't known to leave things alone may change them.
		if (words.length > 0) found.push(hit(plain("."), false))
		return worst(found)
	}

	/** `grep -r` and its like read all that is in a folder, some without what is hidden there. */
	const searched = (name: string, rest: Word[]): Touch | undefined => {
		const options = rest.filter(({ text }) => text.startsWith("-")).map(({ text }) => text)
		const given = (short: RegExp, ...long: string[]) => options.some((option) => (option.startsWith("--") ? long.includes(option) : short.test(option)))
		const all = /^[ef]?grep$/.test(name) ? (given(/[rR]/, "--recursive", "--dereference-recursive") ? "hidden" : undefined) : /^(rg|ag|ack)$/.test(name) ? (given(/[u.]/, "--hidden", "--unrestricted") ? "hidden" : "seen") : undefined
		if (!all) return undefined
		const roots = rest.filter(({ text }) => !text.startsWith("-"))
		return worst([...(roots.length < 2 ? [plain(".")] : []), ...roots].map((root) => {
			const found = hit(root, true)
			if (found !== "deny" || all === "hidden" || !root.fixed) return found
			const from = real(resolve(at, paths.tilde(root.text)))
			return paths.paths.some((path) => (within(path, from) && !path.slice(from.length).includes("/.")) || from === path || within(from, path)) ? found : undefined
		}))
	}

	const search = (name: string, rest: Word[]): Touch | undefined => {
		const end = name === "find" ? rest.findIndex(({ text }) => /^[-(!]/.test(text)) : -1
		const roots = name === "find" ? (end < 0 ? rest : rest.slice(0, end)) : rest.filter(({ text }) => !text.startsWith("-")).slice(1)
		const acts = rest.some(({ text }, index) => /^-(delete|fprint|fls)/.test(text) || (/^(-exec|-execdir|-ok|-okdir|-x|-X|--exec|--exec-batch)$/.test(text) && !(changing && LEAVES.test(spoken(rest.slice(index + 1))))))
		if (!acts && !passes) return undefined
		const hidden = name === "find" || rest.some(({ text }) => /^(-\w*[Hu]|--hidden|--unrestricted)/.test(text))
		const patterns = rest.flatMap(({ text }, index) => (/^-(i?name|i?path|i?wholename)$/.test(text) && rest[index + 1] ? [{ path: !text.endsWith("name") || text.endsWith("wholename"), by: expression(rest[index + 1]!.text, true) }] : []))
		return worst(
			(roots.length > 0 ? roots : [plain(".")]).map((root) => {
				const found = hit(root, true)
				if (!found || !root.fixed || open) return found
				const from = real(resolve(at, paths.tilde(root.text)))
				const files = paths.files?.filter((file) => (file === from || within(file, from)) && (hidden || !file.slice(from.length).includes("/.")))
				const taken = files === undefined || files.some((file) => patterns.every(({ path, by }) => by.test(path ? file.slice(from.length) || file : basename(file))))
				return taken ? found : undefined
			}),
		)
	}
	return worst(commands.map(one))
}

const worst = (found: (Touch | undefined)[]): Touch | undefined => (found.includes("deny") ? "deny" : found.includes("ask") ? "ask" : undefined)

/** Whether `ps` is told to show what programs were started with: `ps e`, `ps axeww`. */
function surroundings(words: Word[]) {
	return words.some(({ text }, index) => (/^[a-zA-Z]+$/.test(text) && text.includes("e") && !/^-\w*[oOpCuUtgGsq]$/.test(words[index - 1]?.text ?? "")) || /^-\w*E/.test(text))
}

const within = (path: string, folder: string) => path.startsWith(folder === "/" ? "/" : `${folder}/`)

/** A pattern whose folders in front of the first wildcard or hole are without links. */
function settled(path: string) {
	const first = path.search(/[*?[{\0]/)
	if (first < 0 || path.startsWith("/proc/")) return path
	const end = path.lastIndexOf("/", first)
	return end <= 0 ? path : `${real(path.slice(0, end))}${path.slice(end)}`
}

function above(path: string): string[] {
	return dirname(path) === path ? [] : [dirname(path), ...above(dirname(path))]
}

function inside(folder: string): string[] {
	const found: string[] = []
	const folders = [folder]
	while (folders.length > 0 && found.length <= MOST) {
		const at = folders.pop()!
		try {
			for (const entry of readdirSync(at, { withFileTypes: true })) {
				found.push(join(at, entry.name))
				if (entry.isDirectory()) folders.push(join(at, entry.name))
			}
		} catch (problem) {
			if (!["ENOTDIR", "ENOENT"].includes((problem as NodeJS.ErrnoException).code ?? "")) throw problem
		}
	}
	return found
}

/** A path as the shell takes it, with its wildcards and with holes that can be anything. `free`: as `find` takes it, for
 * which a `*` is also a `/` or a dot. */
function expression(pattern: string, free = false): RegExp {
	let made = ""
	let braces = 0
	for (let at = 0; at < pattern.length; at++) {
		const char = pattern[at]!
		// The shell leaves out what is hidden, unless the dot is written.
		const first = !free && pattern[at - 1] === "/" ? "(?!\\.)" : ""
		const set = char === "[" ? /^\[([!^]?)(\]?[^\]/]*)\]/.exec(pattern.slice(at)) : null
		if (char === HOLE) made += ".*"
		else if (pattern.startsWith("**/", at) && !free) (made += "(?:[^/]+/)*"), (at += 2)
		else if (char === "*") made += free ? ".*" : `${first}[^/]*`
		else if (char === "?") made += `${first}[^/]`
		else if (set) (made += `${first}[${set[1] ? "^" : ""}${set[2]!.replace(/[\\\]^]/g, "\\$&")}]`), (at += set[0].length - 1)
		else if (char === "{" && !free && pattern.indexOf("}", at) > 0) (made += "(?:"), braces++
		else if (char === "," && braces > 0) made += "|"
		else if (char === "}" && braces > 0) (made += ")"), braces--
		else made += char.replace(/[.+^$()|[\]{}\\*?]/, "\\$&")
	}
	return new RegExp(`^${made}${")".repeat(braces)}$`, `s${free ? "i" : ""}`)
}

/** The path without links, as far as it exists. */
export function real(path: string): string {
	try {
		return realpathSync(path)
	} catch {
		return dirname(path) === path ? path : join(real(dirname(path)), basename(path))
	}
}
