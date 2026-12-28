// The small programs that the plugin puts in front of others: a shell that hides secrets (mask.ts), and one for each tool
// that agents may not use at all. The second also stops what the judge can't see, such as a script that starts the tool
// by its name. They are written to a folder that only the user can read, and hold no secret.

import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { basename, join } from "node:path"

const quoted = (text: string) => `'${text.replaceAll("'", "'\\''")}'`

export class Shims {
	#folder: string | undefined

	/** The path of a shell that behaves like `shell` and hides secrets. Its name is the same, because OpenCode reads it. */
	shell(shell: string) {
		const mask = join(import.meta.dir, "mask.ts")
		return this.#write("shell", basename(shell), `BUN_BE_BUN=1 exec ${quoted(process.execPath)} ${quoted(mask)} "$@"`)
	}

	/** The path of a shell that behaves like `shell` and first says something, beside the command's own output. */
	saying(shell: string, says: string) {
		return this.#write(`says-${Bun.hash(`${shell}\n${says}`).toString(36)}`, basename(shell), `echo ${quoted(says)} >&2\nexec ${quoted(Bun.which(shell) ?? shell)} "$@"`)
	}

	/** A folder for the front of `PATH`, with a program in place of each of these tools that only says no. */
	refusing(tools: string[]) {
		if (tools.length === 0) return undefined
		const set = `never-${Bun.hash(tools.join("\n")).toString(36)}`
		for (const tool of tools) this.#write(set, tool, `echo ${quoted(`${tool}: agents may not use this in this project. The user decides that on the page of the project's setup.`)} >&2\nexit 126`)
		return join(this.#folder!, set)
	}

	clear() {
		if (this.#folder) rmSync(this.#folder, { recursive: true, force: true })
		this.#folder = undefined
	}

	#write(folder: string, name: string, script: string) {
		// The system may clean the folder up while the server runs.
		if (!this.#folder || !existsSync(this.#folder)) this.#folder = mkdtempSync(join(tmpdir(), "projectile-committing-"))
		const path = join(this.#folder, folder, name)
		if (!existsSync(path)) {
			mkdirSync(join(this.#folder, folder), { recursive: true, mode: 0o700 })
			writeFileSync(path, `#!/bin/sh\n${script}\n`, { mode: 0o700 })
		}
		return path
	}
}
