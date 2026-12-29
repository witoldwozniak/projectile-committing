// A search in a folder that never opens certain files. OpenCode's own goes through all of them, and takes one name at most to
// leave out. With what it finds in them left out afterwards, their number would still tell an agent whether its guess was right.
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

const LINE = 2000
const SUBMATCHES = 100
const LIMIT_MS = 30_000
/** So many files can be named to the program at once. */
const MOST = 5000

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
	let rest = Buffer.alloc(0)
	for await (const chunk of child.stdout) {
		rest = Buffer.concat([rest, chunk])
		for (let at = rest.indexOf(end); at >= 0; at = rest.indexOf(end)) {
			const enough = each(rest.subarray(0, at))
			rest = rest.subarray(at + 1)
			if (!enough) continue
			child.kill()
			await child.exited
			return
		}
	}
	const code = await child.exited
	signal?.throwIfAborted()
	if (timer.aborted) throw new Error("The search took too long. Use a more specific path or pattern.")
	// 1: nothing was found. 2: some file couldn't be read, or an argument is wrong, which OpenCode's own search has told by then.
	if (code !== 0 && code !== 1 && code !== 2) throw new Error(`The search failed: ${(await said).trim() || `rg ended with ${code}`}`)
}

const scope = (include: string | undefined) => ["--hidden", "--no-messages", ...(include ? [`--glob=${include}`] : []), "--glob=!**/.git/**"]

/** The files that a search would go through, from `folder`. It opens none of them. */
export async function files(folder: string, include: string | undefined, signal?: AbortSignal): Promise<string[]> {
	const found: string[] = []
	await run(folder, ["--files", "--null", ...scope(include), "."], 0, signal, (path) => {
		found.push(path.toString().replace(/^\.[\\/]/, ""))
		return false
	})
	return found
}

/** A path as a pattern that fits only itself. */
const only = (path: string) => `/${(process.platform === "win32" ? path.replaceAll("\\", "/") : path).replace(/[*?[\]{}]/g, "[$&]").replaceAll("\\", "\\\\")}`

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
export async function search(folder: string, { pattern, include, literal, caseSensitive }: Wanted, without: readonly string[], most: number, signal?: AbortSignal): Promise<Match[]> {
	if (without.length > MOST) throw new Error(`This folder has ${without.length} files that can't be read without a question, too many to leave out of a search. Search in a smaller folder.`)
	const found: Match[] = []
	const how = [...(literal ? ["--fixed-strings"] : []), ...(caseSensitive === false ? ["--ignore-case"] : [])]
	await run(folder, ["--json", ...how, ...scope(include), ...without.map((path) => `--glob=!${only(path)}`), "--", pattern, "."], 10, signal, (piece) => {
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
