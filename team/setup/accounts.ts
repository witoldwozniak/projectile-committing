// The user's sign-ins at Proton Pass and in Claude Code, and the team's token for GitHub.
//
// The user's own sign-in at Proton Pass is used only when they click here, and when the team starts. So a look at the rows,
// which happens each time the window comes to the front, never asks Proton Pass: it says what was found out at the last click.
// A secret goes to other programs only over their input, and to GitHub only in a header. No line that is said has one.

import { join } from "node:path"
import { repositoryOf } from "../config/pull-requests/github.ts"
import { WITHOUT_GITHUB } from "../config/setups/ours.ts"
import { Problem } from "../problem.ts"
import type { At, Row } from "./rows.ts"

const PASS = "pass-cli"
/** Where the start reads the token (`TOKEN` in ../start.ts). The item has the program's old name. */
const VAULT = "Agents"
const ITEM = "command-center-github"
const FIELD = "token"

/** How long Proton Pass may take to answer. */
const PASS_MS = 30_000
/** How long the user has for the page of Proton. */
const LOGIN_MS = 10 * 60_000
/** How long GitHub and the team's server may take. */
const ANSWER_MS = 15_000
const DAYS = 90

/** What the last click found out. */
interface Known {
	signedIn?: boolean
	/** Proton wants a second password, and `pass-cli` asks for that only in a terminal. */
	extra?: boolean
	/** The token that was there before still opens what it opened. */
	replaced?: boolean
}
const known = new WeakMap<At, Known>()
const knows = (at: At) => known.get(at) ?? known.set(at, {}).get(at)!

/** Without a token of GitHub in it: whoever is given one can repeat it when something goes wrong. */
const hidden = (words: string) => words.replace(/github_pat_\w*/g, "[hidden]")
/** What a program said about why it failed, without addresses: a page to sign in on is for the user alone. It is cut last, so
 * that no half of something hidden is left. */
const said = (errors: string) => hidden(errors).trim().replace(/https?:\/\/\S+/g, "(an address)").slice(-600)

const pass = (at: At, args: string[], input?: string) => at.run([PASS, ...args], undefined, { input, limit: PASS_MS })

/** The answer of `pass-cli`, or a {@link Problem} that begins with `what`. */
async function passed(at: At, what: string, args: string[], input?: string) {
	const { code, out, errors } = await pass(at, args, input)
	if (code !== 0) throw new Problem(`${what} ${said(errors) || "Proton Pass didn't say why."}`)
	return out
}

/** The first page in `line` that is on one of `hosts` or below it. Only such a page is offered to sign in on. */
export function pageOf(hosts: string[], line: string): string | undefined {
	for (const [word] of line.matchAll(/https:\/\/\S+/g)) {
		const address = URL.parse(word)
		if (address && !address.username && !address.port && hosts.some((host) => `.${address.hostname}`.endsWith(`.${host}`))) return address.href
	}
}
const PROTON = ["proton.me"]
const ANTHROPIC = ["claude.ai", "claude.com", "anthropic.com"]

export const protonPass: Row = {
	id: "proton_pass",
	group: "extra",
	title: "Proton Pass",
	why: "The team's token for GitHub and the secrets of your projects are kept there, and in no file.",
	async check(at) {
		if (!at.computer.which(PASS)) return { state: "missing", says: "`pass-cli` has to be installed first." }
		const { signedIn, extra } = knows(at)
		if (signedIn) return { state: "there", says: "You are signed in." }
		const looks = { button: "Check", shows: "Runs pass-cli info, which asks Proton Pass whether you are signed in." }
		if (extra) return { state: "missing", says: "Your account has an extra password, and pass-cli asks for that only in a terminal.", copy: `${PASS} login`, ...looks }
		if (signedIn === undefined) return { state: "unknown", says: "Your sign-in is used only when you click here, and when the team starts.", ...looks }
		return {
			state: "missing",
			says: "You aren't signed in, or Proton Pass can't be reached.",
			button: "Sign in",
			shows: "Runs pass-cli login. It names a page of Proton, which you open from here and sign in on. Your password goes to that page alone.",
		}
	},
	async do(at, _, say) {
		const know = knows(at)
		const looks = async () => (know.signedIn = (await pass(at, ["info"])).code === 0)
		if (know.signedIn === undefined || know.extra) {
			if (await looks()) know.extra = false
			return
		}
		const { code, errors } = await at.run(
			[PASS, "login"],
			(line) => {
				const address = pageOf(PROTON, line)
				if (address) say.link?.({ label: "Open Proton's page", address })
			},
			{ limit: LOGIN_MS },
		)
		if (await looks()) return
		if (/extra password/i.test(errors)) {
			know.extra = true
			return
		}
		throw new Problem(code === 0 ? "Proton Pass still says that nobody is signed in." : `The sign-in didn't work. ${said(errors) || "It took too long, or was given up."}`)
	},
}

/** The oldest Claude Code that OpenCode works with. */
const CLAUDE = "2.1.248"

export const claude: Row = {
	id: "claude",
	group: "extra",
	title: "Claude Code, for a Claude subscription",
	why: "Agents answer with a Claude subscription through it. It keeps its sign-in itself, and this app never reads that.",
	async check(at) {
		if (!at.computer.which("claude")) return { state: "missing", says: "It isn't installed. You need it only for a Claude subscription.", link: { label: "Open its instructions", address: "https://code.claude.com/docs/en/setup" } }
		const version = at.computer.version("claude").match(/^\d+\.\d+\.\d+/)?.[0]
		if (!version) return { state: "unknown", says: "It doesn't say which version it is." }
		if (Bun.semver.order(version, CLAUDE) < 0) return { state: "missing", says: `It is ${version}, and ${CLAUDE} or newer is needed.`, copy: "claude update" }
		const { out } = await at.run(["claude", "auth", "status"], undefined, { limit: ANSWER_MS })
		const signedIn = (() => {
			try {
				return (JSON.parse(out) as { loggedIn?: unknown }).loggedIn
			} catch {}
		})()
		if (signedIn === true) return { state: "there", says: `Claude Code ${version} says that you are signed in. Connect it on the page "Accounts", if it isn't yet.` }
		if (signedIn !== false) return { state: "unknown", says: `Claude Code ${version} doesn't say whether you are signed in.` }
		return {
			state: "missing",
			says: `Claude Code ${version} is there, and nobody is signed in.`,
			button: "Sign in",
			shows: "Runs claude auth login, which opens Claude's page in your browser. Your password goes to that page alone.",
		}
	},
	async do(at, _, say) {
		const { code } = await at.run(
			["claude", "auth", "login"],
			(line) => {
				const address = pageOf(ANTHROPIC, line)
				if (address) say.link?.({ label: "Open Claude's page", address })
			},
			{ limit: LOGIN_MS },
		)
		// What it writes can hold the page's address, so it isn't repeated.
		if (code !== 0) throw new Problem('The sign-in didn\'t work, took too long or was given up. "Sign in to Claude…" on the page "Accounts" does it in a terminal, where Claude Code says more.')
	},
}

const TOKENS = "https://github.com/settings/personal-access-tokens"
/** GitHub's page for a new token, with all filled in that its address allows. The repositories aren't among that. */
const NEW = `${TOKENS}/new?${new URLSearchParams({
	name: "Projectile Committing",
	description: "The team pushes branches, opens and merges pull requests, and sees whether the tests passed.",
	expires_in: String(DAYS),
	contents: "write",
	pull_requests: "write",
	actions: "read",
})}`

async function server<T>(at: At, path: string, input?: object): Promise<T> {
	const { url, password } = at.server!
	const query = new URLSearchParams({ "location[directory]": join(at.home, "project") })
	const response = await at.fetch(`${url}/api/${path}?${query}`, {
		method: input ? "POST" : "GET",
		redirect: "error",
		signal: AbortSignal.timeout(ANSWER_MS),
		headers: { authorization: `Basic ${btoa(`opencode:${password}`)}`, ...(input && { "content-type": "application/json" }) },
		body: input && JSON.stringify({ input }),
	})
	// What it answers can repeat what it was asked.
	if (!response.ok) throw new Problem(`The team's server answered ${response.status}.`)
	return (await response.json()) as T
}
const RPC = "rpc/projectile-committing.setups"

export const models: Row = {
	id: "models",
	group: "extra",
	title: "Model providers",
	why: "Agents answer with the models of a provider: with a key, or signed in with a subscription.",
	async check(at) {
		if (!at.server) return { state: "unknown", says: "You connect them once the team runs." }
		const { data } = await server<{ data: { name: string; source?: string; connections: unknown[] }[] }>(at, "integration")
		// Those of MCP servers belong to the tools.
		const connected = data.filter(({ source, connections }) => source !== "mcp" && connections.length > 0).map(({ name }) => name)
		const goes = { label: "Open Accounts", page: "accounts" } as const
		if (connected.length === 0) return { state: "missing", says: "None is connected, so no agent can answer yet.", goes }
		return { state: "there", says: `Connected: ${connected.join(", ")}.`, goes }
	},
}

export const tools: Row = {
	id: "tools",
	group: "extra",
	title: "Command-line tools for agents",
	why: "Agents can use tools such as `gh`, `cf` and `just`. None of them is needed.",
	async check(at) {
		if (!at.server) return { state: "unknown", says: "You pick them once the team runs." }
		return { state: "unknown", says: "Which are installed and signed in, and how far agents may go with each, is on a page of its own.", goes: { label: "Open it", page: "tools" } }
	},
}

/** The repositories on GitHub of the projects that the team knows. */
async function repositories(at: At) {
	const projects = await server<{ canonical: string }[]>(at, "project")
	const found = await Promise.all(
		projects
			.filter(({ canonical }) => canonical !== "/")
			.map(async ({ canonical }) => {
				const { out } = await at.run(["git", "-C", canonical, "config", "--get", "remote.origin.url"])
				try {
					return [repositoryOf(out)]
				} catch {
					// It is elsewhere than on GitHub, or nowhere.
					return []
				}
			}),
	)
	return [...new Set(found.flat())].sort()
}

/** Asks GitHub, which gets the token in a header and nowhere else. */
async function gitHub(at: At, token: string, path: string, body?: object) {
	try {
		const response = await at.fetch(`https://api.github.com/${path}`, {
			method: body ? "POST" : "GET",
			redirect: "error",
			signal: AbortSignal.timeout(ANSWER_MS),
			headers: { authorization: `Bearer ${token}`, accept: "application/vnd.github+json", "x-github-api-version": "2022-11-28", "user-agent": "projectile-committing" },
			body: body && JSON.stringify(body),
		})
		const { message } = (await response.json().catch(() => ({}))) as { message?: string }
		return { status: response.status, message: hidden(String(message ?? "")) }
	} catch {
		throw new Problem("GitHub can't be reached, so the token wasn't tried and isn't saved.")
	}
}

/** Refuses a token that GitHub doesn't take, or that surely lacks something. What can't be told is left to the first use. */
async function tried(at: At, token: string, repositories: string[]) {
	const { status, message } = await gitHub(at, token, "user")
	if (status === 401) throw new Problem("GitHub doesn't know this token. Copy it once more, or make a new one.")
	if (status !== 200) throw new Problem(`GitHub answered ${status} to this token, so it isn't saved. ${message}`)
	for (const repository of repositories) {
		const seen = await gitHub(at, token, `repos/${repository}`)
		if (seen.status === 404 || seen.status === 403)
			throw new Problem(`This token doesn't open ${repository}. Pick it on GitHub's page under "Repository access". If it belongs to an organization, that may have to approve the token first.`)
		// Nothing can be made of an empty request, so GitHub refuses it either way, and says whether that is for the token.
		const lacks: string[] = []
		for (const [permission, path, body] of [
			["Contents: Read and write", "git/refs", {}],
			["Pull requests: Read and write", "pulls", {}],
			["Actions: Read-only", "actions/runs?per_page=1", undefined],
		] as const) {
			const { status, message } = await gitHub(at, token, `repos/${repository}/${path}`, body)
			if (status === 403 && /not accessible by personal access token/i.test(message)) lacks.push(permission)
		}
		if (lacks.length > 0) throw new Problem(`This token may do too little in ${repository}. It lacks: ${lacks.join(", ")}.`)
	}
}

/** The names in a list of `pass-cli`. */
function names(out: string, of: "vaults" | "items", key: "name" | "title") {
	try {
		const found = JSON.parse(out)
		const all = (Array.isArray(found) ? found : found[of]).map((one: Record<string, unknown>) => one[key])
		if (all.every((name: unknown) => typeof name === "string")) return all as string[]
	} catch {}
	throw new Problem(`This app doesn't understand how pass-cli lists ${of}, so nothing was changed. Is pass-cli newer than the app?`)
}

/** Puts it where the start reads it. One that was there keeps its item, under another name. Returns whether there was one. */
async function save(at: At, token: string) {
	const vaults = names(await passed(at, "Your vaults can't be listed.", ["vault", "list", "--output", "json"]), "vaults", "name")
	if (!vaults.includes(VAULT)) await passed(at, `The vault ${VAULT} can't be made.`, ["vault", "create", "--name", VAULT])
	const items = names(await passed(at, `The vault ${VAULT} can't be read.`, ["item", "list", "--vault-name", VAULT, "--output", "json"]), "items", "title")
	const had = items.filter((title) => title === ITEM).length
	if (had > 1) throw new Problem(`The vault ${VAULT} has several items called ${ITEM}. Rename all but one in Proton Pass, then try again.`)
	const rename = (from: string, to: string) =>
		passed(at, `The old item can't be renamed.`, ["item", "update", "--vault-name", VAULT, "--item-title", from, "--field", `title=${to}`])
	const old = `${ITEM}, replaced ${new Date().toISOString().slice(0, 19).replace("T", " ")}`
	if (had) await rename(ITEM, old)
	try {
		const item = { title: ITEM, note: "The team of Projectile Committing works on GitHub with it.", extra_fields: [{ kind: "hidden", title: FIELD, value: token }] }
		await passed(at, "Proton Pass didn't save the token.", ["item", "create", "note", "--vault-name", VAULT, "--from-template", "-"], JSON.stringify(item))
	} catch (problem) {
		// The next start would find none.
		if (had)
			await rename(old, ITEM).catch(() => {
				throw new Problem(`${(problem as Error).message}\n\nThe token that was there is called "${old}" in the vault ${VAULT} now. Name it ${ITEM} again in Proton Pass: the start looks for that name.`)
			})
		throw problem
	}
	const kept = await passed(at, "The token was saved, but can't be read again.", ["item", "view", `pass://${VAULT}/${ITEM}/${FIELD}`])
	if (kept.trim() !== token) throw new Problem(`The token was saved, but ${ITEM} in the vault ${VAULT} holds something else. Look at it in Proton Pass.`)
	return had > 0
}

export const token: Row = {
	id: "github_token",
	group: "extra",
	title: "GitHub for the team",
	why: "With a token of its own the team pushes branches, opens pull requests and merges them. Without one nothing leaves this computer.",
	async check(at) {
		if (!at.server) return { state: "unknown", says: "The team looks for its token when it starts. After that this page says whether there is one." }
		const { output } = await server<{ output: { github: boolean } }>(at, `${RPC}/version`, {})
		const { replaced } = knows(at)
		const which = await repositories(at)
		const pick = which.length > 0 ? `exactly ${which.join(", ")}` : "those of your projects"
		const owners = new Set(which.map((name) => name.split("/")[0]))
		return {
			state: output.github ? "there" : "missing",
			says: !output.github ? WITHOUT_GITHUB : replaced ? "The team has the new token. The old one still works until you delete it on GitHub." : "The team has one.",
			steps: [
				`Open GitHub's page. The name, the ${DAYS} days and the permissions are filled in: Contents and Pull requests "Read and write", Actions "Read-only".`,
				`Under "Repository access" pick "Only select repositories", then ${pick}.`,
				...(owners.size > 1 ? ["A token opens the repositories of one owner only. Pick the owner whose projects the team works on."] : []),
				'Press "Generate token" and copy it. GitHub shows it once.',
			],
			link: output.github && replaced ? { label: "Open your tokens on GitHub", address: TOKENS } : { label: "Open GitHub's page", address: NEW },
			fields: [{ id: "token", label: "The token, which begins with github_pat_", secret: true }],
			button: "Save it in Proton Pass",
			shows: `Asks GitHub whether the token works, then saves it with your sign-in at Proton Pass as ${ITEM} in the vault ${VAULT}, and makes that vault if it isn't there. A token that is there already stays under another name. The team uses the new one at once.`,
		}
	},
	async do(at, given, say) {
		const token = given.token?.trim() ?? ""
		if (/^gh[a-z]_/.test(token)) throw new Problem("This token opens everything that you may do on GitHub. Make one on the page that the button opens, which is for some repositories only.")
		if (!/^github_pat_\w{20,}$/.test(token)) throw new Problem("That isn't a token of GitHub. It begins with github_pat_ and has no spaces.")
		if (!at.server) throw new Problem("The team doesn't run. Start it, then try again.")
		if (!at.computer.which(PASS)) throw new Problem("Install pass-cli first: the token is saved in Proton Pass.")
		const which = await repositories(at)
		// One owner's token can't open those of another, and which one was meant shows in what it opens.
		const { size } = new Set(which.map((name) => name.split("/")[0]))
		await tried(at, token, size > 1 ? [] : which)
		say("GitHub takes the token.")
		const know = knows(at)
		// Whether somebody is signed in shows by whether this works.
		know.signedIn = undefined
		const replaced = await save(at, token)
		know.signedIn = true
		know.replaced ||= replaced
		say("It is saved in Proton Pass.")
		await server(at, `${RPC}/take_github_token`, { token }).catch(() => {
			throw new Problem("The token is saved, but the team that runs didn't take it. It counts from the next start of the app.")
		})
	},
}
