// A search in a folder that never opens certain files. OpenCode's own takes one name at most to leave out. With what it finds in them
// left out afterwards, how much that is, or how long it takes, would still tell an agent whether its guess was right.
//
// The arguments, and how a long line is cut, are like OpenCode's (packages/core/src/ripgrep.ts at e78283a2, MIT, see
// THIRD_PARTY_NOTICES.md).

import { readdirSync, statSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"

export interface Match {
	entry: { path: string; type: "file" }
	line: number
	offset: number
	text: string
	submatches: { text: string; start: number; end: number }[]
}

export interface Wanted {
	pattern: string
	include?: string
	literal?: boolean
	caseSensitive?: boolean
}

export const LINE = 2000
export const SUBMATCHES = 100
const LIMIT_MS = 30_000
/** So many files can be named to the program at once, and with so many bytes. */
const MOST = 5000
const MOST_BYTES = 500_000

/** The program that OpenCode searches with: the computer's own, or the one that OpenCode has put into its cache. */
function program(): string {
	const cache = join(process.env.XDG_CACHE_HOME || join(homedir(), ".cache"), "opencode/bin/ripgrep")
	const kept = () => {
		try {
			const all = readdirSync(cache).map((version) => join(cache, version, process.platform === "win32" ? "rg.exe" : "rg"))
			return all.filter((path) => statSync(path, { throwIfNoEntry: false })?.isFile()).sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0]
		} catch (problem) {
			if ((problem as NodeJS.ErrnoException).code === "ENOENT") return undefined
			throw problem
		}
	}
	const found = Bun.which("rg") ?? process.env.OPENCODE_RIPGREP_PATH ?? kept()
	if (!found) throw new Error("This folder has files that can't be read without a question, and the program that would leave them out of a search (rg) wasn't found. Search in single files, or in a folder without such files.")
	return found
}

/** Goes through what the program prints, each piece up to `end`, until `each` says that it is enough. */
async function run(folder: string, args: string[], end: number, signal: AbortSignal | undefined, each: (piece: Buffer) => boolean) {
	const timer = AbortSignal.timeout(LIMIT_MS)
	const child = Bun.spawn([program(), "--no-config", ...args], { cwd: folder, stdin: "ignore", stdout: "pipe", stderr: "pipe", signal: signal ? AbortSignal.any([signal, timer]) : timer })
	const said = new Response(child.stderr).text()
	// A piece can come in very many chunks, so it is only put together once.
	let begun: Buffer[] = []
	for await (const part of child.stdout) {
		let chunk = Buffer.from(part.buffer, part.byteOffset, part.byteLength)
		for (let at = chunk.indexOf(end); at >= 0; at = chunk.indexOf(end)) {
			const enough = each(Buffer.concat([...begun, chunk.subarray(0, at)]))
			begun = []
			chunk = chunk.subarray(at + 1)
			if (!enough) continue
			child.kill()
			await child.exited
			return
		}
		if (chunk.length > 0) begun.push(chunk)
	}
	const code = await child.exited
	signal?.throwIfAborted()
	if (timer.aborted) throw new Error("The search took too long. Use a more specific path or pattern.")
	// 1: nothing was found. 2: some file couldn't be read, or an argument is wrong. OpenCode's own search has told by then about the
	// pattern, but knows nothing of what the agent wrote as `include`.
	const glob = code === 2 && /^(?:rg: )?error parsing glob (.*)/s.exec(await said)
	if (glob) throw new Error(`Invalid glob in include ${glob[1]!.trimEnd()}`)
	if (code !== 0 && code !== 1 && code !== 2) throw new Error(`The search failed: ${(await said).trim() || `rg ended with ${code}`}`)
}

const scope = (include: string | undefined) => ["--hidden", "--no-messages", ...(include ? [`--glob=${include}`] : []), "--glob=!**/.git/**"]

export interface File {
	path: string
	/** Its name when that may be no text. */
	bytes?: Buffer
}

/** The files that a search would go through, from `folder`. It opens none of them. `ignored`: also those that a `.gitignore` or an
 * `.ignore` has it leave out. */
export async function files(folder: string, include: string | undefined, { ignored = false, signal }: { ignored?: boolean; signal?: AbortSignal } = {}): Promise<File[]> {
	const found: File[] = []
	await run(folder, ["--files", "--null", ...(ignored ? ["--no-ignore"] : []), ...scope(include), "."], 0, signal, (piece) => {
		const name = piece.subarray(piece[0] === 46 && (piece[1] === 47 || piece[1] === 92) ? 2 : 0)
		const path = name.toString()
		found.push(path.includes("\ufffd") ? { path, bytes: name } : { path })
		return false
	})
	return found
}

/** A pattern that fits only this file. White space at the end doesn't count unless it stands in brackets. */
function only({ path, bytes }: File): string {
	// A name that is no text can't be written as an argument, so each odd byte in it counts as any.
	const name = !bytes || Buffer.from(path).equals(bytes) ? path : [...bytes].map((byte) => (byte < 128 ? String.fromCharCode(byte) : "\0")).join("")
	return `/${(process.platform === "win32" ? name.replaceAll("\\", "/") : name).replace(/[*?[\]{}\s]/g, "[$&]").replaceAll("\\", "\\\\").replaceAll("\0", "?")}`
}

type Data = { text: string } | { bytes: string }
const bytes = (data: Data) => ("text" in data ? Buffer.from(data.text) : Buffer.from(data.bytes, "base64"))

function cut(line: Data, at: number): string {
	const whole = bytes(line)
	const text = whole.toString()
	if (text.length <= LINE) return text
	const match = whole.subarray(0, at).toString().length
	const start = Math.max(0, Math.min(match - LINE / 2, text.length - LINE))
	return `${start > 0 ? "..." : ""}${text.slice(start, start + LINE)}${start + LINE < text.length ? "..." : ""}`
}

/** The first `most` lines that fit, in all files but `without`. */
export async function search(folder: string, { pattern, include, literal, caseSensitive }: Wanted, without: readonly File[], most: number, signal?: AbortSignal): Promise<Match[]> {
	const names = without.map((file) => `--glob=!${only(file)}`)
	if (names.length > MOST || names.reduce((sum, name) => sum + Buffer.byteLength(name), 0) > MOST_BYTES) throw new Error(`This folder has ${without.length} files that can't be read without a question, too many to leave out of a search. Search in a smaller folder.`)
	const found: Match[] = []
	const how = [...(literal ? ["--fixed-strings"] : []), ...(caseSensitive === false ? ["--ignore-case"] : [])]
	await run(folder, ["--json", ...how, ...scope(include), ...names, "--", pattern, "."], 10, signal, (piece) => {
		const { type, data } = JSON.parse(piece.toString())
		if (type !== "match") return false
		found.push({
			entry: { path: bytes(data.path).toString().replace(/^\.[\\/]/, ""), type: "file" },
			line: data.line_number,
			offset: data.absolute_offset,
			text: cut(data.lines, data.submatches[0]?.start ?? 0),
			submatches: data.submatches.slice(0, SUBMATCHES).map(({ match, start, end }: { match: Data; start: number; end: number }) => ({ text: bytes(match).toString(), start, end })),
		})
		return found.length >= most
	})
	return found
}
