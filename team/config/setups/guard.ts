// Keeps agents from changing what they are held to: the setup, the sign-ins of the tracker and of Proton Pass, and what
// `direnv` may load. Like the judge, it reads what a command says and is no wall against a program that hides it.

import { existsSync, readdirSync, realpathSync } from "node:fs"
import { homedir, tmpdir } from "node:os"
import { basename, dirname, isAbsolute, join, resolve } from "node:path"
import { FED, HOLE, read, type Simple, type Word } from "./read.ts"
import type { Env } from "./run.ts"
import { PREFIX } from "./shells.ts"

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

/** What agents need of the program's own data (`~/.local/share/projectile-committing`): the team works on its project
 * there, and OpenCode puts worktrees, folders for threads without a project, and long outputs there and names them. */
export const NEEDED = ["project", ...["worktree", "scratch", "shell", "tool-output"].map((name) => `data/opencode/${name}`)]

/** Paths that are watched over: files, and folders with all that is in them. */
export class Paths {
	readonly #real = new Map<string, string>()
	#files: string[] | undefined
	readonly given: string[]
	/** Without links. */
	readonly paths: string[]
	/** Folders in them that are free. */
	readonly free: string[]

	constructor(
		given: string[],
		readonly home: string,
		free: string[] = [],
		/** Files in them that a name behind a variable stands for: `$F/setups.json`. */
		readonly telling: string[] = [],
	) {
		this.given = given
		this.paths = [...new Set(given.map(real))]
		this.free = [...new Set(free.map(real))]
	}

	/** Whether a path is one of them or in one, or holds one that is there when `whole` is set. */
	has(path: string, whole: boolean) {
		// The folder is the same for many files, and finding out what is behind a link takes time.
		const folder = dirname(path)
		const at = this.#real.get(folder) ?? real(folder)
		this.#real.set(folder, at)
		const asked = existsSync(path) ? real(path) : join(at, basename(path))
		if (this.isFree(asked)) return false
		return this.paths.some((one) => asked === one || asked.startsWith(`${one}/`) || (whole && within(one, asked) && existsSync(one)))
	}

	/** The files that are in them now, or `undefined` when they are too many. */
	get files(): string[] | undefined {
		this.#files ??= this.paths.filter((path) => existsSync(path)).flatMap((path) => [path, ...inside(path, this.free)])
		return this.#files.length > MOST ? undefined : this.#files
	}

	isFree(path: string) {
		return this.free.some((one) => path === one || path.startsWith(`${one}/`))
	}

	/** Whether a pattern with wildcards or holes fits one of them, or something in one. */
	fits(pattern: string, whole: boolean): boolean {
		const open = pattern.includes(HOLE)
		// Its beginnings, down to the one that is all of it: what is in a folder doesn't have to be there yet.
		const parts = pattern.split("/")
		const beginnings = parts.map((_, at) => parts.slice(0, at + 1).join("/")).slice(1)
		// Without this, `$X/a` would begin with everything.
		const plain = beginnings.filter((one) => one === pattern || !open || !/[*?[{\0]/.test(basename(one)))
		const fitting = plain.map((one) => expression(one))
		const all = open ? [...this.paths, ...this.telling] : this.paths.filter((path) => existsSync(path))
		const free = this.free.some((one) => beginnings.some((beginning) => basename(beginning) === basename(one) && expression(beginning).test(one)))
		if (!free && all.some((path) => fitting.some((one) => one.test(path)))) return true
		// Two stars stand for any number of folders, so only the files themselves tell.
		if (pattern.includes("**") && (!this.files || this.files.some((file) => fitting.at(-1)!.test(file)))) return true
		return whole && all.some((path) => above(path).some((folder) => fitting.at(-1)!.test(folder)))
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
		const own = (folders: string[]) => folders.map((folder) => join(folder, "projectile-committing"))
		const data = join(home, ".local/share/projectile-committing")
		// The display's browser keeps the user's sign-ins in the state folder. `direnv` loads what its settings trust, and
		// what stands in its own folder, without asking.
		const state = own(folders(env.XDG_STATE_HOME, ".local/state"))
		const direnv = [...config.map((folder) => join(folder, "direnv")), ...folders(env.XDG_DATA_HOME, ".local/share").map((folder) => join(folder, "direnv/allow"))]
		super(
			[...own(config), data, ...state, ...direnv, ...signIns(env, folders), ...readdirSync(tmpdir()).filter((name) => name.startsWith(PREFIX)).map((name) => join(tmpdir(), name))],
			home,
			NEEDED.map((name) => join(data, name)),
			[...own(config).map((folder) => join(folder, "setups.json")), join(data, "tracker.json"), ...config.map((folder) => join(folder, "direnv/direnv.toml"))],
		)
	}
}

/** Where OpenCode writes down how to sign in to its server, and the sign-ins that it keeps
 * (packages/cli/src/services/service-config.ts and database-path.ts there). The names have the channel in them. */
function signIns(env: Env, folders: (set: string | undefined, usual: string) => string[]): string[] {
	const config = [...folders(env.XDG_CONFIG_HOME, ".config").map((folder) => join(folder, "opencode")), ...(env.OPENCODE_CONFIG_DIR ? [env.OPENCODE_CONFIG_DIR] : [])]
	const data = folders(env.XDG_DATA_HOME, ".local/share").map((folder) => join(folder, "opencode"))
	const there = (folder: string, name: RegExp) => (existsSync(folder) ? readdirSync(folder).filter((one) => name.test(one)).map((one) => join(folder, one)) : [])
	return [
		...folders(env.XDG_STATE_HOME, ".local/state").map((folder) => join(folder, "opencode")),
		...config.flatMap((folder) => [join(folder, "service.json"), ...there(folder, /^service.*\.json/)]),
		...data.flatMap((folder) => [join(folder, "auth.json"), join(folder, "opencode.db"), ...there(folder, /^opencode.*\.db/)]),
	]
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

/** What Git and the harnesses of agents run or follow in a project without a question: hooks, plugins, settings and skills. */
const GUARDED = [".git", ".opencode", ".claude", ".agents", "opencode.json", "opencode.jsonc"]

/** Whether a command writes to one of those, in `folder` or above it as far as `home`, the project's main checkout. Whoever is
 * allowed to run it always may still have to be asked, because the rule for that goes by how a command begins. */
export function writesGuarded(command: string, folder: string, home: string, user = homedir()) {
	const folders = [...new Set([folder, ...above(folder).filter((one) => one === home || within(one, home)), home])]
	return touches(command, folder, new Paths(folders.flatMap((one) => GUARDED.map((name) => join(one, name))), user), "writes") !== undefined
}

/** Whether a command only reads what it names. */
const READS = /^(less|more|jq|yq|g?awk|sort|uniq|cut|tr|tree|du|od|xxd|hexdump|nl|tac|column|realpath|readlink|basename|dirname|cd|\w+sum|git -C \S+ (blame|diff|grep|log|ls-files|show|status))( |$)/
const onlyReads = (words: Word[], spoken: string) => LEAVES.test(spoken) || (READS.test(spoken) && !words.some(({ text }) => /^(-i|--in-place|-o|--output)/.test(text))) || (/^sed( |$)/.test(spoken) && !words.some(({ text }) => /^(-[a-zA-Z]*i|--in-place)/.test(text)))

const PLACES = "(\\.(git|opencode|claude|agents)(?![\\w-])|opencode\\.jsonc?\\b)"
const NAMED = new RegExp(`(^|[^\\w.-])${PLACES}`)
/** `sed` writes to what stands behind its command `w`. */
const SED_WRITES = new RegExp(`(^|[^a-zA-Z])[wW]\\s*[^\\s;]*${PLACES}`)

/** Whether a program that is written into the command itself names such a place: that of `awk`, `sed -n 'w …'` or `python -c`. What it does
 * there isn't read, so naming one is enough. A plain path is a file that it is given, which is looked at elsewhere. */
function programNames(name: string, words: Word[], input: string[]) {
	const programs = [...words.map(({ text }) => text).filter((text) => /[\s"'(){};|>]/.test(text)), ...input]
	if (/^g?sed$/.test(name)) return words.some(({ text }) => SED_WRITES.test(text))
	return (CODE.test(name) || /^[gmn]?awk$/.test(name)) && programs.some((text) => NAMED.test(text))
}

const SHELL = /^((ba|z|da|k|mk|a|fi)?sh|eval|su|watch|busybox|trap|env)$/
const CODE = /^(python|pypy|node|nodejs|bun|deno|perl|ruby|php|lua)[\d.]*$/
/** Programs, and commands of Git, that leave alone what they name. */
const LEAVES = /^(ls|ll|cat|head|tail|wc|grep|egrep|fgrep|rg|stat|file|diff|cmp|test|\[|\[\[|echo|printf|which|git (add|blame|commit|diff|grep|log|ls-files|show|status))( |$)/
/** Programs that hand a folder with all that is in it to what they start. */
const CONTAINERS = /^(podman|docker|nerdctl|buildah)$/
/** Programs that take what is in a folder when they are given the folder. */
const WHOLE = /^(rm|mv|rsync|chmod|chown)$/
/** Programs that write only to the place that they are given last. */
const COPIES_TO = /^(cp|ln|install|rsync|scp)$/
const COPIES = /^(cp|ln|tar|zip|7z|scp|rclone|restic)$/

/** `changing`: only what may change them counts. `"writes"`: what only reads there doesn't, and neither does a copy from there or a
 * variable for one command. */
function touches(command: string, folder: string, paths: Paths, changing: boolean | "writes"): Touch | undefined {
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
		const found: (Touch | undefined)[] = [...targets, ...(changing === "writes" && words.length > 0 ? [] : values)].map((word) => hit(word, false))
		// What another shell is given to run: `sh -c '…'`, `bash <<< '…'`.
		if (words.some(({ text }) => SHELL.test(basename(text)))) for (const text of [...rest.map(({ text }) => text).filter((text) => /\s/.test(text)), ...input]) if (text !== command) found.push(touches(text, at, paths, changing))
		if (!changing && CODE.test(name)) for (const text of [...rest.map(({ text }) => text), ...input]) if (paths.given.some((path) => mentions(text, path, paths.free))) found.push("deny")
		if (/^(cd|pushd)$/.test(name)) {
			const to = rest.find(({ text }) => text === "-" || !text.startsWith("-")) ?? plain("~")
			open ||= !to.fixed || to.text === "-"
			at = to.text === "-" ? `/${HOLE}` : to.text.startsWith(HOLE) ? `/${to.text}` : resolve(at, paths.tilde(to.text))
			if (!changing) found.push(hit(plain("."), false))
			return worst(found)
		}
		if (!changing && name === "ps" && surroundings(rest)) found.push("deny")
		if (/^(find|fd|fdfind)$/.test(name)) return worst([...found, search(name, rest), ...(changing ? [] : rest.map((word) => hit(word, false)))])
		if (changing === "writes" && programNames(name, rest, input)) found.push("deny")
		const leaves = changing && (changing === "writes" ? onlyReads(rest, spoken(words)) : LEAVES.test(spoken(words)))
		if (leaves) return worst(found)
		if (changing === "writes" && COPIES_TO.test(name)) {
			for (const word of destinations(rest)) found.push(hit(word, false))
			return worst(found)
		}
		// Taking away or moving a folder takes what is in it.
		const whole = WHOLE.test(name) || (!changing && COPIES.test(name))
		for (const word of rest) {
			found.push(hit(word, whole))
			// Also behind an option or a name: `--output=…`, `of=…`, `UNIX-CONNECT:…`. And a folder that a container gets: `-v …:/x`.
			const value = word.text.indexOf("=")
			if (value >= 0) found.push(hit({ ...word, text: word.text.slice(value + 1) }, whole))
			const parts = word.text.split(/[=:,]/)
			if (parts.length > 1) for (const text of parts) if (/^~|\//.test(text) && !/\s/.test(text)) found.push(hit({ ...word, text }, whole || (!changing && CONTAINERS.test(name))))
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

/** Where a copy goes: the last place, or the one behind `-t`. */
function destinations(words: Word[]): Word[] {
	const named = words.flatMap((word, at) => {
		if (/^(-\w*t|--target-directory)$/.test(word.text)) return words[at + 1] ? [words[at + 1]!] : []
		const [, folder] = /^(?:--target-directory=|-t)(.+)$/s.exec(word.text) ?? []
		return folder ? [{ ...word, text: folder }] : []
	})
	const last = words.findLast(({ text }) => !text.startsWith("-"))
	return [...named, ...(last ? [last] : [])]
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

/** Whether code names a folder by its last two parts, and nothing in it that is free. */
function mentions(text: string, path: string, free: string[]) {
	const name = path.split("/").slice(-2).join("/")
	const others = free.map(real).filter((one) => one.startsWith(`${real(path)}/`)).map((one) => one.slice(real(path).length))
	return text.split(name).slice(1).some((rest) => !others.some((one) => rest.startsWith(one) && !/^[\w-]/.test(rest.slice(one.length))))
}

function inside(folder: string, without: string[]): string[] {
	const found: string[] = []
	const folders = [folder]
	while (folders.length > 0 && found.length <= MOST) {
		const at = folders.pop()!
		try {
			for (const entry of readdirSync(at, { withFileTypes: true })) {
				if (without.includes(join(at, entry.name))) continue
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
