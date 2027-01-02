// The whole app once, in its real window: from a new task to a merged change, with an approval, a comment on a diff and a
// report on Home. Everything is real, apart from the model, GitHub and Proton Pass: the start script, OpenCode's server with
// the team's roles and plugins, the tracker, the program that delivers, and the window on a screen of its own, which gets
// the pointer and the keys as from a hand. How to run it is in README.md.

import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { GitHubStandIn } from "../team/config/tasks/stand-ins.ts"
import { standIns } from "../team/sign-ins.ts"
import { layOut } from "../team/stand-in-app.ts"
import { testPort } from "../team/test-port.ts"
import { built, places } from "../team/versions.ts"
import { HOLDS } from "./for-tests.ts"
import { type Rule, standIn, type Turn } from "./model.ts"
import { PATIENCE_MS, until, Window } from "./window.ts"

const USAGE = "bun dev/whole.ts PROGRAMS PICTURES   uses the window, the tracker and the program that delivers in the folder PROGRAMS"
const [programs, pictures] = process.argv.slice(2).map((path) => resolve(path))
if (!programs || !pictures) throw new Error(USAGE)
/** The window has to be a debug build: only that one says where its buttons are. */
const NAMES = ["projectile-committing", "projectile-committing-tracker", "projectile-committing-delivery"]
for (const name of NAMES) if (!existsSync(join(programs, name))) throw new Error(`${name} isn't in ${programs}`)

const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-whole-")))
const data = join(home, ".local/share/projectile-committing")
/** The working copy of the team, which is its project. */
const project = join(data, "project")
const server = join(home, "lamps.git")

// What stands in for the world outside

/** The first that fits counts. Everybody who has nothing else to do stays quiet. */
const rules: Rule[] = [{ turns: [{ text: "(quiet)" }], again: true }]
const model = standIn({ rules, title: "The lamps" })
/** What the model says when the last message has the words `said`. */
const answers = (said: string, ...turns: Turn[]) => rules.unshift({ said, turns })
const use = (name: string, input: object): Turn => ({ tools: [{ name, input }] })

/** Who the commits of this script are by. The settings of Git there don't say it. */
const NOBODY = { GIT_AUTHOR_NAME: "Test", GIT_AUTHOR_EMAIL: "test@example.com", GIT_COMMITTER_NAME: "Test", GIT_COMMITTER_EMAIL: "test@example.com" }

function git(cwd: string, ...words: string[]) {
	const { exitCode, stdout, stderr } = Bun.spawnSync(["git", ...words], { cwd, env: { PATH: process.env.PATH, HOME: home, ...NOBODY } })
	if (exitCode !== 0) throw new Error(`git ${words.join(" ")}: ${stderr}`)
	return stdout.toString().trim()
}

/** GitHub merges a branch into `main` in one commit. */
const github = new GitHubStandIn((pull) => {
	const merges = join(home, "merges")
	if (!existsSync(merges)) git(home, "clone", "-q", server, "merges")
	git(merges, "fetch", "-q", "origin")
	git(merges, "switch", "-q", "-C", "main", "origin/main")
	git(merges, "merge", "-q", "--squash", pull.head.sha)
	git(merges, "commit", "-q", "-m", pull.title)
	git(merges, "push", "-q", "origin", "main")
	return git(merges, "rev-parse", "HEAD")
})
/** `gh pr create` and every push after it: the pull request has the commits that are on its branch now. */
const branch = "brighter-lamp"
const pulls = Bun.serve({
	hostname: "127.0.0.1",
	port: 0,
	fetch() {
		const shas = git(server, "rev-list", "--reverse", `main..${branch}`).split("\n")
		github.open(1, "Make the lamp brighter", shas.map((sha) => ({ sha, message: git(server, "show", "-s", "--format=%B", sha) })))
		return new Response("https://github.com/own/lamps/pull/1\n")
	},
})

function program(name: string, script: string) {
	const path = join(home, "bin", name)
	writeFileSync(path, `#!/bin/sh\n${script}\n`)
	chmodSync(path, 0o755)
}

function prepare() {
	for (const folder of ["bin", "tmp"]) mkdirSync(join(home, folder))
	// Without the name and address of the user, who gives them in the window.
	writeFileSync(join(home, ".gitconfig"), "[init]\n\tdefaultBranch = main\n")
	// GitHub's address leads to a folder, but only when something is fetched or pushed: the tools read the address.
	const real = Bun.which("git")!
	program("git", `case " $* " in *" fetch "*|*" push "*) exec ${real} -c "url.${home}/.insteadOf=https://github.com/own/" "$@";; esac; exec ${real} "$@"`)
	program("gh", `case "$*" in "pr create"*|"pr view"*) exec curl -s ${pulls.url};; esac`)
	program("pass-cli", "echo ghp_test")
	// The server asks the other tools too whether they are signed in, and may not find the real ones.
	standIns(join(home, "bin"))
	for (const name of ["notify-send", "pw-play"]) program(name, "exit 0")
	// The program that delivers asks it for the limits of a subscription, and nobody has one here.
	program("claude", "exit 1")
	program("systemd-inhibit", "cat > /dev/null")
	program("projectile-committing", `echo $$ > "$HOME/window.pid"\nPROJECTILE_COMMITTING_TRACE=1 exec ${join(programs!, "projectile-committing")} --inspect-socket "$HOME/window.sock" "$@"`)
	for (const name of NAMES.slice(1)) program(name, `exec ${join(programs!, name)} "$@"`)

	mkdirSync(project, { recursive: true })
	writeFileSync(join(project, "lamp.txt"), "The lamp of the harbor.\nIt is lit at dusk.\nbrightness = 10\n")
	git(project, "init", "-q")
	git(project, "add", "-A")
	git(project, "commit", "-qm", "Begin")
	git(home, "clone", "-q", "--bare", project, "lamps.git")
	git(project, "remote", "add", "origin", "https://github.com/own/lamps.git")
	git(project, "update-ref", "refs/remotes/origin/main", "HEAD")
}

// What runs

const running: Bun.Subprocess[] = []
/** Fails as soon as the start script ends. It goes on as long as the window is open. */
let over: Promise<never> = new Promise(() => {})
/** When this script is killed, the system ends them too. */
const WITH_THIS = ["setpriv", "--pdeathsig", "TERM"]

/** A screen that nobody sees, with a number that is free. */
async function screen(): Promise<string> {
	const child = Bun.spawn([...WITH_THIS, "Xvfb", "-displayfd", "1", "-screen", "0", "1400x900x24", "-nolisten", "tcp"], { stdout: "pipe", stderr: "ignore" })
	running.push(child)
	const { value } = await child.stdout.getReader().read()
	if (!value) throw new Error("Xvfb gave no screen. Is it installed?")
	return `:${new TextDecoder().decode(value).trim()}`
}

/** What the start script gets. */
let env: Record<string, string>

async function start(display: string) {
	const log = Bun.file(join(pictures!, "start.log"))
	const config = {
		model: "standin/standin",
		providers: {
			standin: {
				name: "Stand-in",
				package: "@opencode/ai/providers/openai-compatible",
				settings: { baseURL: model.url, apiKey: "none" },
				models: { standin: { name: "Stand-in" }, ...Object.fromEntries(Object.entries(RIVALS).map(([id, name]) => [id, { name }])) },
			},
		},
		// So that the user is asked once.
		permissions: [{ action: "shell", resource: "gh pr create *", effect: "ask" }],
	}
	const child = Bun.spawn([...WITH_THIS, process.execPath, "--preload", join(import.meta.dir, "for-tests.ts"), join(import.meta.dir, "../team/start.ts")], {
		cwd: home,
		env: (env = {
			PATH: `${join(home, "bin")}:${process.env.PATH}`,
			HOME: home,
			TMPDIR: join(home, "tmp"),
			DISPLAY: display,
			WAYLAND_DISPLAY: "",
			// Without it, they would find the desktop of whoever runs this.
			DBUS_SESSION_BUS_ADDRESS: `unix:path=${join(home, "no-bus")}`,
			...(process.env.VK_ICD_FILENAMES && { VK_ICD_FILENAMES: process.env.VK_ICD_FILENAMES }),
			PROJECTILE_COMMITTING_PORT: String(await testPort()),
			PROJECTILE_COMMITTING_GITHUB_API: github.url,
			[HOLDS]: JSON.stringify({ OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_CONFIG_CONTENT: JSON.stringify(config) }),
		}),
		// Nobody there opens the window again, so the team stops when it closes.
		stdin: "ignore",
		stdout: log,
		stderr: log,
	})
	running.push(child)
	over = child.exited.then((code) => {
		throw new Error(`the start script ended with ${code}, see start.log`)
	})
	// Between two steps nobody listens, and at the end it ends as it should.
	over.catch(() => {})
}

/** The teams that a version of the installed app started. Each outlives whoever started it. */
const teams = () => readdirSync("/proc").filter((pid) => /^\d+$/.test(pid)).filter((pid) => {
	try {
		return readFileSync(`/proc/${pid}/cmdline`, "utf8").includes(join(data, "app/team/start.ts"))
	} catch {
		// It just ended.
		return false
	}
})

/** Has the same user open the app from its menu, in one version, while another waits. */
async function installed(display: string) {
	over = new Promise(() => {})
	const team = running.at(-1)!
	endWindow()
	await team.exited
	const { app, next } = places(data)
	const opens = (commit: string, first = "") => `${first}echo ${commit} >> "$HOME/opened"\n${readFileSync(join(home, "bin/projectile-committing"), "utf8").split("\n").slice(1).join("\n")}`
	// The one that waits takes the place of the first at its start, so it comes only once that runs. The window asks for it right away.
	layOut(app, app, ONE, opens(ONE, `mv "${next}.later" "${next}"\n`))
	layOut(next, app, TWO, opens(TWO))
	// Somebody looked just now, so nobody asks the real GitHub.
	mkdirSync(join(data, "update"))
	writeFileSync(join(data, "update/found.json"), JSON.stringify({ at: Date.now(), installed: ONE, why: [] }))
	renameSync(next, `${next}.later`)
	Bun.spawn([join(app, "projectile-committing")], { cwd: home, env: { ...env, BUN_OPTIONS: `--preload=${join(import.meta.dir, "for-tests.ts")}` }, stdio: ["ignore", Bun.file(join(pictures!, "restart.log")), "ignore"], detached: true }).unref()
	await until("the first version", async () => existsSync(join(home, "opened")))
	window = await Window.at(join(home, "window.sock"), display)
}
const [ONE, TWO] = ["1".repeat(40), "2".repeat(40)]

/** The tracker's records, as the window reads them. */
async function records(kind: string): Promise<any[]> {
	const { url, tokens } = JSON.parse(readFileSync(join(data, "tracker.json"), "utf8"))
	const response = await fetch(`${url}/v1/records`, { headers: { authorization: `Bearer ${tokens.window}` }, signal: AbortSignal.timeout(PATIENCE_MS) })
	return ((await response.json()) as any).records.filter((record: any) => record.kind === kind)
}

// The run

let window: Window
let steps = 0
/** What goes on now. */
let now = "Before the first step"
async function step(what: string, does: () => Promise<unknown>) {
	const begun = Date.now()
	now = what
	const name = join(pictures!, `${String(++steps).padStart(2, "0")}-${what.replaceAll(/\W+/g, "-").toLowerCase()}.png`)
	try {
		await Promise.race([does(), over])
	} catch (problem) {
		throw new Error(`${what}: ${(problem as Error).message}`)
	} finally {
		await window?.picture(name).catch((problem) => console.error(`No picture: ${problem.message}`))
	}
	console.log(`${((Date.now() - begun) / 1000).toFixed(1).padStart(6)} s  ${what}`)
}

async function run() {
	const display = await screen()
	await start(display)
	await step("What is missing is set up in a window", async () => {
		window = await Window.at(join(home, "window.sock"), display)
		await window.click({ key: "setup-git-name" })
		await window.type("Test")
		await window.click({ key: "setup-git-email" })
		await window.type("test@example.com")
		await window.click({ key: "setup-do-git" })
		await window.see({ text: "Test <test@example.com>" })
	})
	await step("The window opens", async () => {
		await window.click({ key: "setup-start" })
		window = await until("the team's window", async () => {
			const next = await Window.at(join(home, "window.sock"), display)
			return (await next.all({ key: "setup-start" }).catch(() => [0])).length === 0 ? next : undefined
		})
		await window.see({ key: "strip" })
	})
	await step("A conversation with the Coordinator", async () => {
		answers("What is this project", { text: "A harbor with one lamp." })
		// A project is on the list once somebody opened it.
		await window.click({ key: "first-folder" })
		await window.see({ key: "finder-field" })
		await window.type(project)
		// Nobody types that fast. A window that still draws the letters would take the next click at the old place.
		await window.see({ text: project, within: "finder-field" })
		await window.press("Return")
		await window.click({ key: "prompt" })
		await window.type("What is this project?")
		await window.press("Return")
		await window.see({ text: "A harbor with one lamp." })
	})
	await step("A new task", async () => {
		await window.type(`/task ${GOAL}`)
		await window.press("Return")
		await until("the task", async () => (await records("task"))[0])
	})
	const task = (await records("task"))[0].id
	builder(task)
	coordinator(task)
	await step("The task starts from Home", async () => {
		await window.click({ key: "to-home" })
		await window.click({ key: "to-tasks" })
		await window.answer({ key: `start-${task}` })
		await window.see({ text: "working", within: `task-${task}` })
	})
	await step("An approval", async () => {
		// Home itself lists what needs the user, and the tasks are a list behind it.
		await window.click({ key: "home-back" })
		await window.see({ text: "gh pr create", within: "waits" })
		await window.click({ key: "to-tasks" })
		await window.click({ key: `task-${task}` })
		await window.see({ label: "Allow once" })
		await window.answer({ label: "Allow once" })
		await until("the pull request", async () => github.pulls.has(1))
	})
	await step("A comment on a changed line", async () => {
		// Nothing is on the display yet, so it is closed.
		await window.click({ key: "show-display" })
		await window.click({ key: "open-changes" })
		await window.click({ key: "since-Since the main branch" })
		await window.point({ label: "added line 3: brightness = 20" })
		await window.click({ label: "Comment on this line", within: "df0.n3" })
		await window.type(COMMENT)
		await window.click({ key: "comment-add" })
	})
	await step("The comment goes to the Coordinator", async () => {
		await window.see({ text: "1 note about this thread waits" })
		await window.click({ key: "to-coordinator" })
		await window.press("Return")
		await window.see({ text: `${PLACE}: ${COMMENT}` })
		await window.see({ text: QUESTION })
	})
	await step("A question, answered in the user's own words", async () => {
		await window.click({ label: "Or your own answer" })
		await window.type(ANSWER)
		await window.answer({ label: "Send answer" })
		await until("the answer at the Coordinator", async () => model.calls.some(({ messages }) => messages.some(({ role, text }) => role === "tool" && text.includes(ANSWER))))
		await until("the second commit", async () => git(server, "log", "--format=%s", branch).includes("Brighter still"))
		if ((await window.all({ text: "The question is gone" })).length > 0) throw new Error("the window says that the question is gone, but it was answered")
	})
	await step("The same approval again, because it was allowed once", async () => {
		// The thread asks, so here it is a line above the text box, and a click opens its card.
		await window.click({ text: "Look" })
		await window.answer({ label: "Allow once" })
		// The text box is back, and the answer isn't in it to be sent again.
		await window.see({ key: "prompt" })
		if ((await window.all({ text: ANSWER, within: "prompt" })).length > 0) throw new Error("the answer to the question is in the text box")
	})
	await step("A review and a merge", async () => {
		await until("the merge", async () => github.merges.length === 1)
		await window.see({ text: "It is merged." })
	})
	await step("A report on Home", async () => {
		await window.click({ key: "to-home" })
		await window.click({ key: "to-reports" })
		await window.click({ key: `update-${project}` })
		await window.see({ text: "The lamp shines three times as bright." })
	})
	await step("What is left", async () => {
		const expected = "brightness = 30"
		const found = git(server, "show", "main:lamp.txt")
		if (!found.includes(expected)) throw new Error(`main has: ${found}`)
		const [report] = await records("report")
		if (!report) throw new Error("The tracker has no report.")
		const tasks = await records("task")
		const states = tasks.map((task) => `${task.fields.goal}: ${task.fields.state}`)
		if (tasks.length !== 2 || tasks.some((task) => task.fields.state !== "done")) throw new Error(states.join(", "))
	})
	for (const [id, name] of Object.entries(RIVALS)) rival(id, name)
	await step("A duel starts", async () => {
		await window.click({ key: `project-${project}` })
		await window.click({ key: "show-display" })
		await window.click({ key: "open-duel" })
		await window.click({ key: "duel-goal" })
		await window.type(DUEL)
		for (const id of Object.keys(RIVALS)) await window.click({ key: `duel-model-standin/${id}` })
		await window.click({ key: "duel-kind-new feature" })
		await window.click({ label: "Start 2 attempts" })
		await window.gone({ key: "duel-dialog" })
	})
	await step("A choice without knowing whose the attempts are", async () => {
		await window.see({ label: "A is the best" })
		for (const letter of ["A", "B"]) {
			await window.see({ text: "I lit it.", within: `duel-attempt-${letter}` })
			await window.see({ text: "I looked.", within: `duel-attempt-${letter}` })
		}
		for (const name of Object.values(RIVALS)) {
			const found = [...(await window.all({ text: name })), ...(await window.all({ label: name }))]
			// Who takes part is said, with both names in one sentence.
			const alone = found.filter(({ text, label }) => !Object.values(RIVALS).every((one) => `${text} ${label}`.includes(one)))
			if (alone.length > 0) throw new Error(`the window says ${name} before the choice, at ${alone.map(({ path }) => path).join(", ")}`)
		}
		await window.answer({ label: "A is the best" })
		await window.answer({ key: "duel-sure" })
	})
	await step("The names after the choice", async () => {
		await window.see({ text: "You chose A." })
		await window.see({ text: "CHOSEN", within: "duel-attempt-A" })
		const [duel] = await records("duel")
		const { choice, attempts } = duel.fields
		if (choice?.winner !== attempts[0]) throw new Error(`the user chose A, ${attempts[0]}, and the tracker has ${JSON.stringify(choice)}`)
		// The program for tasks writes them down a moment after the choice.
		const models: (keyof typeof RIVALS)[] = await until("the models of both attempts", async () => {
			const tasks = await records("task")
			const all = attempts.map((id: string) => tasks.find((task) => task.id === id)?.fields.model?.id)
			return all.every(Boolean) && all
		})
		if (new Set(models).size !== 2) throw new Error(`both attempts were ${models[0]}`)
		for (const [at, id] of models.entries()) await window.see({ text: RIVALS[id], within: `duel-attempt-${"AB"[at]}` })
	})
	await step("A new version of the app is ready", async () => {
		await installed(display)
		await window.click({ key: `project-${project}` })
		await window.click({ key: "prompt" })
		await window.type(DRAFT)
		await window.see({ text: DRAFT })
		// The window may have asked what stands before the new version was put there. Coming to Home reads it again.
		await window.click({ key: "to-home" })
		await window.see({ key: "update-restart" })
	})
	await step("After the restart it runs, and the draft is there", async () => {
		await window.click({ key: "update-restart" })
		await until("the new version", async () => readFileSync(join(home, "opened"), "utf8") === `${ONE}\n${TWO}\n`)
		window = await until("its window", async () => {
			const next = await Window.at(join(home, "window.sock"), display)
			return (await next.all({ text: DRAFT }).catch(() => [])).length > 0 && next
		})
		await until("the end of its first start", async () => !existsSync(places(data).first))
		const now = [places(data).app, places(data).old].map((folder) => built(folder)?.commit)
		if (now.join() !== `${TWO},${ONE}`) throw new Error(`in use and before it are: ${now.join(", ")}`)
	})
}

/** The models of the duel, by their ids. */
const RIVALS = { heron: "Heron", wagtail: "Wagtail" }
const DUEL = "Light the harbor"
const GOAL = "Make the lamp brighter"
const DRAFT = "This is not sent yet"
/** The changed line, as an agent reads it. */
const PLACE = "lamp.txt:3-3"
const COMMENT = "Even brighter, please."
const QUESTION = "How bright may it be?"
const ANSWER = "As bright as the moon."
const ONCE_MORE = "Go up to 30"
const commit = (brightness: number, words: string) =>
	`sed -i "s/^brightness.*/brightness = ${brightness}/" lamp.txt && git commit -qam "${words}" --trailer "Role: builder" --trailer "Session: $OPENCODE_SESSION_ID" && git push -q origin ${branch}`

/** What the Worker does with the task, and with the comment on what it did. */
function builder(task: string) {
	const done = (summary: string) => use("task_end", { state: "done", summary, check: "I read the file.", pull_requests: ["https://github.com/own/lamps/pull/1"] })
	answers(`What to do:\n> ${GOAL}`,
		use("shell", { command: `git switch -q -c ${branch} && ${commit(20, GOAL)}`, description: "Make it brighter" }),
		use("shell", { command: `gh pr create --title "${GOAL}" --body "It was dim."`, description: "Open the pull request" }),
		done("The lamp is twice as bright."),
		{ text: "Done." },
	)
	answers(ONCE_MORE,
		use("shell", { command: commit(30, "Brighter still"), description: "Make it brighter still" }),
		use("shell", { command: `gh pr create --title "${GOAL}" --body "It is brighter still."`, description: "Say it in the pull request" }),
		done("The lamp is three times as bright now."),
		{ text: "Done." },
	)
	answers("What to do:\n> Review pull request 1", {
		get tools() {
			return [{ name: "review_pull", input: { pull: 1, commit: git(server, "rev-parse", branch), verdict: "approved", summary: "It does what it says." } }]
		},
	}, use("task_end", { state: "done", summary: "Approved.", check: "The review is on the pull request." }), { text: "Done." })
}

/** What one of the models in the duel does. It says its own name, which nobody may read before the choice. */
function rival(id: string, name: string) {
	rules.unshift({
		model: id,
		said: `What to do:\n> ${DUEL}`,
		turns: [
			use("shell", { command: `echo "It is lit." > lit-${id.length}.txt && git add -A && git commit -qm "Light it" --trailer "Role: builder" --trailer "Session: $OPENCODE_SESSION_ID"`, description: "Light it" }),
			use("task_end", { state: "done", summary: `I lit it. ${name} was here.`, check: `I looked. ${name} looked too.` }),
			{ text: "Done." },
		],
	})
}

/** What the Coordinator does with each result. */
function coordinator(task: string) {
	answers(`is done: ${GOAL}`,
		{ text: "The lamp is brighter now. Have a look before it is reviewed." },
		use("task_start", { goal: "Review pull request 1", agent: "reviewer", why: "Nobody else has read it" }),
		{ text: "It is being reviewed." },
	)
	answers("is done: Review pull request 1", use("merge_pull", { pull: 1, why: "The lamp was dim" }), { text: "It is merged." })
	// With the thread's name before it.
	const options = [{ label: "Twice", description: "As it is" }, { label: "Three times", description: "The most that the lamp can" }]
	answers(`${PLACE}: ${COMMENT}`,
		use("question", { questions: [{ header: "Brightness", question: QUESTION, options }] }),
		use("task_go_on", { task, text: `${ONCE_MORE}: the user finds it still too dim.` }),
		{ text: "The Worker makes it brighter still." },
	)
	answers("how the project stands now", use("project_report", { now: "The lamp shines three times as bright.", waits: "", next: "Nothing." }), { text: "(quiet)" })
}

/** The start script asks the window to end, and one that hangs doesn't hear that. */
function endWindow() {
	const file = join(home, "window.pid")
	if (!existsSync(file)) return
	const pid = readFileSync(file, "utf8").trim()
	const command = `/proc/${pid}/cmdline`
	if (existsSync(command) && readFileSync(command, "utf8").startsWith(join(programs!, "projectile-committing"))) process.kill(Number(pid), "SIGKILL")
}

/** Ends everything that was started, and leaves only the pictures and the logs. */
async function tidy() {
	for (const child of running.splice(0).reverse()) {
		child.kill()
		await child.exited
	}
	for (const pid of teams()) process.kill(Number(pid))
	endWindow()
	await until("the end of the teams", async () => teams().length === 0)
	for (const log of ["server.log", "delivery.log", "tracker.log"]) if (existsSync(join(data, log))) copyFileSync(join(data, log), join(pictures!, log))
	const written = existsSync(join(data, "logs")) ? readdirSync(join(data, "logs")).sort() : []
	writeFileSync(join(pictures!, "windows.log"), written.map((log) => `== ${log}\n${readFileSync(join(data, "logs", log), "utf8")}`).join("\n"))
	await Promise.all([model.stop(), github.stop(), pulls.stop(true)])
	rmSync(home, { recursive: true, force: true })
}

let stopping = false
/** From outside, such as when it took too long: it says where it was, and keeps what the window showed then. */
async function stopped(signal: string) {
	if (stopping) return
	stopping = true
	console.error(`${now}: stopped by ${signal}. The pictures and the logs are in ${pictures}`)
	await window?.picture(join(pictures!, "stopped.png")).catch((problem) => console.error(`No picture: ${problem.message}`))
	await tidy()
	process.exit(1)
}
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) process.on(signal, () => void stopped(signal))
mkdirSync(pictures, { recursive: true })
// What an earlier run left there. Anything else stays.
for (const name of readdirSync(pictures)) if (/^(\d\d-.*\.png|stopped\.png|(start|restart|windows|server|delivery|tracker)\.log)$/.test(name)) rmSync(join(pictures, name))
let failed = false
try {
	prepare()
	await run()
	console.log("It all went through.")
} catch (problem) {
	// Then everything ends, and the step that went on can't.
	if (stopping) await new Promise(() => {})
	failed = true
	console.error(`${(problem as Error).message}\nThe pictures and the logs are in ${pictures}`)
	// To look at what is there. The window can be used meanwhile.
	await Bun.sleep(Number(process.env.STAY ?? 0) * 1000)
}
await tidy()
process.exit(failed ? 1 : 0)
