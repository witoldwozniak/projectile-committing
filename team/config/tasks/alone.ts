// What a command of an attempt in a duel may not do: look at what the others made, change what all worktrees of a repository
// share, or publish anything. Like ../setups it reads the text of a command, so it is a help against mistakes and curiosity and
// no wall.

import { homedir } from "node:os"
import { resolve } from "node:path"
import { keepsToItself } from "../setups/judge.ts"
import { FED, HOLE, read, type Word } from "../setups/read.ts"
import { Budget, LAUNCH, programOf, walk } from "../setups/walk.ts"

export const ALONE = "You work on this alone: others got the same task at the same time, and nobody sees the others' work before the user has chosen."
const LATER = "This attempt isn't pushed, and gets no pull request, before the user has chosen. Commit your work, then call `task_end`. If it is chosen, you are told to go on."
const own = (branch: string) => `Your branch is ${branch}, and it is yours alone. Commit there, and make, rename or remove no other one: all attempts share one repository, and you would get in each other's way.`
const SHARED = "All attempts share one repository, so this would change it for the others too. Keep what you don't need yet in a commit on your branch, which you can undo with `git reset`."

/** Options of Git in front of its command that have a value behind them. */
const GLOBAL = new Set(["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path", "--config-env"])
/** Commands that show the branches or the commits of everybody. */
const OTHERS = new Set(["worktree", "for-each-ref", "show-ref", "fsck", "bundle", "reflog", "show-branch"])
/** Commands that can be told to begin with every branch. */
const LISTS = new Set(["log", "rev-list", "shortlog", "rev-parse", "show", "describe", "name-rev", "whatchanged"])
/** Commands that change what all worktrees have in common. */
const COMMON = new Set(["stash", "tag", "notes", "update-ref", "symbolic-ref", "replace", "filter-branch", "gc", "prune", "pack-refs"])
/** Options whose value is text and no path. */
const TEXT = /^(-\w*m|--message|--trailer|--author|--date|--grep|--fixup|--squash|-S|-G|--title|--body|-e|--regexp|--format|--pretty)$/
/** Programs that only say their words. */
const SAYS = new Set(["echo", "printf"])
/** Programs whose first word is what they look for. */
const FINDS = new Set(["grep", "egrep", "fgrep", "rg", "ag", "ack", "sed", "awk", "jq"])

/** The words that aren't options and not the text of one. */
function plain(words: Word[]): Word[] {
	const left: Word[] = []
	for (let at = 0; at < words.length; at++) {
		if (TEXT.test(words[at]!.text)) at++
		else if (!words[at]!.text.startsWith("-")) left.push(words[at]!)
	}
	return left
}

/** Why the attempt may not run the command, or `undefined`. `leads` says of a path whether it leads to the others. */
export function refusesCommand(command: string, directory: string, branch: string, leads: (path: string) => boolean): string | undefined {
	let folder = directory
	// A `cd` holds only inside `(…)`, `$(…)` and `sh -c`, and one in a pipe or in the background holds for nothing else. Where one
	// of these is, a path may be meant from any folder that was gone to.
	const nested = /[(`]|sh\s+-\w*c|\bcd\b[^;&|\n]*(\|(?!\|)|&(?!&))|(?<!\|)\|\s*cd\b/.test(command)
	const visited = [directory]
	const away = (word: Word, from?: string) => (from === undefined && nested ? visited : [from ?? folder]).some((one) => out(word, one))
	const out = (word: Word, from: string) => {
		// `$PWD/..`, most of the time.
		if (word.text.startsWith(`${HOLE}/..`)) return true
		// Only running it would tell.
		if (word.text.startsWith(HOLE) || word.text.startsWith(FED)) return false
		// `--file=../x` and `if=../x` too.
		const text = word.text.replace(/^-*[\w-]+=/, "").replace(/^~(?=\/|$)/, homedir())
		return (text.includes("/") || text === "..") && leads(resolve(from, text))
	}
	for (const step of walk(command, { itself: keepsToItself, whole: command, budget: new Budget() })) {
		if (step.kind === "code") {
			if (/\bgit\b\W+push\b|\bgh\b\W+pr\b\W+(create|new)\b/.test(step.text)) return LATER
			const paths = step.text.split(/[\s'"`;|&()<>=,[\]{}]+/).filter((word) => word.includes("/") || word === "..")
			if (paths.some((path) => leads(resolve(folder, path)))) return ALONE
		}
		if (step.kind !== "command" || step.words.length === 0) continue
		let words = step.words
		// `env X=1 git push` runs what stands behind it.
		const first = programOf(words[0]!)
		if (first && LAUNCH.has(first)) {
			const at = words.findIndex((word, index) => index > 0 && ["git", "gh", "cd"].includes(programOf(word) ?? ""))
			if (at > 0) words = words.slice(at)
		}
		const [program, rest] = [programOf(words[0]!), words.slice(1)]
		if (program === "cd" || program === "pushd") {
			const to = rest.find(({ text }) => !/^-\w/.test(text))
			if (to && away({ ...to, text: `${to.text}/` })) return ALONE
			if (to && !to.text.includes(HOLE) && to.text !== "-") visited.push((folder = resolve(folder, to.text.replace(/^~(?=\/|$)/, homedir()))))
		} else if (program === "git") {
			const why = git(rest, folder, branch, away)
			if (why) return why
		} else if (program === "gh") {
			const [what, how] = plain(rest.filter((_, at) => !/^(-R|--repo)$/.test(rest[at - 1]?.text ?? "")))
			if (what?.text === "pr" && ["create", "new"].includes(how?.text ?? "")) return LATER
			if (what?.text === "api" && rest.some(({ text }) => /\/(pulls|git\/refs|merges)\/?$/.test(text)) && rest.some(({ text }) => /^(-f|-F|-X|--field|--raw-field|--method|--input)/.test(text))) return LATER
		} else if (!SAYS.has(program ?? "")) {
			const spoken = plain(rest)
			const looks = FINDS.has(program ?? "") && !rest.some(({ text }) => /^(-e|--regexp|-f|--file)$/.test(text))
			const options = rest.filter(({ text }) => text.startsWith("-") && text.includes("="))
			if ([...(looks ? spoken.slice(1) : spoken), ...options].some((word) => away(word))) return ALONE
		}
	}
	// `echo x > ../other/file`. Where each of them stands isn't known here.
	return read(command).commands.some(({ targets }) => targets.some((word) => away(word))) ? ALONE : undefined
}

function git(words: Word[], folder: string, branch: string, away: (word: Word, from?: string) => boolean): string | undefined {
	let at = 0
	for (; at < words.length && words[at]!.text.startsWith("-"); at++) {
		const { text } = words[at]!
		const value = GLOBAL.has(text) ? words[++at] : undefined
		// It gives another command a name.
		if (text === "-c" && value?.text.startsWith("alias.")) return ALONE
		if (value && text !== "-c" && away({ ...value, text: `${value.text}/` }, folder)) return ALONE
		if (value && text === "-C") folder = resolve(folder, value.text)
		else if (/^--(git-dir|work-tree)=/.test(text) && away(words[at]!, folder)) return ALONE
	}
	const [name, rest] = [words[at]?.text ?? "", words.slice(at + 1)]
	const has = (options: RegExp) => rest.some(({ text }) => options.test(text))
	const spoken = plain(rest)
	if (name === "push" || name === "send-pack") return LATER
	if (OTHERS.has(name) || has(/^--batch-all-objects$/)) return ALONE
	// The branches of other attempts, by the names that this program gave them.
	const named = (word: Word) => /(^|[^\w-])duel[-/][0-9a-f]{4}/.test(word.text.replaceAll(branch, ""))
	if (spoken.some(named)) return ALONE
	if (name === "ls-remote" && /^[./~]/.test(spoken[0]?.text ?? "")) return ALONE
	// No attempt can make a tag, so those that are there tell nothing.
	if (name === "tag" && (rest.length === 0 || has(/^(-l|--list)$/))) return undefined
	if (COMMON.has(name)) return SHARED
	if (LISTS.has(name) && has(/^--(all|branches|glob|reflog|walk-reflogs|remotes)\b/)) return ALONE
	if (name === "branch") {
		if (has(/^--show-current$/)) return undefined
		// `-m` renames here.
		return rest.every(({ text }) => text.startsWith("-")) || has(/^(-a|-l|-r|--all|--list|--contains|--sort|--format)/) ? ALONE : own(branch)
	}
	if (name === "switch" && has(/^(-\w*[cC]|--create|--force-create|--orphan)/)) return own(branch)
	if (name === "checkout" && has(/^(-\w*[bB]|--orphan)/)) return own(branch)
	if (name === "config" && !has(/^(--get|--list|-l$|--show)/) && (has(/^(--(add|unset|replace-all|edit|rename-section|remove-section)|-e$)/) || /^(set|unset|edit)$/.test(spoken[0]?.text ?? "") || (spoken.length > 1 && !["get", "list"].includes(spoken[0]!.text)))) return SHARED
	// What `git grep` looks for.
	return (name === "grep" && !has(/^-e/) ? spoken.slice(1) : spoken).some((word) => away(word, folder)) ? ALONE : undefined
}
