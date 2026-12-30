// Whether the computer runs on its battery, and how much is left.

import { existsSync, readdirSync, readFileSync } from "node:fs"
import { join } from "node:path"

/** Below this, a build may empty it. */
const LOW = 40

/** What the user should know before a long build. Nothing on mains power, and without a battery. */
export function battery(folder = "/sys/class/power_supply"): string | undefined {
	if (!existsSync(folder)) return
	const read = (name: string, what: string) => {
		const file = join(folder, name, what)
		return existsSync(file) ? readFileSync(file, "utf8").trim() : undefined
	}
	const all = readdirSync(folder)
	// A mouse has a battery too.
	const own = all.filter((name) => read(name, "type") === "Battery" && read(name, "scope") !== "Device")
	if (own.length === 0 || all.some((name) => read(name, "type") !== "Battery" && read(name, "online") === "1")) return
	const left = Math.min(...own.map((name) => Number(read(name, "capacity") ?? 100)))
	return left < LOW ? `The battery has ${left}% left, and a build takes a lot. Better plug the computer in first.` : "The computer runs on its battery, and a build takes a lot of it."
}
