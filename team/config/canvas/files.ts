// Which files and folders a display can show.

import { realpath, stat } from "node:fs/promises"
import { isAbsolute, relative, resolve, sep } from "node:path"
import { Refusal } from "./layout.ts"

/**
 * The path of `file` inside `directory`, as the window asks the server for it. The server hands out nothing else. The
 * directory itself is the folder with an empty path.
 */
export async function inside(directory: string, file: string, kind: "file" | "folder" = "file"): Promise<string> {
	const path = resolve(directory, file)
	const missing = () => new Refusal(`There is no ${kind} ${JSON.stringify(file)}.`)
	const [root, real] = await Promise.all([
		realpath(directory),
		realpath(path).catch((problem: NodeJS.ErrnoException) => {
			if (problem.code === "ENOENT" || problem.code === "ENOTDIR") throw missing()
			throw problem
		}),
	])
	if (kind === "folder" && real === root) return ""
	if (!isIn(root, real))
		throw new Refusal(`${JSON.stringify(file)} is outside the project ${directory}. The canvas shows what is in the project only.`)
	const is = await stat(real)
	if (kind === "file" ? !is.isFile() : !is.isDirectory()) throw new Refusal(`${JSON.stringify(file)} is not a ${kind}.`)
	// The path that was asked for, so a link keeps its own name. One that leads here through a link elsewhere has none.
	return (isIn(directory, path) ? relative(directory, path) : relative(root, real)).split(sep).join("/")
}

export function isIn(directory: string, path: string) {
	const way = relative(directory, path)
	return way !== "" && way !== ".." && !way.startsWith(`..${sep}`) && !isAbsolute(way)
}
