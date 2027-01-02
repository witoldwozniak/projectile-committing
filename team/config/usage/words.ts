// What the Coordinator reads of the limits. The names are those that the app shows (crates/projects/src/usage.rs), and so is how a
// number is rounded and when one counts as old.
//
// The reasons come from the programs of Claude and ChatGPT too, which may name an account in them. So no reason is passed on: each is
// told in words of this file, by how it begins (crates/opencode/src/usage.rs and computer.rs).

import type { Limit, Looked, Plan } from "./ask.ts"

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR
/** Twice as long as an answer is kept. */
const OLD = 10 * MINUTE

const count = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`

/** "2 hours 5 minutes". */
function long(time: number): string {
	if (time < MINUTE) return "less than a minute"
	const [days, hours, minutes] = [Math.floor(time / DAY), Math.floor((time % DAY) / HOUR), Math.floor((time % HOUR) / MINUTE)]
	const parts = days > 0 ? [days && count(days, "day"), hours && count(hours, "hour")] : [hours && count(hours, "hour"), minutes && count(minutes, "minute")]
	return parts.filter(Boolean).join(" ")
}

/** "2026-01-05 10:00", by the clock of this computer. */
function moment(at: number): string {
	const date = new Date(at)
	const two = (n: number) => String(n).padStart(2, "0")
	return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())} ${two(date.getHours())}:${two(date.getMinutes())}`
}

/** A name that a program gave, unless it could be something else: an address, a key, or a whole text. */
function named(name: unknown, otherwise: string): string {
	const text = typeof name === "string" ? name.trim() : ""
	return text === "" || text.length > 60 || /[@\p{C}]|[\w-]{24,}/u.test(text) ? otherwise : text
}

function limit({ name, percent, renews, used_up }: Limit, now: number): string {
	const says = (what: string) => `- ${named(name, "A limit without a name")}: ${what}`
	const known = typeof percent === "number" && Number.isFinite(percent)
	const resets = typeof renews === "number" && Number.isFinite(renews)
	// The number is that of the time before the reset.
	if (resets && renews <= now) return says(`unknown. It was reset at ${moment(renews)}, and what was used since hasn't been read yet.`)
	const used = used_up ? "used up, nothing is left" : known ? `${Math.min(Math.round(Math.max(percent, 0)), 99)}% used` : "unknown, the provider gives no number"
	return says(`${used}. ${resets ? `Resets at ${moment(renews)}, in ${long(renews - now)}.` : "The provider doesn't say when it resets."}`)
}

function plan({ name, limits }: Plan, read: string, now: number): string {
	const all = limits.length > 0 ? limits.map((one) => limit(one, now)) : ["- The provider doesn't tell its limits, so they are unknown."]
	return [`${named(name, "A plan without a name")}, read ${read}:`, ...all].join("\n")
}

const PLANS: Record<string, string> = { claude: "Claude", "Claude Code": "Claude", codex: "ChatGPT", Codex: "ChatGPT" }
const OF_PROGRAM = /^(claude|codex|Claude Code|Codex) (didn't answer in time|ended without an answer|didn't start|didn't listen|didn't say its limits|said its limits in a way)/
const WHY: Record<string, string> = {
	"didn't answer in time": "its program didn't answer in time.",
	"ended without an answer": "its program ended without an answer.",
	"didn't start": "its program couldn't be started.",
	"didn't listen": "its program ended before it could be asked.",
	"said its limits in a way": "its program answered in a way that the app doesn't understand. Another version of it may be needed.",
}

/** What an error is about, as far as its words give that away. */
function guess(text: string): string {
	for (const [words, sounds] of [
		[/auth|sign|log(ged)? ?(in|out)|credential|token|expired|\b40[13]\b/i, " It sounds like a sign-in that doesn't hold any more."],
		[/\b429\b|rate.?limit|too many/i, " It sounds like it was asked too often."],
		[/network|connect|offline|reach|resolve|ENOTFOUND|ECONN|timed? ?out|\b50\d\b/i, " It sounds like its service can't be reached."],
	] as const) if (words.test(text)) return sounds
	return ""
}

function reason(line: string): string {
	const [, program, what] = OF_PROGRAM.exec(line) ?? []
	if (program && what) return `${PLANS[program]}: unknown, because ${WHY[what] ?? `its program gave an error instead.${guess(line.slice(line.indexOf(":") + 1))}`}`
	if (line.startsWith("The limits of OpenCode Go couldn't be read")) return "OpenCode: unknown, because the app's own server didn't tell them."
	if (line.startsWith("The agents aren't there yet")) return "All plans: unknown, because the app is still starting."
	return "Something else couldn't be read either, for a reason that isn't known here."
}

const reasons = (text: string) => [...new Set(text.split("\n").filter((line) => line.trim() !== "").map(reason))].map((line) => `- ${line}`).join("\n")

/** Where the user finds what isn't passed on. */
const PAGE = "The page Usage in the app may say more, which the user can read."

export function words({ plans, age, missing, refused }: Looked, now: number): string {
	if (!plans || age === undefined) return `Nothing is known of the limits. That doesn't mean that nothing is used.\n${reasons(refused ?? "")}\n${PAGE}`
	const read = `${long(age)} ago`
	const said: string[] = []
	if (refused !== undefined || age > OLD) said.push(`These are OLD numbers, from ${read}. What was used since isn't in them.${refused === undefined ? "" : ` They couldn't be read again:\n${reasons(refused)}`}`)
	said.push(...plans.map((one) => plan(one, read, now)))
	if (missing !== undefined) said.push(`Couldn't be read, which doesn't mean that nothing is used:\n${reasons(missing)}`)
	if (plans.length === 0 && missing === undefined) said.push("No subscription is known, so nothing is known of any limit.")
	said.push(`${missing === undefined && refused === undefined ? "" : `${PAGE} `}A plan that nobody is signed in to on this computer isn't listed.`)
	return said.join("\n\n")
}
