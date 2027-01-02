// Reads a shell command into its simple commands, as far as that is possible without running it. It is careful in one
// direction: what it can't be sure of it says so, and never guesses that something is harmless.

export interface Word {
	/** What the shell makes of it, without quotes. Where only running it would tell, there is a `\0`. */
	text: string
	/** Whether `text` is all that the shell can make of it. */
	fixed: boolean
	/** The same for what stands behind the last `/`, so that `$HOME/bin/gh` names a program. */
	sure: boolean
	/** The variable behind each `\0`, where it is one and nothing else. */
	holes?: (string | undefined)[]
}

/** Stands in a text for what only running it would tell. */
export const HOLE = "\0"
/** The same for a file that another command writes: `<(…)`. */
export const FED = "\x01"

export interface Simple {
	words: Word[]
	/** It writes to a file, or reads one, beside what its words say. Sending output to `/dev/null` or to the other output isn't that. */
	redirects: boolean
	/** The files of its redirects. */
	targets: Word[]
	/** Variables are set in front of it. */
	assigns: boolean
	/** What they are set to. */
	values: Word[]
	/** The names of them, in the same order. */
	names: string[]
	/** What it is given as input in the command itself (`<<` and `<<<`). */
	input: string[]
}

export interface Script {
	commands: Simple[]
	/** Something in it has no end, or is nested too deep to be read. */
	broken: boolean
}

const DEPTH = 12
/** Words in front of a command that aren't the command. */
const RESERVED = new Set(["!", "{", "}", "if", "then", "elif", "else", "fi", "do", "done", "while", "until", "time", "coproc"])
const ESCAPES: Record<string, string> = { n: "\n", t: "\t", r: "\r", a: "\x07", b: "\b", e: "\x1b", E: "\x1b", f: "\f", v: "\v" }

export function read(source: string, depth = 0): Script {
	const script: Script = { commands: [], broken: false }
	if (depth > DEPTH) return { commands: [], broken: true }
	const inner = (text: string) => {
		const found = read(text, depth + 1)
		script.commands.push(...found.commands)
		script.broken ||= found.broken
	}
	let simple = empty()
	/** The word being read, if one has begun. */
	let word: Word | undefined
	/** What the next word is, when it isn't a word of the command. */
	let next: "target" | "input" | "delimiter" | undefined
	/** How many `(` are open. */
	let open = 0
	const waiting: { delimiter: string; plain: boolean; of: Simple }[] = []
	/** Whether a part of the word being read stands in quotes. */
	let quoted = false
	let at = 0

	const add = (text: string, fixed = true, name?: string) => {
		word ??= { text: "", fixed: true, sure: true }
		if (text === HOLE) word.holes = [...(word.holes ?? []), name]
		word.text += text
		word.fixed &&= fixed
		word.sure = text.includes("/") ? fixed : word.sure && fixed
	}
	const endWord = () => {
		if (!word) return
		const [done, plain] = [word, quoted]
		word = undefined
		quoted = false
		if (next === "delimiter") waiting.push({ delimiter: done.text, plain, of: simple })
		else if (next === "input") simple.input.push(done.text)
		else if (next === "target") {
			if (done.fixed && (done.text === "/dev/null" || /^(\d+|-)$/.test(done.text))) return void (next = undefined)
			simple.redirects = true
			simple.targets.push(done)
		}
		else if (simple.words.length === 0 && done.fixed && RESERVED.has(done.text)) return
		else if (simple.words.length === 0 && /^[A-Za-z_]\w*(\[[^\]]*\])?\+?=/.test(done.text)) {
			simple.assigns = true
			simple.names.push(/^\w+/.exec(done.text)![0])
			simple.values.push({ ...done, text: done.text.slice(done.text.indexOf("=") + 1) })
		}
		else simple.words.push(done)
		next = undefined
	}
	const endCommand = () => {
		endWord()
		next = undefined
		if (simple.words.length > 0 || simple.redirects || simple.assigns) script.commands.push(simple)
		simple = empty()
	}
	/** The text up to the bracket that closes the one before `at`, and moves behind it. */
	const upTo = (open: string, close: string, more = 0) => {
		const from = at
		let level = 1 + more
		for (; at < source.length; at++) {
			const char = source[at]!
			const document = char === "<" && source[at - 1] !== "<" ? /^<<-?[ \t]*(['"]?)([\w.-]+)\1/.exec(source.slice(at, at + 200)) : null
			// A text for a command, up to its delimiter. Quotes and brackets in it mean nothing.
			if (document) {
				const body = source.indexOf("\n", at)
				const end = body < 0 ? -1 : source.slice(body).search(new RegExp(`\\n\\t*${document[2]!.replace(/[.-]/g, "\\$&")}(?=\\n|$)`))
				if (end < 0) break
				at = body + end + 1 + source.slice(body + end + 1).indexOf(document[2]!) + document[2]!.length - 1
			} else if (char === "\\") at++
			else if (char === "'") {
				const end = source.indexOf("'", at + 1)
				if (end < 0) break
				at = end
			} else if (char === '"') {
				at++
				while (at < source.length && source[at] !== '"') at += source[at] === "\\" ? 2 : 1
			} else if (char === open) level++
			else if (char === close && --level === 0) return source.slice(from, at++)
		}
		script.broken = true
		at = source.length
		return source.slice(from)
	}
	/** What follows a `$` or is a backtick. `at` stands on it. */
	const expansion = () => {
		if (source[at] === "`") {
			at++
			const end = source.indexOf("`", at)
			script.broken ||= end < 0
			inner(source.slice(at, end < 0 ? undefined : end))
			at = end < 0 ? source.length : end + 1
			return add(HOLE, false)
		}
		const after = source[at + 1]
		if (after === "(") {
			at += 2
			inner(upTo("(", ")"))
			return add(HOLE, false)
		}
		if (after === "{") {
			at += 2
			const inside = upTo("{", "}")
			for (const nested of inside.matchAll(/\$\((.*)\)|`([^`]*)`/gs)) inner(nested[1] ?? nested[2] ?? "")
			return add(HOLE, false, /^[A-Za-z_]\w*$/.test(inside) ? inside : undefined)
		}
		const name = /^\$([A-Za-z_]\w*|[0-9@*#?$!-])/.exec(source.slice(at, at + 200))
		at += name ? name[0].length : 1
		return name ? add(HOLE, false, name[1]) : add("$")
	}
	const heredocs = () => {
		for (const { delimiter, plain, of } of waiting.splice(0)) {
			const lines: string[] = []
			for (;;) {
				if (at >= source.length) break
				const end = source.indexOf("\n", at)
				const line = source.slice(at, end < 0 ? undefined : end)
				at = end < 0 ? source.length : end + 1
				if (line.replace(/^\t+/, "") === delimiter) break
				lines.push(line)
			}
			const body = lines.join("\n")
			of.input.push(body)
			// With a delimiter in quotes, the shell leaves the text as it is.
			if (plain) continue
			for (const nested of body.matchAll(/\$\((.*?)\)|`([^`]*)`/gs)) inner(nested[1] ?? nested[2] ?? "")
		}
	}

	while (at < source.length) {
		const char = source[at]!
		if (`\\'"`.includes(char) && !(char === "\\" && source[at + 1] === "\n")) quoted = true
		if (char === "\\") {
			// A line that goes on behind it.
			if (source[at + 1] !== "\n") add(source[at + 1] ?? "")
			at += 2
		} else if (char === "'") {
			const end = source.indexOf("'", at + 1)
			script.broken ||= end < 0
			add(source.slice(at + 1, end < 0 ? undefined : end))
			at = end < 0 ? source.length : end + 1
		} else if (char === "$" && source[at + 1] === "'") {
			at += 2
			add("")
			while (at < source.length && source[at] !== "'") at += escaped(source, at, add)
			script.broken ||= at >= source.length
			at++
		} else if (char === '"' || (char === "$" && source[at + 1] === '"')) {
			at += char === "$" ? 2 : 1
			add("")
			while (at < source.length && source[at] !== '"') {
				if (source[at] === "\\" && at + 1 < source.length && '$`"\\\n'.includes(source[at + 1]!)) {
					if (source[at + 1] !== "\n") add(source[at + 1]!)
					at += 2
				} else if (source[at] === "$" || source[at] === "`") expansion()
				else add(source[at++]!)
			}
			script.broken ||= at >= source.length
			at++
		} else if (char === "$" || char === "`") expansion()
		else if (char === "#" && !word) {
			const end = source.indexOf("\n", at)
			at = end < 0 ? source.length : end
		} else if (char === "\n") {
			endCommand()
			at++
			heredocs()
		} else if (char === " " || char === "\t" || char === "\r") {
			endWord()
			at++
		} else if ((char === "<" || char === ">") && source[at + 1] === "(") {
			at += 2
			inner(upTo("(", ")"))
			add(FED, false)
		} else if (char === "<" || char === ">" || (char === "&" && source[at + 1] === ">")) {
			// The number in front of it says which file, and isn't a word.
			if (word?.fixed && /^\d+$/.test(word.text)) word = undefined
			endWord()
			const sign = /^(&>>?|<<<|<<-?|<>|[<>]&|>\||>>|[<>])/.exec(source.slice(at, at + 3))![0]
			at += sign.length
			next = sign === "<<<" ? "input" : sign.startsWith("<<") ? "delimiter" : "target"
		} else if (char === "(" && !word && source[at + 1] === "(") {
			// Arithmetic, or one subshell in another. A name that isn't known is a number in the first.
			at++
			const inside = read(upTo("(", ")", 1), depth + 1)
			script.commands.push(...inside.commands.filter(({ words }) => words[0]?.fixed))
		} else if (char === "(" && word?.text.endsWith("=")) {
			// A list for a variable. Only what is run to make it matters.
			at++
			for (const nested of upTo("(", ")").matchAll(/\$\((.*?)\)|`([^`]*)`/gs)) inner(nested[1] ?? nested[2] ?? "")
			add(HOLE, false)
		} else if (";&|()".includes(char)) {
			// In `case`, what stands before a `)` that nothing opened is a pattern.
			if (char === ")" && open === 0) {
				word = undefined
				simple = empty()
			} else endCommand()
			open = Math.max(0, open + (char === "(" ? 1 : char === ")" ? -1 : 0))
			at++
		} else {
			// What the shell replaces by names of files or by several words, and a `~`, which matters to nobody here.
			// `[ -e file ]` is a command, and not the beginning of such a name.
			const test = char === "[" && (word ? word.fixed && word.text === "[" && /^\[\s/.test(source.slice(at, at + 2)) : /^\[\[?\s/.test(source.slice(at, at + 3)))
			add(char, char !== HOLE && char !== FED && (test || !"*?[".includes(char)) && !(char === "{" && /^\{[^\s}]*(,|\.\.)/.test(source.slice(at, at + 200))))
			at++
		}
	}
	endCommand()
	return script
}

function empty(): Simple {
	return { words: [], redirects: false, targets: [], assigns: false, values: [], names: [], input: [] }
}

/** Adds the character at `at` in `$'…'`, and returns how long it was written. */
function escaped(source: string, at: number, add: (text: string) => void): number {
	if (source[at] !== "\\") {
		add(source[at]!)
		return 1
	}
	const code = /^\\(?:x([0-9a-fA-F]{1,2})|([0-7]{1,3})|u([0-9a-fA-F]{1,4})|U([0-9a-fA-F]{1,8}))/.exec(source.slice(at, at + 10))
	if (code) {
		const value = code[2] ? Number.parseInt(code[2], 8) : Number.parseInt((code[1] ?? code[3] ?? code[4])!, 16)
		add(value <= 0x10ffff ? String.fromCodePoint(value) : "")
		return code[0].length
	}
	add(ESCAPES[source[at + 1]!] ?? source[at + 1] ?? "")
	return 2
}
