// What a server that ended by itself left running: the commands of its agents. The agents are told that they were
// interrupted and do that work again, so nothing of the first time may still be at it.

import { readdirSync, readFileSync } from "node:fs"

/** How long a command has to end by itself. */
const ENDS_MS = 2000

/** Ends the commands that agents ran on the server with the process `server`. What the user runs in terminals stays. */
export async function endCommands(server: number) {
	const end = Date.now() + ENDS_MS
	let asked = new Set<number>()
	while (Date.now() < end) {
		const left = commands(server)
		if (left.length === 0) return
		for (const pid of left) if (!asked.has(pid)) kill(pid, "SIGTERM")
		asked = new Set(left)
		await Bun.sleep(50)
	}
	for (const pid of commands(server)) kill(pid, "SIGKILL")
}

function commands(server: number) {
	return readdirSync("/proc").map(Number).filter((pid) => {
		if (!pid) return false
		try {
			// `front/front.ts` names the server there, and OpenCode the conversation. A terminal of the user has none.
			const variables = readFileSync(`/proc/${pid}/environ`, "utf8").split("\0")
			return variables.includes(`GIT_FRONT_SERVER=${server}`) && variables.some((one) => one.startsWith("OPENCODE_SESSION_ID="))
		} catch {
			// It just ended, or is another user's.
			return false
		}
	})
}

/** Ends a process that may have ended by itself. */
export function kill(pid: number, signal: NodeJS.Signals) {
	try {
		process.kill(pid, signal)
	} catch (problem) {
		if ((problem as NodeJS.ErrnoException).code !== "ESRCH") throw problem
	}
}
