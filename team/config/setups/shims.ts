// The small programs that the plugin puts in front of others: a shell that hides secrets (mask.ts), and one for each tool
// that agents may not use at all. The second also stops what the judge can't see, such as a script that starts the tool
// by its name. They are written to a folder that only the user can read, and hold no secret.

import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { basename, join } from "node:path"
import { HARMLESS, WHY as ITSELF } from "./itself.ts"

const quoted = (text: string) => `'${text.replaceAll("'", "'\\''")}'`

/** What a shell fetches. */
export interface Handed {
	/** The real one. */
	shell: string
	/** The secrets, by their variables. */
	secrets: Record<string, string>
	/** What else is hidden. The command doesn't get it. */
	hide: string[]
}

/** A shell that nobody started for this long isn't started any more. */
const WAIT_MS = 60_000

export class Shims {
	#folder: string | undefined
	#server: ReturnType<typeof Bun.serve> | undefined
	readonly #tickets = new Map<string, () => Handed>()

	/** The path of a shell that behaves like `shell`, adds the secrets to the variables, and hides them in what comes out.
	 * It works once, and fetches what it needs from here (mask.ts). So the values are in nothing that OpenCode gets, and a
	 * command for which OpenCode takes another shell goes without them. */
	shell(shell: string, handed: Omit<Handed, "shell">) {
		const mask = join(import.meta.dir, "mask.ts")
		const ticket = crypto.randomUUID()
		const path = this.#write(ticket, basename(shell), "")
		const server = this.#serving()
		writeFileSync(path, `#!/bin/sh\nBUN_BE_BUN=1 PROJECTILE_COMMITTING_SOCKET=${quoted(server)} PROJECTILE_COMMITTING_TICKET=${ticket} exec ${quoted(process.execPath)} ${quoted(mask)} "$@"\n`)
		const taken = () => {
			clearTimeout(timer)
			this.#tickets.delete(ticket)
			rmSync(join(path, ".."), { recursive: true, force: true })
			return { shell: Bun.which(shell) ?? shell, ...handed }
		}
		const timer = setTimeout(taken, WAIT_MS)
		timer.unref()
		this.#tickets.set(ticket, taken)
		return path
	}

	/** The path of a shell that runs nothing and says why. */
	stopping(shell: string, says: string) {
		return this.#write(`says-${Bun.hash(says).toString(36)}`, basename(shell), `echo ${quoted(says)} >&2\nexit 1`)
	}

	#serving() {
		const path = join(this.#folder!, "socket")
		if (this.#server && existsSync(path)) return path
		this.#server?.stop(true)
		this.#server = Bun.serve({
			unix: path,
			fetch: (request) => {
				const handed = this.#tickets.get(new URL(request.url).pathname.slice(1))?.()
				return handed ? Response.json(handed) : new Response(null, { status: 404 })
			},
		})
		return path
	}

	/** A folder for the front of `PATH`, with a program in place of each of these tools that only says no. `opencode` is
	 * always among them, and lets through what itself.ts calls harmless. `path` is where the programs are. */
	refusing(tools: string[], path: string) {
		const real = Bun.which("opencode", { PATH: path })
		const set = `never-${Bun.hash([real, ...tools].join("\n")).toString(36)}`
		const passes = real && `case "$*" in ${HARMLESS.map((words) => `"${words}"`).join("|")}) exec ${quoted(real)} "$@";; esac\n`
		this.#write(set, "opencode", `${passes ?? ""}echo ${quoted(ITSELF)} >&2\nexit 126`)
		for (const tool of tools) this.#write(set, tool, `echo ${quoted(`${tool}: agents may not use this in this project. The user decides that on the page of the project's setup.`)} >&2\nexit 126`)
		return join(this.#folder!, set)
	}

	clear() {
		this.#server?.stop(true)
		this.#server = undefined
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
