// Puts our `git` in front of the real one for OpenCode's server. README.md says why.

import { accessSync, constants } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

const FOLDER = dirname(fileURLToPath(import.meta.url))

/** What the server gets for it. Without our `git` it doesn't start: nobody would notice that the real one runs. */
export function inFront(env: Record<string, string | undefined>) {
	accessSync(join(FOLDER, "git"), constants.X_OK)
	return { ...env, PATH: [FOLDER, env.PATH].filter(Boolean).join(":") }
}

/** The `PATH` as it was before, for commands of agents and of the project. */
export const withoutFront = (path: string) => path.split(":").filter((folder) => folder !== FOLDER).join(":")

/** For a Git that a plugin of ours runs through another program, so that it isn't the server's own child. */
export const OURS = { PROJECTILE_COMMITTING_FRONT: "1" }
