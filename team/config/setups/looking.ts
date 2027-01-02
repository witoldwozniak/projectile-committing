// What "only looks" means for a command: which options it may have, and where it may run. The lists are in `known.json` for
// the tools with a limit, and in `reads.json` for the shell's everyday programs. They name what is allowed. What they don't
// name doesn't count as looking, and is then judged like any other command.

import { existsSync, lstatSync, readFileSync, statSync } from "node:fs"
import { homedir } from "node:os"
import { basename, dirname, isAbsolute, join, resolve } from "node:path"
import { real } from "./guard.ts"
import { patience } from "./patience.ts"
import type { Word } from "./read.ts"
import type { Step } from "./walk.ts"

/** What may stand behind the words that begin a command. */
export interface Allowed {
	/** Its options. `-n=` has a value, joined or as the next word, `-M*` only a joined one, `-a=b` is that value and
	 * no other, and `-#` is a number. `@log` stands for
	 * the group `log` of the tool. */
	options?: string[]
	/** At most so many words that aren't options or their values. */
	upto?: number
	/** What each of these words has to fit. */
	word?: string
	/** Nothing that only running it would tell matters, because no option of it writes, runs something or leads elsewhere. */
	unknown?: boolean
	/** A variable may stand there that the script itself sets, and only to plain words. */
	sets?: boolean
}

/** Whether all of `words` are allowed. */
export function allowed(words: Word[], { options = [], upto = Number.POSITIVE_INFINITY, word: fits, unknown }: Allowed, groups: Record<string, string[]> = {}): boolean {
	const all = options.flatMap((option) => (option.startsWith("@") ? groups[option.slice(1)]! : [option]))
	const flags = new Set(all.filter((option) => !/[=*]$/.test(option)))
	const valued = new Set(all.filter((option) => option.endsWith("=")).map((option) => option.slice(0, -1)))
	const joined = new Set(all.filter((option) => option.endsWith("*")).map((option) => option.slice(0, -1)))
	const spoken: Word[] = []
	/** The word before is an option that takes this one. */
	let takes = false
	let ended = false
	for (const word of words) {
		const { text } = word
		if (!word.fixed && !unknown) return false
		if (!text.startsWith("-") || text === "-") {
			if (!takes || ended) spoken.push(word)
			takes = false
			continue
		}
		// Some programs go on taking options behind it.
		if (ended) return false
		takes = false
		if (text === "--") {
			ended = true
			continue
		}
		if (flags.has(text)) continue
		if (text.startsWith("--")) {
			const at = text.indexOf("=")
			const name = at < 0 ? text : text.slice(0, at)
			if (!flags.has(name) && !valued.has(name)) return false
			takes = at < 0 && valued.has(name)
			continue
		}
		if (flags.has("-#") && /^-\d+$/.test(text)) continue
		// Several in one: `-sb`.
		for (let at = 1; at < text.length; at++) {
			const name = `-${text[at]}`
			if (joined.has(name)) break
			if (valued.has(name)) {
				takes = at === text.length - 1
				break
			}
			if (!flags.has(name)) return false
		}
	}
	return spoken.length <= upto && (fits === undefined || spoken.every(({ text }) => new RegExp(fits).test(text)))
}

/** Where a command of an agent runs. */
export interface Where {
	/** The folder of the thread, whose repository is the project's own. */
	directory: string
	/** Another folder that the agent named for it. */
	workdir?: string
}

export const folderOf = ({ directory, workdir }: Where) => (workdir === undefined ? directory : resolve(directory, tilde(workdir)))

/** What surrounds the commands in one script. */
export interface Around {
	/** Nothing in it changes what a program reads beside its words. */
	plain: boolean
	/** Every folder in which one of its commands can run, or `undefined` when that isn't known. */
	folders?: string[]
	/** All of its text. */
	source?: string
	/** What was found out about a folder's repository, for as long as this command is judged. */
	repositories?: Map<string, boolean>
}

/** Where `to` leads from `folder`, or `undefined` when that isn't certain: the shell and a program go different ways behind a link,
 * and what a `~` means hangs on how it is quoted. */
export function into(folder: string, to: string): string | undefined {
	if (to.startsWith("~")) return undefined
	const byText = resolve(folder, to)
	if (!to.split("/").includes("..")) return byText
	let at = isAbsolute(to) ? "/" : real(folder)
	for (const part of to.split("/")) at = part === ".." ? dirname(at) : real(join(at, part))
	return at === real(byText) ? byText : undefined
}

const PLAIN = "[A-Za-z0-9_./:@#%,+][A-Za-z0-9_./:@#%,+-]*"
/** As many ways to fill in the variables are looked at. */
const WAYS = 50
/** Variables that the shell fills by itself, whatever the script says. */
const SHELLS_OWN = /^(_|REPLY|RANDOM|SRANDOM|SECONDS|LINENO|PPID|UID|EUID|BASHPID|SHLVL|SHELLOPTS|OPTARG|OPTIND|OPTERR|MAPFILE|COPROC|PIPESTATUS|FUNCNAME|DIRSTACK|GROUPS|HOSTNAME|HOSTTYPE|MACHTYPE|OSTYPE|HISTCMD|COLUMNS|LINES|(BASH|COMP|EPOCH|READLINE)\w*|argv|status|pipestatus|reply|match|mbegin|mend|MATCH|MBEGIN|MEND|USERNAME|GID|EGID|CPUTYPE|TTY|TTYIDLE|VENDOR|ZSH_\w*|path|cdpath|fpath|manpath)$/

/** What `words` can be once the variables in them are filled in, or nothing when that isn't known. A variable is known when the script
 * names it only to read it and to set it to plain words. */
export function filled(words: Word[], source: string): Word[][] {
	const names = [...new Set(words.flatMap(({ holes }) => holes ?? []))]
	const known = new Map<string, string[]>()
	for (const name of names) {
		if (name === undefined || name in process.env || !/^[A-Za-z_]/.test(name) || SHELLS_OWN.test(name)) return []
		const values: string[] = []
		const take = (_: string, text: string) => (values.push(...text.trim().split(/\s+/)), " ")
		const left = source
			.replace(new RegExp(`(?<![^\\s;&|(])for\\s+${name}\\s+in((?:[ \\t]+${PLAIN})+)[ \\t]*(?=[;\\n])`, "g"), take)
			.replace(new RegExp(`(?<![^\\s;&|(])${name}=(${PLAIN})(?=$|[\\s;&|)])`, "g"), take)
		// As an option, `-R` names no variable, but `-vR` may.
		if (values.length === 0 || new RegExp(`(?<!-)-[A-Za-z]+${name}(?!\\w)|(?<![$\\w-])(?<!\\$\\{)${name}(?!\\w)|\\$\\{${name}[^\\w}]`).test(left)) return []
		known.set(name, values)
	}
	let ways: Map<string, string>[] = [new Map()]
	for (const [name, values] of known) {
		ways = ways.flatMap((way) => values.map((value) => new Map([...way, [name, value]])))
		if (ways.length > WAYS) return []
	}
	const all = ways.map((way) =>
		words.map((word): Word | undefined => {
			if (word.fixed) return word
			const holes = word.holes ?? []
			if (word.text.split("\0").length - 1 !== holes.length || holes.length === 0 || /[*?[{]/.test(word.text)) return undefined
			let at = 0
			return { text: word.text.replace(/\0/g, () => way.get(holes[at++]!)!), fixed: true, sure: true }
		}),
	)
	return all.every((words): words is Word[] => words.every((word) => word !== undefined)) ? all : []
}

/** Variables that may stand in front of a command that looks. */
const HARMLESS = /^(LANG|LANGUAGE|LC_[A-Z]+|TZ|NO_COLOR|CLICOLOR|CLICOLOR_FORCE|COLUMNS|LINES|TERM|GIT_OPTIONAL_LOCKS|GH_PROMPT_DISABLED|PROTON_PASS_AGENT_REASON)$/
/** With these, `cat` shows what another program would. */
const PAGERS = /^(GIT_|GH_)?PAGER$/
/** Variables that programs read by themselves. Any other one is only the script's own, unless it is handed on. */
const READ = /^(PATH|HOME|PWD|OLDPWD|CDPATH|IFS|ENV|SHELL|TMPDIR|EDITOR|VISUAL|PAGER|BROWSER|MANPAGER|BASH_\w+|ZDOTDIR|FPATH|LESS\w*|\w+_PAGER|\w+_EDITOR|(GIT|GH|GITHUB|CF|CLOUDFLARE|PROTON|JUST|DIRENV|CHEZMOI|XDG|LD|DYLD|NODE|BUN|PYTHON|PERL|RUBY|SSH|SSL|RIPGREP|GREP|PREFIX|DBUS|GCONV|LOCPATH|PS4)_?\w*|\w+_PROXY|\w+_proxy|DEBUG)$/
const AS = /^([A-Za-z_]\w*)\+?=/

const harmless = (name: string, value: Word) => HARMLESS.test(name) || (PAGERS.test(name) && value.fixed && (value.text === "cat" || value.text === ""))
const SETS = /^(export|declare|typeset|readonly|local|read|mapfile|readarray|getopts|for|select|printf|let)$/
/** What they set can reach every program behind them. */
const HANDS_ON = /^(export|declare|typeset)$/
const NAMES = "(?:git|gh|cf|cloudflare|just|direnv|chezmoi|pass-cli|proton-drive|protonvpn)"
/** One that is a function is another program. */
const FUNCTION = new RegExp(`\\bfunction\\s+${NAMES}\\b|(^|[^\\w.-])${NAMES}\\s*\\(\\s*\\)`)
const REPEATS = /\b(while|until|for|do|function)\b|\(\s*\)/
/** More folders than this are too many to look at. */
const MOST = 50

/** What a script does to the surroundings of its own commands. */
export function around(source: string, steps: Step[], where?: Where): Around {
	let plain = !FUNCTION.test(source)
	const start = where && into(where.directory, where.workdir ?? ".")
	let folders: string[] | undefined = start === undefined ? undefined : [start]
	for (const step of steps) {
		if (step.kind === "unclear" || step.kind === "broken") plain = false
		if (step.kind !== "command") continue
		for (const { name, value } of step.sets) if (!harmless(name, value) && (step.words.length > 0 || READ.test(name) || name in process.env)) plain = false
		const own = step.words.findIndex(({ text }) => text !== "builtin" && text !== "command")
		if (own < 0) continue
		const [head, ...rest] = step.words.slice(own)
		const name = basename(head!.text)
		if (/^(source|\.|alias|unalias|hash|unset|enable|shopt)$/.test(name)) plain = false
		// `set -k` takes variables out of the words of a command.
		if (name === "set" && !rest.every(({ text, fixed }) => fixed && (/^[-+][euxo]+$/.test(text) || /^(pipefail|errexit|nounset|xtrace)$/.test(text)))) plain = false
		if (SETS.test(name))
			for (const { text, fixed } of rest) {
				const named = AS.exec(text)?.[1] ?? text
				if (READ.test(named) || named in process.env || (HANDS_ON.test(name) && !text.startsWith("-")) ? !(AS.test(text) && harmless(named, { text: text.replace(AS, ""), fixed, sure: fixed })) : !fixed && !AS.test(text) && !/^(for|printf)$/.test(name)) plain = false
			}
		if (/^(pushd|cd|chdir)$/.test(name)) {
			const spoken = rest.filter(({ text }) => !/^-[PLe@]+$/.test(text) && text !== "--")
			const [to] = spoken
			// With CDPATH, a plain name can be somewhere else.
			const known = spoken.length === 1 && to!.fixed && !/^[-+~]/.test(to!.text) && (isAbsolute(to!.text) || (!REPEATS.test(source) && (!process.env.CDPATH || to!.text.startsWith("."))))
			const next = known ? folders?.map((folder) => into(folder, to!.text)) : undefined
			folders = next?.every((folder) => folder !== undefined) ? [...new Set([...folders!, ...next])] : undefined
			if (folders && folders.length > MOST) folders = undefined
		}
	}
	return { plain, folders, source, repositories: new Map() }
}

/** Programs that start the one behind their own words as it is, where they are. */
const STARTS = new Set(["time", "timeout", "nice", "ionice", "nohup", "stdbuf", "command", "builtin", "exec", "xargs", "env"])

/** Whether a program that stands behind `words` runs as if nothing stood in front of it. */
export function leavesAlone(words: Word[]): boolean {
	const [head, ...rest] = words
	if (!head?.fixed || !STARTS.has(head.text) || !rest.every(({ fixed }) => fixed)) return false
	if (/^(command|builtin|exec)$/.test(head.text)) return rest.length === 0
	if (head.text !== "env") return true
	return rest.every(({ text }) => AS.test(text) && harmless(AS.exec(text)![1]!, { text: text.replace(AS, ""), fixed: true, sure: true }))
}

const tilde = (path: string) => (path === "~" || path.startsWith("~/") ? join(process.env.HOME ?? homedir(), path.slice(1)) : path)
const there = (path: string) => lstatSync(path, { throwIfNoEntry: false }) !== undefined
const up = (folder: string): string[] => (dirname(folder) === folder ? [folder] : [folder, ...up(dirname(folder))])

/** Whether one of `files` is in `folder` or above it, which a program there would run. */
export function runsFrom(folder: string, files: string[]): boolean {
	if (!isFolder(folder)) return true
	return up(real(folder)).some((one) => files.some((file) => there(join(one, file))) || /"name"\s*:\s*"cf"/.test(textOf(join(one, "package.json"))))
}

const isFolder = (path: string) => statSync(path, { throwIfNoEntry: false })?.isDirectory() === true

function textOf(file: string) {
	return existsSync(file) ? readFileSync(file, "utf8") : ""
}

/** Whether Git in `folder` has the project's own repository, and nothing in its settings starts a program when somebody looks.
 * Where there is no repository at all, Git only says so. */
export function ownRepository(folder: string, directory: string, seen = new Map<string, boolean>()): boolean {
	const before = seen.get(folder)
	if (before !== undefined) return before
	const own = isOwn(folder, directory)
	seen.set(folder, own)
	return own
}

function isOwn(folder: string, directory: string): boolean {
	if (!isFolder(folder)) return false
	try {
		const [asked, own] = [repositoryOf(folder), repositoryOf(directory)]
		if (asked === undefined) return own === undefined
		return asked !== "another" && own !== undefined && own !== "another" && asked.common === own.common && vouchedFor(asked, Date.now() + patience.git_ms)
	} catch {
		// What can't be read, or not in time, can't be vouched for.
		return false
	}
}

interface Repository {
	/** The top of the working copy. */
	top: string
	/** What belongs to this working copy alone. */
	git: string
	/** What all working copies share. */
	common: string
}

/** The repository that Git finds from `folder`: only one in a `.git` counts, and not one that lies among the files. */
function repositoryOf(folder: string): Repository | "another" | undefined {
	for (const top of up(real(folder))) {
		const found = join(top, ".git")
		const stat = statSync(found, { throwIfNoEntry: false })
		if (!stat) {
			if (there(found) || there(join(top, "HEAD"))) return "another"
			continue
		}
		const named = stat.isFile() ? /^gitdir: (.*?)\s*$/.exec(readFileSync(found, "utf8"))?.[1] : "."
		if (named === undefined) return "another"
		const git = real(stat.isFile() ? resolve(top, named) : found)
		if (!there(join(git, "HEAD"))) return "another"
		const shared = textOf(join(git, "commondir")).trim()
		return { top, git, common: real(resolve(git, shared || ".")) }
	}
	return undefined
}

/** Settings of a repository that start no program when somebody looks. Looking fetches nothing, as long as the repository has all its
 * objects, which one with `extensions.partialclone` or a `promisor` doesn't. So both are missing here, like all that isn't known. */
const FINE = new RegExp(
	`^(${[
		"core\\.(repositoryformatversion|filemode|bare|logallrefupdates|symlinks|ignorecase|precomposeunicode|autocrlf|eol|safecrlf|protectntfs|protecthfs|hidedotfiles|fscache|sharedrepository|commitgraph|multipackindex|commentstring|notesref|quotepath|abbrev|compression|untrackedcache|splitindex|preloadindex|commentchar|whitespace|sparsecheckout|sparsecheckoutcone|checkstat|trustctime|bigfilethreshold|longpaths|excludesfile|editor|sshcommand)",
		"extensions\\.(objectformat|refstorage|worktreeconfig|relativeworktrees)",
		"remote\\..+\\.(url|pushurl|fetch|push|tagopt|prune|prunetags|mirror|gh-resolved|followremotehead)",
		"remote\\.pushdefault",
		"(branch|url|http|credential|alias|advice|color|column|pull|push|fetch|rebase|commit|tag|init|gc|maintenance|pack|index|feature|rerere|status|user|receive|gui|gitflow|checkout|stash|worktree|versionsort|am|mergetool|difftool)\\..+",
		"lfs\\.(?!extension\\.|customtransfer\\.|(.+\\.)?standalonetransferagent$).+",
		"submodule\\..+\\.(url|active|branch|ignore)",
		"submodule\\.(active|recurse|fetchjobs)",
		"merge\\.(ff|conflictstyle|renames|renamelimit|stat|log|autostash|tool|verifysignatures)",
		"diff\\.(algorithm|renames|renamelimit|colormoved|colormovedws|mnemonicprefix|noprefix|context|interhunkcontext|indentheuristic|relative|wserrorhighlight|statgraphwidth|ignoresubmodules|tool|guitool)",
		"log\\.(date|decorate|abbrevcommit|follow|graphcolors|mailmap|showroot|excludedecoration)",
		"blame\\.(ignorerevsfile|date|coloring|showemail|showroot|blankboundary)",
		"gpg\\.(format|ssh\\.allowedsignersfile)",
	].join("|")})$`,
)
const LFS: Record<string, string[]> = { clean: ["git-lfs clean -- %f"], smudge: ["git-lfs smudge -- %f", "git-lfs smudge --skip -- %f"], process: ["git-lfs filter-process", "git-lfs filter-process --skip"], required: ["true"] }

/** What Git itself says until `until`, where it starts nothing: outside of the repository, or with settings that were looked at. */
function ask(until: number, cwd: string, ...words: string[]): string[] {
	const left = until - Date.now()
	// The server does nothing else meanwhile.
	if (left <= 0) throw new Error("it takes too long")
	const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith("GIT_")))
	const ran = Bun.spawnSync(["git", ...words], { cwd, env, stdin: "ignore", stdout: "pipe", stderr: "ignore", timeout: Math.ceil(left), killSignal: "SIGKILL" })
	if (ran.exitCode !== 0) throw new Error(`git ${words[0]} failed`)
	return ran.stdout.toString().split("\0").filter(Boolean)
}

/** Whether looking at a repository starts no program of its own, also in the ones inside it that it knows of: Git looks into those
 * with their own settings. */
function vouchedFor(repository: Repository, until: number, depth = 0): boolean {
	if (depth > 5 || starts(repository, until)) return false
	const { top } = repository
	const inside = ask(until, top, "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "ls-files", "-s", "-z").filter((line) => line.startsWith("160000 ")).map((line) => join(top, line.slice(line.indexOf("\t") + 1)))
	return inside.every((folder) => {
		if (!there(join(folder, ".git"))) return !there(join(folder, "HEAD"))
		const found = repositoryOf(folder)
		return found !== undefined && found !== "another" && found.top === real(folder) && vouchedFor(found, until, depth + 1)
	})
}

/** Whether a repository's own settings could start a program when Git shows something. */
function starts({ top, git, common }: Repository, until: number): boolean {
	const files = [...new Set([join(common, "config"), join(git, "config.worktree")])].filter(existsSync)
	let hooks = join(common, "hooks")
	for (const setting of files.flatMap((file) => ask(until, "/", "config", "--file", file, "--no-includes", "--null", "--list"))) {
		const at = setting.indexOf("\n")
		const [name, value] = at < 0 ? [setting, "true"] : [setting.slice(0, at), setting.slice(at + 1)]
		if (name === "core.hookspath") {
			if (value.startsWith("~") || value.startsWith("%")) return true
			hooks = resolve(top, value)
		} else if (name === "core.worktree") {
			// That of a submodule says where it is.
			if (real(resolve(git, value)) !== top) return true
		} else if (name === "core.fsmonitor") {
			if (!/^(true|false|)$/.test(value)) return true
		} else if (name.startsWith("filter.lfs.")) {
			if (!LFS[name.slice("filter.lfs.".length)]?.includes(value)) return true
		} else if (!FINE.test(name)) return true
	}
	// Git runs this one when it writes down what it saw of the files.
	return there(join(hooks, "post-index-change"))
}
