// Which Claude Code is installed, and a newer one. It says which Claude models there are, so an old one doesn't have the newest.
//
// It updates itself (`claude update`), however it was installed. On its stable channel that installs the stable version, also when
// a newer one is there, and then models would go. So what it would do is known before the click, and an older version is never installed.

import { homedir } from "node:os"
import { join } from "node:path"
import { Problem } from "../problem.ts"
import { request, said, server } from "./proton.ts"
import type { At, Row } from "./rows.ts"

const CLAUDE = "claude"
/** Where Claude Code itself looks for its newest versions. */
const RELEASES = "https://downloads.claude.ai/claude-code-releases"
/** How long that may take, and how long its answer counts: the page looks each time that the window comes to the front. */
const ASK_MS = 5000
const COUNTS_MS = 60 * 60_000
/** `claude doctor` also looks at other things over the network. */
const DOCTOR_MS = 60_000

interface Newest {
	latest: string
	stable: string
}
const known = new WeakMap<At, { at: number; newest: Newest }>()

const isVersion = (text: string) => /^\d+\.\d+\.\d+$/.test(text)
const isNewer = (one: string, other: string) => Bun.semver.order(one, other) > 0
const installed = (at: At) => at.computer.version(CLAUDE).match(/^\d+\.\d+\.\d+/)?.[0]

/** Nobody is told anything but that somebody asks. `undefined`: that can't be told now. */
async function newest(at: At): Promise<Newest | undefined> {
	const before = known.get(at)
	if (before && Date.now() - before.at < COUNTS_MS) return before.newest
	const ask = async (channel: string) => {
		const response = await at.fetch(`${RELEASES}/${channel}`, { redirect: "error", signal: AbortSignal.timeout(ASK_MS) })
		const text = (await response.text()).trim()
		if (!response.ok || !isVersion(text)) throw new Error("It isn't a version.")
		return text
	}
	try {
		const [latest, stable] = await Promise.all([ask("latest"), ask("stable")])
		known.set(at, { at: Date.now(), newest: { latest, stable } })
		return { latest, stable }
	} catch {
		return undefined
	}
}

/** Whether the user's settings of Claude Code name the stable channel. What an organization sets isn't seen here, so the click asks
 * Claude Code itself. */
function isStable(at: At) {
	const text = at.read(join(process.env.CLAUDE_CONFIG_DIR || join(homedir(), ".claude"), "settings.json"))
	try {
		return (JSON.parse(text ?? "{}") as { autoUpdatesChannel?: string }).autoUpdatesChannel === "stable"
	} catch {
		return false
	}
}

interface Plan {
	to: string
	command: string[]
	shows: string
	says: string
}

/** What a click would do. Without a command there is nothing newer, or no button gets it. */
function plan(at: At, version: string, { latest, stable }: Newest): Partial<Plan> & { says: string } {
	if (!isNewer(latest, version)) return { says: `Claude Code ${version} is the newest.` }
	const update = [CLAUDE, "update"]
	if (!isStable(at)) return { says: `Claude Code ${version} is there, and ${latest} is out.`, to: latest, command: update, shows: `Runs claude update, which installs ${latest} the way it was installed before. Chats that go on keep running.` }
	const later = `You have set Claude Code to its stable channel, where new versions, and with them new models, come some days later. It is at ${stable}, and ${latest} is out.`
	if (isNewer(stable, version)) return { says: `Claude Code ${version} is there. ${later}`, to: stable, command: update, shows: `Runs claude update, which installs ${stable}. Chats that go on keep running.` }
	// Only its own installer has versions to pick from. Any other way would leave a second Claude Code beside the first.
	const path = at.computer.which(CLAUDE)
	const isOwn = path !== null && at.real(path).includes("/claude/versions/")
	if (!isOwn) return { says: `Claude Code ${version} is there. ${later}` }
	return { says: `Claude Code ${version} is there. ${later}`, to: latest, command: [CLAUDE, "install", latest], shows: `Runs claude install ${latest}, once. Your setting for the stable channel stays, so Claude Code may go back to the stable version when it updates itself. Chats that go on keep running.` }
}

export const claudeUpdate: Row = {
	id: "claude_update",
	group: "extra",
	title: "Claude Code's version",
	why: "Claude Code says which Claude models there are, so a new model comes with a new version of it.",
	async check(at) {
		if (!at.computer.which(CLAUDE)) return { state: "unknown", says: "Claude Code isn't installed. You need it only for a Claude subscription." }
		const version = installed(at)
		if (!version) return { state: "unknown", says: "Claude Code doesn't say which version it is." }
		const now = await newest(at)
		if (!now) return { state: "unknown", says: `Claude Code ${version} is there. Whether there is a newer one can't be asked now.` }
		const { says, shows, to } = plan(at, version, now)
		return { state: "there", says, ...(shows && { shows, button: `Update to ${to}` }) }
	},
	async do(at, _, say) {
		const before = installed(at)
		const now = await newest(at)
		if (!before || !now) throw new Problem("Whether there is a newer version can't be asked now. Try again later.")
		const { command, to } = plan(at, before, now)
		if (!command || !to) return
		// The stable version would be an older one. Claude Code knows best which channel counts, such as one that an organization sets.
		const channel = command[1] === "update" && !isNewer(now.stable, before) ? /^\s*Auto-update channel: *(\w+)/m.exec((await at.run([CLAUDE, "doctor"], undefined, { limit: DOCTOR_MS })).out)?.[1] ?? "" : "latest"
		if (channel !== "latest")
			throw new Problem(`Nothing was changed. ${channel ? `Claude Code says that it follows its channel "${channel}"` : "Claude Code doesn't say which channel it follows"}, so an update could install an older version than ${before}.`)
		const { out: wrote, errors } = await at.run(command, say, { whole: true })
		const after = installed(at)
		if (!after) throw new Problem(`Claude Code doesn't say its version any more. Run claude doctor in a terminal. ${said(wrote || errors)}`)
		if (isNewer(before, after)) throw new Problem(`Claude Code went back from ${before} to ${after}. Its channel at the time decides that: claude doctor in a terminal says which it is.`)
		if (after === before) throw new Problem(`Claude Code is still ${before}. It says: ${said(wrote || errors).split("\n").slice(-6).join("\n")}`)
		say(`Claude Code is ${after} now.`)
		if (at.server) await readAnew(at).catch(() => { throw new Problem(`Claude Code is ${after} now, but the app didn't read its models again. That happens with your next new channel with a Claude model, or with "Check again" on the page "AI providers".`) })
	},
}

interface Connection {
	type: string
	id?: string
	label: string
	method?: string
}

/** Has OpenCode ask Claude Code for its models again. It does that when it is connected anew, and in no other way while it runs.
 * Whoever is signed in stays the same: OpenCode only notes that Claude Code is used. `crates/opencode/src/accounts.rs` does the same. */
async function readAnew(at: At) {
	const { data } = await server<{ data: { methods: { id?: string; type: string }[]; connections: Connection[] } }>(at, "integration/claude-agent")
	const [used] = data.connections
	const method = data.methods.find(({ type }) => type === "external")?.id
	// Nobody connected it, or a key is used.
	if (!used?.id || used.type !== "credential" || used.method !== "external" || !method) return
	await request(at, "POST", "integration/claude-agent/connect/external", { methodID: method })
	await request(at, "DELETE", `credential/${used.id}`)
	const { data: now } = await server<{ data: { connections: Connection[] } }>(at, "integration/claude-agent")
	await request(at, "PATCH", `credential/${now.connections[0]!.id}`, { label: used.label })
}
