// What "only looks" means for a command: which options it may have, and where it may run. The lists are in `known.json` for
// the tools with a limit, and in `reads.json` for the shell's everyday programs. They name what is allowed. What they don't
// name doesn't count as looking, and is then judged like any other command.

import { existsSync, lstatSync, readFileSync, statSync } from "node:fs"
import { homedir } from "node:os"
import { basename, dirname, isAbsolute, join, resolve } from "node:path"
import { real } from "./guard.ts"
import type { Word } from "./read.ts"
import type { Step } from "./walk.ts"

/** What may stand behind the words that begin a command. */
export interface Allowed {
	/** Its options. `-n=` has a value, joined or as the next word, `-M*` only a joined one, and `-#` is a number. `@log` stands for
	 * the group `log` of the tool. */
	options?: string[]
	/** At most so many words that aren't options or their values. */
	upto?: number
	/** What each of these words has to fit. */
	word?: string
	/** Nothing that only running it would tell matters, because no option of it writes, runs something or leads elsewhere. */
	unknown?: boolean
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
		if (text.startsWith("--")) {
			const at = text.indexOf("=")
			const name = at < 0 ? text : text.slice(0, at)
			if (!flags.has(name) && !valued.has(name)) return false
			takes = at < 0 && valued.has(name)
			continue
		}
		if (flags.has(text) || (flags.has("-#") && /^-\d+$/.test(text))) continue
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
}

/** Variables that may stand in front of a command that looks. */
const HARMLESS = /^(LANG|LANGUAGE|LC_[A-Z]+|TZ|NO_COLOR|CLICOLOR|CLICOLOR_FORCE|COLUMNS|LINES|TERM|GIT_OPTIONAL_LOCKS|GH_PROMPT_DISABLED|PROTON_PASS_AGENT_REASON)$/
/** With these, `cat` shows what another program would. */
const PAGERS = /^(GIT_|GH_)?PAGER$/
/** Variables that programs read by themselves. Any other one is only the script's own, unless it is handed on. */
const READ = /^(PATH|HOME|PWD|OLDPWD|CDPATH|IFS|ENV|SHELL|TMPDIR|EDITOR|VISUAL|PAGER|BROWSER|MANPAGER|BASH_\w+|ZDOTDIR|FPATH|LESS\w*|\w+_PAGER|\w+_EDITOR|(GIT|GH|GITHUB|CF|CLOUDFLARE|PROTON|JUST|DIRENV|CHEZMOI|XDG|LD|DYLD|NODE|BUN|PYTHON|PERL|RUBY|SSH|SSL|RIPGREP|GREP|PREFIX|DBUS)_?\w*|\w+_PROXY|\w+_proxy|DEBUG)$/
const AS = /^([A-Za-z_]\w*)\+?=/

const harmless = (name: string, value: Word) => HARMLESS.test(name) || (PAGERS.test(name) && value.fixed && (value.text === "cat" || value.text === ""))
const SETS = /^(export|declare|typeset|readonly|local|read|mapfile|readarray|getopts|for|select|printf|let)$/
const NAMES = "(?:git|gh|cf|cloudflare|just|direnv|chezmoi|pass-cli|proton-drive|protonvpn)"
/** One that is a function is another program. */
const FUNCTION = new RegExp(`\\bfunction\\s+${NAMES}\\b|(^|[^\\w.-])${NAMES}\\s*\\(\\s*\\)`)
const REPEATS = /\b(while|until|for|do|function)\b|\(\s*\)/
/** More folders than this are too many to look at. */
const MOST = 50

/** What a script does to the surroundings of its own commands. */
export function around(source: string, steps: Step[], where?: Where): Around {
	let plain = !FUNCTION.test(source)
	let folders: string[] | undefined = where && [folderOf(where)]
	for (const step of steps) {
		if (step.kind === "unclear" || step.kind === "broken") plain = false
		if (step.kind !== "command") continue
		for (const { name, value } of step.sets) if (!harmless(name, value) && (step.words.length > 0 || READ.test(name))) plain = false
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
				if (READ.test(named) ? !(AS.test(text) && harmless(named, { text: text.replace(AS, ""), fixed, sure: fixed })) : !fixed && !AS.test(text) && !/^(for|printf)$/.test(name)) plain = false
			}
		if (/^(pushd|cd|chdir)$/.test(name)) {
			const to = rest.find(({ text }) => !/^-[PLe@]+$/.test(text) && text !== "--")
			const known = to?.fixed && !/^[-+]/.test(to.text) && (isAbsolute(tilde(to.text)) || !REPEATS.test(source))
			if (known) folders = folders && [...new Set([...folders, ...folders.map((folder) => resolve(folder, tilde(to.text)))])]
			if (!known || (folders && folders.length > MOST)) folders = undefined
		}
	}
	return { plain, folders }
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
export function ownRepository(folder: string, directory: string): boolean {
	if (!isFolder(folder)) return false
	try {
		const [asked, own] = [repositoryOf(folder), repositoryOf(directory)]
		if (asked === undefined) return own === undefined
		return asked !== "another" && own !== undefined && own !== "another" && asked.common === own.common && !starts(asked)
	} catch {
		// What can't be read can't be vouched for.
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

/** Whether a repository's own settings name a program that Git starts when it shows something. */
function starts({ top, git, common }: Repository): boolean {
	const text = [join(common, "config"), join(git, "config.worktree")].map(textOf).join("\n").replace(/\\\n/g, "")
	const fetches = /^\s*(\[[^\]]*\]\s*)?(promisor|partialclone)\b/im.test(text)
	return text.split("\n").some((line) => {
		if (/^\s*\[\s*include(if)?\b/i.test(line)) return true
		const [, name, value] = /^\s*(?:\[[^\]]*\]\s*)?([a-z][a-z0-9-]*)\s*(?:=\s*(.*?)\s*)?$/i.exec(line) ?? []
		if (!name || value === undefined) return false
		if (/^fsmonitor$/i.test(name)) return !/^"?(true|false|yes|no|on|off|0|1)?"?$/i.test(value)
		if (/^(clean|smudge|process)$/i.test(name)) return !/^"?git-lfs (clean|smudge|filter-process)( --skip)?( -- %f)?"?$/.test(value)
		// Git runs this one when it writes down what it saw of the files.
		if (/^hookspath$/i.test(name)) return there(join(resolve(top, tilde(value.replace(/^"|"$/g, ""))), "post-index-change"))
		if (fetches && /^(sshcommand|uploadpack|vcs|askpass|helper|gitproxy|url|insteadof)$/i.test(name)) return !/^(https:\/\/|git@|ssh:\/\/)[\w@./:~-]+$/.test(value)
		return /^(external|textconv|command|program|pager|attributesfile)$/i.test(name)
	})
}
