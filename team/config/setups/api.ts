// `gh api` can do nearly everything that the other commands of `gh`, and some of `git`, do. Whoever denied those didn't mean
// to leave this way open, so a call that changes something counts like the command that it replaces.
// The addresses are from https://docs.github.com/en/rest, the options from https://cli.github.com/manual/gh_api.

import { HOLE, type Word } from "./read.ts"

/** Options that take the next word. */
const VALUES = ["-X", "--method", "-f", "--raw-field", "-F", "--field", "-H", "--header", "-q", "--jq", "-t", "--template", "-p", "--preview", "--input", "--cache", "--hostname"]
/** With one of these, `gh` sends the call as a POST. */
const SENDS = /^(-f|-F|--raw-field|--field|--input)/

const REPOSITORY = "^repos/[^/]+/[^/]+"
/** Fields of the call, by their names, and `undefined` when they stand in a file. */
type Fields = Record<string, string> | undefined
/** The methods, the address, and the commands. `one` is what the brackets in the address hold. */
const REPLACES: [RegExp, string, (one: string, fields: Fields) => string | undefined][] = [
	[/PUT/, "/pulls/([^/]+)/merge$", (one) => `gh pr merge ${one}`],
	[/PUT/, "/pulls/([^/]+)/update-branch$", (one) => `gh pr update-branch ${one}`],
	[/POST/, "/pulls$", () => "gh pr create"],
	[/PATCH/, "/pulls/([^/]+)$", (one, fields) => `gh pr ${edits(fields)} ${one}`],
	[/POST|PUT|DELETE/, "/pulls/([^/]+)/reviews", (one) => `gh pr review ${one}`],
	[/POST/, "/issues$", () => "gh issue create"],
	[/PATCH/, "/issues/([^/]+)$", (one, fields) => `gh issue ${edits(fields)} ${one}`],
	[/POST/, "/issues/([^/]+)/comments$", (one) => `gh issue comment ${one}`],
	[/POST/, "/releases$", () => "gh release create"],
	[/PATCH/, "/releases/([^/]+)$", (one) => `gh release edit ${one}`],
	[/DELETE/, "/releases/([^/]+)$", (one) => `gh release delete ${one}`],
	[/POST/, "/releases/([^/]+)/assets", (one) => `gh release upload ${one}`],
	[/DELETE/, "/releases/assets/([^/]+)$", (one) => `gh release delete-asset ${one}`],
	[/PUT/, "(?:/.*)?/secrets/([^/]+)$", (one) => `gh secret set ${one}`],
	[/DELETE/, "(?:/.*)?/secrets/([^/]+)$", (one) => `gh secret delete ${one}`],
	[/POST|PATCH/, "(?:/.*)?/variables(?:/([^/]+))?$", (one) => `gh variable set ${one}`],
	[/DELETE/, "(?:/.*)?/variables/([^/]+)$", (one) => `gh variable delete ${one}`],
	[/POST/, "/actions/workflows/([^/]+)/dispatches$", (one) => `gh workflow run ${one}`],
	[/PUT/, "/actions/workflows/([^/]+)/disable$", (one) => `gh workflow disable ${one}`],
	[/POST/, "/actions/runs/([^/]+)/rerun", (one) => `gh run rerun ${one}`],
	[/POST/, "/actions/runs/([^/]+)/cancel$", (one) => `gh run cancel ${one}`],
	[/DELETE/, "$", () => "gh repo delete"],
	[/PATCH/, "$", () => "gh repo edit"],
	[/PUT|POST|PATCH|DELETE/, "/(?:branches|collaborators|hooks|rulesets|environments|pages|topics|transfer|vulnerability-alerts|automated-security-fixes|actions/permissions)\\b", () => "gh repo edit"],
	[/PATCH/, "/git/refs/heads/(.+)$", (one, fields) => `git push ${fields?.force === "true" ? "--force " : ""}origin ${one}`],
	[/DELETE/, "/git/refs/(?:heads|tags)/(.+)$", (one) => `git push origin --delete ${one}`],
	[/PATCH/, "/git/refs/tags/(.+)$", (one) => `git tag ${one}`],
	[/POST/, "/git/refs$", (_, fields) => made(fields?.ref)],
	[/POST/, "/merges$", (_, fields) => fields?.base && `git push origin ${fields.base}`],
	// Without a branch it goes to the main one.
	[/PUT|DELETE/, "/contents/", (_, fields) => fields && `git push origin ${fields.branch ?? "main"}`],
]

const edits = (fields: Fields) => (fields?.state === "closed" ? "close" : fields?.state === "open" ? "reopen" : "edit")

function made(ref: string | undefined) {
	const [, kind, name] = /^refs\/(heads|tags)\/(.+)$/.exec(ref ?? "") ?? []
	return kind && (kind === "tags" ? `git tag ${name}` : `git push origin ${name}`)
}

/** The commands that `gh api …` does the same as, by its words behind `api`. `undefined`: it changes something, and nobody
 * can tell what. */
export function replaced(words: Word[]): string[] | undefined {
	let method: string | undefined
	let address: string | undefined
	let fields: Fields = {}
	let sends = false
	for (let at = 0; at < words.length; at++) {
		const { text } = words[at]!
		const next = words[at + 1]?.text ?? HOLE
		// The method, or a field, also written together with its option.
		const [, called] = /^(?:--method=|-X=?)(.+)$/s.exec(text) ?? []
		if (called) method = called
		else if (text === "-X" || text === "--method") method = next
		if (SENDS.test(text)) {
			sends = true
			const given = VALUES.includes(text) ? next : text.replace(/^(-[fF]=?|--(raw-)?field=)/, "")
			const [, name, value] = /^([^=]+)=(.*)$/s.exec(given) ?? []
			if (text.startsWith("--input")) fields = undefined
			else if (fields && name !== undefined) fields[name] = value!
		}
		if (VALUES.includes(text)) at++
		else if (!text.startsWith("-")) address ??= text
	}
	method = (method ?? (sends ? "POST" : "GET")).toUpperCase()
	if (method === "GET" || method === "HEAD") return []
	const path = (address ?? HOLE).replace(/^https?:\/\/[^/]+\//, "").replace(/^\//, "").replace(/[?#].*$/, "").replace(/\/$/, "")
	if (path === "graphql") {
		const query = fields?.query ?? ""
		if (/mergePullRequest|enablePullRequestAutoMerge/.test(query)) return ["gh pr merge"]
		// A question says so itself. Its text can also stand in a file.
		return /^\s*(query\b|\{)/.test(query) && !/\bmutation\b/.test(query) ? [] : undefined
	}
	if (method.includes(HOLE)) return undefined
	// What only the shell knows stands for one part of the address, and for the owner and the name of a repository together.
	const paths = [path, ...(path.startsWith(`repos/${HOLE}/`) ? [path.replace(HOLE, `${HOLE}/${HOLE}`)] : [])]
	const found = REPLACES.flatMap(([methods, end, command]) => {
		const hit = methods.test(method) && paths.map((one) => new RegExp(REPOSITORY + end).exec(one)).find(Boolean)
		return hit ? [command(hit[1] ?? "", fields)] : []
	})
	// The end says what the call is about.
	const about = path.startsWith("repos/") && !path.slice(path.lastIndexOf("/")).includes(HOLE)
	if (found.includes(undefined) || (found.length === 0 && path.includes(HOLE) && !about)) return undefined
	return found.map((command) => command!.trim())
}
