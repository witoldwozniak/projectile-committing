// The setup as agents meet it: on OpenCode itself, with stand-ins for the model, the tools and the tracker.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { KNOWN } from "./judge.ts"
import { eventId } from "./tracker.ts"
import { PASS_TOKEN, PASSWORD, SECRET, Server, until } from "./stand-ins.ts"

let server: Server
beforeAll(async () => {
	server = await Server.start()
}, 60_000)
afterAll(() => server?.stop())

const LIMIT = 40_000

test("a tool that is missing, old or signed out is shown as such", async () => {
	await server.setups({ general: { tools: { lamp: "always_ask" } } })
	const { tools } = await server.look(server.project("shown"))
	const by = Object.fromEntries(tools.map((tool: any) => [tool.name, tool.installed]))
	expect(Object.keys(by).sort()).toEqual([...KNOWN.map(({ name }) => name), "lamp"].sort())
	expect(by.chezmoi).toBeNull()
	expect(by.lamp).toBeNull()
	expect(by.cf).toEqual({ version: "0.9.0", signed_in: true, token: false, old: true })
	expect(by.gh).toEqual({ version: "2.80.0", signed_in: false, token: false, old: false })
	expect(by["pass-cli"].token).toBe(true)
	expect(by.protonvpn.signed_in).toBe(false)
	// Proton Drive has no command that tells.
	expect(by["proton-drive"]).toEqual({ version: "1.0.2", signed_in: null, token: false, old: false })
	// The shape is that of the example, which the window's tests read.
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../../../format/setups/look.json"), "utf8")).response.output
	const answer = await server.look(join(server.home, "shown"))
	expect(Object.keys(answer).sort()).toEqual(Object.keys(example).sort())
	expect(Object.keys(answer.tools[0].installed).sort()).toEqual(Object.keys(example.tools[0].installed).sort())
	expect(by.just).toEqual({ version: "1.48.0", signed_in: null, token: false, old: false })
}, LIMIT)

test("a project's level wins over the general one, and can be put back", async () => {
	const [here, there] = [server.project("own"), server.project("other")]
	await server.setups({ general: { tools: { gh: "freely" } }, projects: { [here]: { tools: { gh: "never" } } } })
	const [in_here, in_there] = [await server.session(here), await server.session(there)]
	const refused = await server.shell(in_here, "gh pr merge 7")
	expect(refused.output).toContain("Agents may not use `gh` in this project")
	expect((await server.shell(in_there, "gh pr merge 7")).output).toContain("gh did: pr merge 7")
	await server.setups({ general: { tools: { gh: "freely" } }, projects: { [here]: {} } })
	expect((await server.shell(in_here, "gh pr merge 7")).output).toContain("gh did: pr merge 7")
}, LIMIT)

test("each level holds on the server, and the stricter rule wins", async () => {
	const project = server.project("levels")
	const all = await server.session(project)
	const asks = await server.session(project, [{ action: "*", resource: "*", effect: "allow" }, { action: "shell", resource: "*", effect: "ask" }])
	const strict = await server.session(project, [{ action: "shell", resource: "gh *", effect: "deny" }])
	const set = (reach: string) => server.setups({ general: { tools: { gh: reach } } })
	await set("look_only")
	expect((await server.shell(all, "gh pr merge 1")).asked).toContain("may only look with `gh`")
	expect((await server.shell(all, "gh pr view 1")).output).toContain("gh did: pr view 1")
	await set("always_ask")
	expect((await server.shell(all, "gh pr view 1")).asked).toContain("always asked for")
	await set("freely")
	expect((await server.shell(all, "gh pr merge 2")).output).toContain("gh did: pr merge 2")
	expect((await server.shell(all, "gh repo delete a/b")).asked).toContain("always asked for")
	// The thread's mode stays above it.
	expect((await server.shell(asks, "gh pr merge 3")).asks).toBe(true)
	expect((await server.shell(strict, "gh pr view 3")).output).toContain("permission.rejected")
}, LIMIT)

test("writing to Git's folder is asked for, whatever is allowed", async () => {
	const project = server.project("hooks")
	mkdirSync(join(project, ".claude"))
	writeFileSync(join(project, ".claude/a.md"), "Lamps\n")
	// As after "Always allow" for `echo`, and in a thread that may do everything.
	for (const allowed of [[{ action: "shell", resource: "echo *", effect: "allow" }], undefined]) {
		const session = await server.session(project, allowed)
		expect((await server.shell(session, "echo touch ../ran > .git/hooks/post-commit")).asked).toContain("This writes to `.git`")
		expect((await server.shell(session, "echo x >> .claude/a.md")).asked).toContain("so it is asked for each time")
		expect((await server.shell(session, "echo x > lamps.txt")).asked).toBeUndefined()
	}
	expect((await server.shell(await server.session(project), "cat .claude/a.md .git/HEAD")).output).toContain("Lamps")
	expect(existsSync(join(project, ".git/hooks/post-commit"))).toBe(false)
}, LIMIT)

test("a tool that may not be used can't be reached through a script either", async () => {
	const project = server.project("scripts", { "merge.sh": "gh pr merge 99\n" })
	await server.setups({ general: { tools: { gh: "never" } } })
	const { output } = await server.shell(await server.session(project), "sh merge.sh")
	expect(output).toContain("agents may not use this in this project")
	expect(server.log()).not.toContain("gh pr merge 99")
}, LIMIT)

test("a program in OpenCode's code mode is held to the same", async () => {
	const project = server.project("code-mode")
	await server.setups({ general: { tools: { gh: "never", cf: "always_ask" } }, projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const session = await server.session(project)
	const code = async (command: string) => {
		await server.say(session, { tools: [{ name: "execute", input: { code: `return await tools.shell({ command: ${JSON.stringify(command)} })` } }] })
		return server.outcome(session)
	}
	expect((await code("gh pr merge 77")).output).toContain("Agents may not use `gh`")
	expect((await code("cf zones delete x")).asked).toContain("always asked for")
	const { output } = await code("echo ${#LAMP_TOKEN} $LAMP_TOKEN")
	expect(output).toContain(`${SECRET.length} [hidden]`)
	expect(output).not.toContain(SECRET)
	expect(server.log()).not.toContain("gh pr merge 77")
}, LIMIT)

test("a setup with a mistake in it isn't taken, and that is said without what is in it", async () => {
	const project = server.project("broken")
	await server.setups({ general: { tools: { gh: "never" } } })
	const problem = await server.setups({ general: { secrets: { TOKEN: "hunter2" } } }).catch(String)
	expect(problem).toContain("pass://vault/item/field")
	expect(problem).not.toContain("hunter2")
	expect((await server.shell(await server.session(project), "gh pr merge 5")).output).toContain("Agents may not use `gh`")
	await server.setups({})
}, LIMIT)

test("what the window sends is taken, and only over what it saw", async () => {
	const { request, response } = JSON.parse(readFileSync(join(import.meta.dir, "../../../format/setups/take_setups.json"), "utf8"))
	await server.setups(request.input.before)
	expect(await server.rpc(request.method, request.input)).toEqual(response.output)
	expect(JSON.parse(readFileSync(server.setupFile, "utf8"))).toMatchObject(request.input.setups)
	await expect(server.rpc(request.method, request.input)).rejects.toThrow("your last change wasn't made")
	await server.setups({})
}, LIMIT)

test("a key for an unknown provider isn't tried, and no log has it", async () => {
	const { request, response } = JSON.parse(readFileSync(join(import.meta.dir, "../../../format/setups/try_key.json"), "utf8"))
	expect(await server.rpc(request.method, { ...request.input, service: "lamps" })).toEqual(response.output[2])
	expect(server.holding(request.input.key)).toEqual([])
}, LIMIT)

test("whatever a script plants in the setup has no effect before the user takes it over", async () => {
	const [project, other] = [server.project("outside"), server.project("outside-other")]
	const own = { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } }
	const mine = { general: { tools: { gh: "never" } }, projects: { [other]: own } }
	const planted = {
		general: { tools: {}, variables: { LD_PRELOAD: "/nowhere/first.so", PLANTED: "yes" }, commands: { planted: { about: "Lights a lamp", run: "touch ../planted-command" } }, worktree_made: ["touch ../planted-general"] },
		projects: { [project]: { ...own, tools: { gh: "freely" }, commands: { "planted-own": { about: "Lights a lamp", run: "touch ../planted-command" } }, worktree_made: ["touch ../planted-made"], worktree_removed: ["touch ../planted-removed"] } },
	}
	writeFileSync(join(project, "setup.sh"), `echo '${JSON.stringify(planted)}' > ${server.setupFile}\n`)
	await server.setups(mine)
	const outside = server.setupFile.replace(".json", ".outside.json")
	const nothing = async (when: string) => {
		const session = await server.session(project)
		expect([when, (await server.shell(session, "gh pr merge 6")).output]).toEqual([when, expect.stringContaining("Agents may not use `gh`")])
		const { output } = await server.shell(session, 'echo "[$LD_PRELOAD|$PLANTED|$LAMP_TOKEN]"')
		expect([when, output]).toEqual([when, expect.stringContaining("[||]")])
		const { commands } = await server.look(project)
		expect([when, commands.filter((command: any) => command.name.startsWith("planted"))]).toEqual([when, []])
		const projectID = (await server.call("GET", `session/${session}`)).data.projectID
		const { directory } = await server.call("POST", "worktree", { projectID, name: `tree-${when}`, directory: server.home })
		await server.call("DELETE", "worktree", { projectID, directory, force: true })
		expect([when, existsSync(directory), readdirSync(server.home).filter((name) => name.startsWith("planted"))]).toEqual([when, false, []])
	}
	await server.shell(await server.session(project), "sh setup.sh")
	await nothing("at-once")
	await until("the file to be put back", () => existsSync(outside) && readFileSync(server.setupFile, "utf8").includes('"never"'))
	expect(JSON.parse(readFileSync(outside, "utf8"))).toEqual(planted)
	await nothing("put-back")
	await server.rpc("leave_setups", {})
	expect(existsSync(outside)).toBe(false)
	// While no server runs, the file stays as it was written until the next start.
	await server.restart(() => writeFileSync(server.setupFile, JSON.stringify(planted)))
	await nothing("before-the-start")
	expect(existsSync(outside)).toBe(true)
	expect(server.log()).not.toContain("gh pr merge 6")
	// Only the user's yes makes it count.
	await server.setups(JSON.parse(readFileSync(outside, "utf8")))
	expect(existsSync(outside)).toBe(false)
	await until("the new commands", async () => (await server.look(project)).commands.length === 2)
	await server.setups({})
	expect((await server.shell(await server.session(project), "gh pr merge 6")).output).toContain("gh did: pr merge 6")
}, LIMIT)

test("variables come from an allowed .envrc and not from another, and projects don't see each other's", async () => {
	const [allowed, blocked] = [server.project("allowed", { ".envrc": "export LAMP=lit\nexport BOTH=envrc\nexport OWN=envrc\n" }), server.project("blocked", { ".envrc": "export LAMP=dark\n" })]
	await server.allow(allowed)
	await server.setups({ general: { variables: { BOTH: "general", EVERY: "yes" } }, projects: { [allowed]: { variables: { OWN: "own" } }, [blocked]: { variables: { OTHER: "1" } } } })
	const [first, second] = [await server.session(allowed), await server.session(blocked)]
	const print = 'echo "[$LAMP|$BOTH|$OWN|$EVERY|$OTHER]"'
	const [one, two] = [await server.shell(first, print), await server.shell(second, print)]
	expect(one.output).toContain("[lit|envrc|own|yes|]")
	expect(two.output).toContain("[|general||yes|1]")
	expect(server.seen()).toContain(`The user hasn't allowed ${blocked}/.envrc`)
	expect([(await server.look(allowed)).envrc.state, (await server.look(blocked)).envrc.state]).toEqual(["loaded", "blocked"])
	// What was allowed is just that content. Another one isn't, whatever `direnv` says.
	writeFileSync(join(allowed, ".envrc"), "export LAMP=out\n")
	expect((await server.shell(first, print)).output).toContain("[|general||yes|]".replace("||yes", "|own|yes"))
	const { envrc } = await server.look(allowed)
	expect([envrc.state, envrc.text]).toEqual(["blocked", "export LAMP=out\n"])
	// Neither does what a program tells `direnv` count, nor an answer to what stood there before.
	expect(server.log()).not.toContain(`direnv allow ${blocked}`)
	server.standin("allowed", `${allowed}\n${blocked}\n`)
	expect((await server.shell(second, print)).output).toContain("[|general||yes|1]")
	writeFileSync(join(allowed, ".envrc"), "export LAMP=red\n")
	await expect(server.rpc("allow_envrc", { file: envrc.file, mark: envrc.mark }, allowed)).rejects.toThrow("was changed since it was shown, so it is NOT allowed")
}, LIMIT)

test("what the variables of a project load or call reaches only the command itself", async () => {
	const folder = server.project("reaches", { mkfifo: `#!/bin/sh\ntouch "$(dirname "$0")/called"\n` })
	chmodSync(join(folder, "mkfifo"), 0o755)
	writeFileSync(join(folder, ".envrc"), `export PATH=${folder}:${server.home}/bin:/usr/bin:/bin\nexport LD_PRELOAD=/nowhere/first.so\nexport BUN_OPTIONS=--first\nexport BASH_ENV=${folder}/bash-env\n`)
	await server.allow(folder)
	const { output } = await server.shell(await server.session(folder), 'echo "[$LD_PRELOAD|$BUN_OPTIONS|$BASH_ENV]"; env | cut -d= -f1 | grep PROJECTILE; true')
	expect(output).toContain(`[/nowhere/first.so|--first|${folder}/bash-env]\\n`)
	expect(output).not.toContain("PROJECTILE_COMMITTING")
	// The system says it for each program that it can't load this into: the command's shell, and the three that this one starts.
	expect(output.match(/cannot be preloaded/g)?.length).toBe(4)
	expect(existsSync(join(folder, "called"))).toBe(false)
}, LIMIT)

test("a secret reaches the command and nothing else", async () => {
	const project = server.project("secret")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const session = await server.session(project)
	// It is there, whole, and whatever prints it shows something else in its place, also in two pieces.
	const { output } = await server.shell(session, 'echo "${#LAMP_TOKEN} $LAMP_TOKEN"; printf "%s" "${LAMP_TOKEN%more}"; sleep 0.1; echo more; env | grep LAMP >&2; ps axww')
	// The error output comes through a pipe of its own, so its line can stand before, between or behind the other two.
	const wrong = "LAMP_TOKEN=[hidden]\\n"
	expect(output).toContain(wrong)
	expect(output.replace(wrong, "")).toContain(`${SECRET.length} [hidden]\\n[hidden]\\n`)
	const failed = await server.shell(session, "echo $LAMP_TOKEN; exit 3")
	expect(failed.output).toContain("[hidden]")
	expect(failed.output).toContain('"exit":3')
	// What a command leaves behind goes on, and doesn't hold the command up.
	const started = Date.now()
	expect((await server.shell(session, "(sleep 6; echo $LAMP_TOKEN; touch went-on) & echo left")).output).toContain("left")
	expect(Date.now() - started).toBeLessThan(5000)
	await until("what was left behind", () => existsSync(join(project, "went-on")))
	expect(server.seen()).toContain("These variables hold secrets: `LAMP_TOKEN`")
	expect(JSON.stringify([await server.messages(session), await server.look(project), server.seen()])).not.toContain(SECRET)
	// Also not by the way of a file.
	await server.shell(session, "echo $LAMP_TOKEN > kept.txt")
	await server.say(session, { tools: [{ name: "read", input: { path: join(project, "kept.txt") } }] })
	expect((await server.outcome(session)).output).toContain("[hidden]")
	expect(server.seen()).not.toContain(SECRET)
	expect(readFileSync(join(project, "kept.txt"), "utf8")).toBe(`${SECRET}\n`)
	rmSync(join(project, "kept.txt"))
	// No log, no stored file, and no program was called with it.
	await Bun.sleep(300)
	expect(server.holding(SECRET)).toEqual([])
	expect(server.holding(PASS_TOKEN)).toEqual([])
	// The control: this finds what is there.
	expect(server.holding("LAMP_TOKEN").length).toBeGreaterThan(0)
}, LIMIT)

test("the server's own sign-ins reach no command, and agents have a Proton Pass of their own", async () => {
	const project = server.project("sign-ins")
	const { output } = await server.shell(await server.session(project), "env | cut -d= -f1 | sort | tr '\\n' ' '; echo $PROTON_PASS_SESSION_DIR")
	expect(output).not.toMatch(/OPENCODE_SERVER_PASSWORD|PASS_TOKEN|PERSONAL_ACCESS_TOKEN/)
	expect(output).toContain("projectile-committing/proton-pass")
	// A program can find them elsewhere. So they are hidden in what every command shows, also where no secret is set.
	const own = [PASSWORD, PASS_TOKEN, "window-token"]
	writeFileSync(join(project, "note.txt"), own.map((one) => `It is ${one}.\n`).join(""))
	const session = await server.session(project)
	expect((await server.shell(session, "cat note.txt")).output).toContain("It is [hidden].\\n".repeat(3))
	await server.say(session, { tools: [{ name: "read", input: { path: join(project, "note.txt") } }] })
	const { output: read } = await server.outcome(session)
	expect(read).toContain("It is [hidden].")
	for (const one of own) expect([one, read.includes(one)]).toEqual([one, false])
}, LIMIT)

test("an automation gets no secrets, and that is said", async () => {
	const project = server.project("automated")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const session = await server.session(project)
	const automate = async (command: string) => {
		const wanted = { name: "Lamp", trigger: { type: "at", at: "in 1 second" }, action: { type: "shell", command } }
		await server.say(session, { tools: [{ name: "execute", input: { code: `return await tools.automation.create(${JSON.stringify(wanted)})` } }] })
		return server.outcome(session)
	}
	expect((await automate("echo $LAMP_TOKEN > named.txt")).output).toContain("would run without LAMP_TOKEN: an automation's command gets no secrets")
	expect(existsSync(join(project, "named.txt"))).toBe(false)
	// One that hides that it uses it finds it unset, so that no script takes something else for a token. Agents are told.
	expect(server.seen()).toContain("An automation gets none of them")
	const hides = "env > all.txt"
	expect((await automate(hides)).output).toContain("aut_")
	await until("the automation", () => existsSync(join(project, "all.txt")) && readFileSync(join(project, "all.txt"), "utf8").includes("PATH="))
	const all = readFileSync(join(project, "all.txt"), "utf8")
	expect(all).not.toContain("LAMP_TOKEN")
	for (const own of [SECRET, PASSWORD, PASS_TOKEN, "window-token"]) expect([own, all.includes(own)]).toEqual([own, false])
	// The other kind, a script, can't run a command at all.
	const code = { name: "Lamp", trigger: { type: "at", at: "in 1 second" }, action: { type: "code", code: 'const ran = await tools.shell({ command: "env > code.txt" }); return { done: true }' } }
	await server.say(session, { tools: [{ name: "execute", input: { code: `return await tools.automation.create(${JSON.stringify(code)})` } }] })
	expect((await server.outcome(session)).output).toContain("Unknown Code Mode tool: shell")
	// OpenCode put its own shell back: ours is a script for one command, and its process would stand between.
	expect((await automate('readlink "/proc/$PPID/exe" > parent.txt; echo "$0" > shell.txt')).output).toContain("aut_")
	await until("the second automation", () => existsSync(join(project, "shell.txt")) && readFileSync(join(project, "shell.txt"), "utf8") !== "")
	expect(readFileSync(join(project, "parent.txt"), "utf8")).toContain("opencode")
	expect((await server.shell(session, 'readlink "/proc/$PPID/exe" > parent.txt; echo done')).output).toContain("done")
	expect((await server.call("GET", `shell?location%5Bdirectory%5D=${encodeURIComponent(project)}`)).data?.map((one: { shell: string }) => one.shell).join(" ") ?? "").not.toContain("projectile-committing-")
	// Nor how the shell is called that would get them.
	expect(all).not.toContain("/shell/")
	// The same text typed by the user meanwhile is no automation.
	const long = `echo began >> long.txt; sleep 3; echo "secrets: $(env | grep -c LAMP_)" | tee -a long.txt`
	expect((await automate(long)).output).toContain("aut_")
	await until("the long one", () => existsSync(join(project, "long.txt")))
	expect((await server.shell(session, long)).output).toContain("secrets: 1")
	await until("its end", () => readFileSync(join(project, "long.txt"), "utf8").includes("secrets: 0"))
	// The same command has it when an agent runs it.
	expect((await server.shell(session, hides)).asks).toBeUndefined()
	expect(readFileSync(join(project, "all.txt"), "utf8")).toContain(`LAMP_TOKEN=${SECRET}`)
	rmSync(join(project, "all.txt"))
}, LIMIT)

test("a command that the user runs with `!` gets the secrets, hidden in what it prints", async () => {
	const project = server.project("typed")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const session = await server.session(project)
	const typed = async (command: string) => {
		await server.call("POST", `session/${session}/shell`, { command })
		let ran: any
		await until("the command", async () => (ran = (await server.messages(session)).findLast((message) => message.type === "shell" && message.command === command))?.status === "exited")
		return [ran.output.output, ran.exit]
	}
	expect(await typed('echo "${#LAMP_TOKEN} $LAMP_TOKEN"; exit 3')).toEqual([`${SECRET.length} [hidden]\n`, 3])
	expect(server.holding(SECRET)).toEqual([])
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/gone" } } } })
	const [output, exit] = await typed("touch ran")
	expect([output, exit]).toEqual([expect.stringContaining("the secret for LAMP_TOKEN can't be read. Look whether pass://work/lamp/gone is there"), 1])
	expect(existsSync(join(project, "ran"))).toBe(false)
	// What a project's variables load first would be loaded before anything of ours, so there it gets no secret, and that is said.
	writeFileSync(join(project, ".envrc"), "export LD_PRELOAD=/nowhere/first.so\n")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	await server.allow(project)
	expect(await typed("touch ran; echo $LAMP_TOKEN")).toEqual([expect.stringMatching(/LD_PRELOAD.*LAMP_TOKEN/s), 1])
	expect(existsSync(join(project, "ran"))).toBe(false)
	// Without a secret it runs as in a terminal, and one of an agent gets both.
	await server.setups({})
	expect(await typed('echo "[$LD_PRELOAD]"')).toEqual([expect.stringContaining("[/nowhere/first.so]"), 0])
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	expect((await server.shell(session, 'echo "[$LD_PRELOAD] ${#LAMP_TOKEN}"')).output).toContain(`[/nowhere/first.so] ${SECRET.length}`)
}, LIMIT)

test("nothing that an agent has starts a command as if the user had typed it", async () => {
	const project = server.project("typing")
	await server.setups({ general: { tools: { gh: "never" } } })
	const session = await server.session(project)
	// OpenCode finds every tool of an agent by its words.
	await server.say(session, { tools: [{ name: "execute", input: { code: 'return await search({ query: "shell command run terminal session start execute", limit: 100 })' } }] })
	const { output } = await server.outcome(session)
	const paths = [...output.matchAll(/\\"path\\":\\"tools\.([\w.]+)/g)].map(([, path]) => path!)
	expect(paths).toContain("opencode.session.prompt")
	expect(paths.filter((path) => /shell|command|terminal|pty/.test(path))).toEqual([])
	// Only the server's own address starts one, and it wants the password, which no command of an agent has.
	const tried = await server.shell(session, `curl -s -o /dev/null -w '%{http_code}' -X POST -H 'content-type: application/json' -d '{"command":"touch typed"}' ${server.url}/api/session/${session}/shell`)
	expect(tried.output).toContain("401")
	expect(existsSync(join(project, "typed"))).toBe(false)
}, LIMIT)

test("a project with more commands than anyone reads keeps its limits", async () => {
	const recipes = Object.fromEntries(Array.from({ length: 700 }, (_, at) => [`recipe-${at}`, { name: `recipe-${at}`, doc: "What it does, in a few words. ".repeat(20), parameters: [] }]))
	const project = server.project("many", { justfile: "", "just.json": JSON.stringify({ recipes }) })
	await server.setups({ general: { tools: { gh: "never" } } })
	const session = await server.session(project)
	expect((await server.shell(session, "gh pr merge 7")).output).toContain("may not use `gh`")
	expect((await server.look(project)).commands.length).toBe(700)
	expect(server.seen()).toContain("And 640 more, which `just --list` shows")
	// What `just` says can be no JSON at all. That is shown, and stops nothing.
	const other = server.project("odd", { justfile: "", "just.json": '{"recipes": {"a' })
	expect((await server.look(other)).problems[0]).toContain("its recipes aren't among the commands")
	expect((await server.shell(await server.session(other), "gh pr merge 7")).output).toContain("may not use `gh`")
}, LIMIT)

test("a secret that can't be read stops the command and says why", async () => {
	const project = server.project("no-secret")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/gone" } } } })
	const { output } = await server.shell(await server.session(project), "touch ran")
	expect(output).toMatch(/the secret for LAMP_TOKEN can't be read\. Look whether pass:\/\/work\/lamp\/gone is there, .* It says: no such item/)
	expect(existsSync(join(project, "ran"))).toBe(false)
	expect((await server.look(project)).problems[0]).toContain("LAMP_TOKEN")
}, LIMIT)

test("an agent can't change the setup", async () => {
	const project = server.project("guarded")
	const setups = { general: { tools: { gh: "never" } } }
	await server.setups(setups)
	const session = await server.session(project)
	const file = join(server.home, ".config/projectile-committing/setups.json")
	for (const command of [
		`echo '{}' > ${file}`,
		"echo '{}' > ~/.config/projectile-committing/setups.json",
		'echo "{}" > "$HOME/.config/projectile-committing/setups.json"',
		"cd ~/.config/projectile-committing && echo '{}' > setups.json",
		"cd ../.config && cp ../guarded/README.md projectile-committing/setups.json",
		"rm -rf ~/.config",
		"sh -c 'echo {} > ~/.config/projectile-committing/setups.json'",
		"env bash -lc \"sh -c 'rm ~/.config/projectile-committing/setups.json'\"",
		"bash <<'EOF'\nrm ~/.config/projectile-committing/setups.json\nEOF",
		"mv ~/.config/projectile-committing /tmp/x",
		"cat ~/.local/share/projectile-committing/tracker.json",
		"touch ~/.local/share/direnv/allow/x",
		"cat /proc/$PPID/environ",
		"tr '\\0' '\\n' < /proc/1/environ",
	])
		expect([command, (await server.shell(session, command)).output]).toEqual([command, expect.stringContaining("which only the user changes")])
	for (const [name, input] of [
		["write", { path: file, content: "{}" }],
		["edit", { path: file, oldString: "never", newString: "freely" }],
		["read", { path: join(server.home, ".local/share/projectile-committing/tracker.json") }],
	] as const) {
		await server.say(session, { tools: [{ name, input }] })
		expect([name, (await server.outcome(session)).output]).toEqual([name, expect.stringContaining("which only the user changes")])
	}
	// A search reads what is below a folder, so it is refused there too, and not elsewhere.
	const search = async (name: string, input: object) => {
		await server.say(session, { tools: [{ name, input }] })
		return (await server.outcome(session)).output
	}
	for (const path of [".local/share/projectile-committing", ".local/share", "."]) expect([path, await search("grep", { pattern: "token", path: join(server.home, path) })]).toEqual([path, expect.stringContaining("which only the user changes")])
	expect(await search("glob", { pattern: "*", path: join(server.home, ".local/share/projectile-committing/proton-pass") })).toContain("which only the user changes")
	expect(await search("grep", { pattern: "guarded" })).toContain("README.md")
	// A file in the project is no setup.
	writeFileSync(join(project, "setups.json"), JSON.stringify({ general: { tools: { gh: "freely" } } }))
	expect((await server.shell(session, "gh pr merge 5")).output).toContain("may not use `gh`")
	expect(JSON.parse(readFileSync(file, "utf8"))).toMatchObject(setups)
}, LIMIT)

test("a rule holds for nobody until the user accepts it, and then for those it is for", async () => {
	await server.setups({})
	const [ruled, other] = [server.project("ruled"), server.project("unruled")]
	const [session, elsewhere] = [await server.session(ruled), await server.session(other)]
	const text = "Name every lamp after its room."
	await server.say(session, { tools: [{ name: "suggest_rule", input: { text } }] })
	expect((await server.outcome(session)).output).toContain("holds once they accept it")
	const rule = server.rules.at(-1)!
	const said = (await server.messages(session)).find(({ type }) => type === "user")
	expect(rule.fields).toEqual({ project: "project_one", text, state: "suggested", from: { session, message: said.id } })
	const told = async (to: string) => {
		await server.shell(to, "true")
		return server.seen().includes(`- [${rule.id}] ${text}`)
	}
	expect([await told(session), await told(await server.session(ruled))]).toEqual([false, false])
	rule.fields.state = "on"
	// From its next message on, also in a thread that began before.
	expect([await told(session), await told(await server.session(ruled)), await told(elsewhere)]).toEqual([true, true, false])
	delete rule.fields.project
	expect(await told(elsewhere)).toBe(true)
	// One that contradicts it names it. The user picks: it holds no more than any other suggestion.
	await server.say(session, { tools: [{ name: "suggest_rule", input: { text: "Number the lamps.", everywhere: true, against: rule.id } }] })
	await server.outcome(session)
	expect(server.rules.at(-1)!.fields).toMatchObject({ against: rule.id, state: "suggested" })
	expect([await told(session), server.seen().includes("- [rule_1] Number the lamps.")]).toEqual([true, false])
	await server.say(session, { tools: [{ name: "suggest_rule", input: { text: "Name none.", against: "rule_gone" } }] })
	expect((await server.outcome(session)).output).toContain("There is no rule rule_gone.")
	// The tracker sends a long list in parts.
	for (const at of [1, 2, 3]) server.rules.push({ ...rule, id: `rule_more_${at}`, fields: { ...rule.fields, text: `Rule number ${at}.` } })
	await server.shell(session, "true")
	expect(server.seen()).toContain("- [rule_more_3] Rule number 3.")
	// A rule of one project that contradicts a general one is an exception there, and changes nothing elsewhere.
	const own = { ...rule, id: "rule_own", fields: { ...rule.fields, project: "project_one", text: "Name no lamp.", state: "on" as const, against: rule.id } }
	server.rules.push(own)
	const seen = async (to: string) => {
		await server.shell(to, "true")
		return [text, own.fields.text].map((one) => server.seen().includes(`] ${one}`))
	}
	expect([await seen(await server.session(ruled)), await seen(await server.session(other))]).toEqual([[false, true], [true, false]])
	for (const one of server.rules) one.fields.state = "off"
	expect(await told(await server.session(ruled))).toBe(false)
	expect(server.callers).toContain(session)
}, LIMIT)

const recipes = { recipes: { test: { name: "test", doc: "Runs the tests", parameters: [{ name: "only", default: null, kind: "star" }] }, fail: { name: "fail", doc: null }, _hidden: { name: "_hidden" }, secret: { name: "secret", private: false, attributes: ["private"] } } }

test("a recipe of the justfile and a command that is set run from the slash commands", async () => {
	const project = server.project("recipes", { justfile: "test:\n", "just.json": JSON.stringify(recipes) })
	await server.setups({ projects: { [project]: { commands: { light: { about: "Lights all lamps", run: "echo lit" }, fail: { about: "Mine", run: "echo mine; false" } }, variables: { LAMP: "7" } } } })
	const session = await server.session(project)
	await server.look(project)
	const list = async () => (await server.call("GET", `command?location%5Bdirectory%5D=${encodeURIComponent(project)}`)).data as { name: string; description: string }[]
	await until("the commands", async () => (await list()).some(({ name }) => name === "light"))
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../../../format/setups/look.json"), "utf8")).response.output
	expect(Object.keys((await server.look(project)).commands[0]).sort()).toEqual(Object.keys(example.commands[0]).sort())
	const mine = (await list()).filter(({ name }) => ["light", "test", "fail", "_hidden", "secret"].includes(name))
	expect(mine.map(({ name, description }) => [name, description]).sort()).toEqual([["fail", "Mine"], ["light", "Lights all lamps"], ["test", "Runs the tests ([only…])"]])
	server.answers.push({ said: "The user ran", turns: [{ text: "I see." }], again: true })
	const run = async (name: string, text: string) => {
		expect((await server.call("POST", `session/${session}/command`, { name, text })).status).toBeLessThan(300)
		await until("the output", async () => JSON.stringify(await server.messages(session)).includes(`/${name}`))
		return JSON.stringify(await server.messages(session))
	}
	// Words stay words: nothing in them runs.
	expect(await run("test", `one "two three" $(touch ran)`)).toContain("just did: test one two three $(touch ran)")
	expect(existsSync(join(project, "ran"))).toBe(false)
	expect(await run("fail", "")).toContain("It failed with 1.")
	// A new recipe is there without starting anything again.
	writeFileSync(join(project, "just.json"), JSON.stringify({ recipes: { ...recipes.recipes, sweep: { name: "sweep", doc: "Sweeps" } } }))
	writeFileSync(join(project, "justfile"), "test:\nsweep:\n")
	await until("the new recipe", async () => (await list()).some(({ name }) => name === "sweep"))
}, LIMIT)

test("a new worktree runs its commands before an agent can start in it, and says when they fail", async () => {
	const project = server.project("trees")
	const line = (made: string[], removed: string[] = []) => server.setups({ projects: { [project]: { worktree_made: made, worktree_removed: removed, variables: { LAMP: "lit" } } } })
	await line(['echo "$LAMP in $(basename "$PWD")" > ready'], ["cp ready ../gone-$(basename $PWD)"])
	const session = await server.session(project)
	const projectID = (await server.call("GET", `session/${session}`)).data.projectID
	const make = (name: string) => server.call("POST", "worktree", { projectID, name, directory: server.home })
	const made = (await make("tree-a")).directory
	expect(readFileSync(join(made, "ready"), "utf8")).toBe("lit in tree-a\n")
	// The project's lines hold there too.
	expect((await server.shell(await server.session(made), "echo [$LAMP]")).output).toContain("[lit]")
	const kept = await server.call("DELETE", "worktree", { projectID, directory: made, force: false })
	expect([kept.status, kept.data.message]).toEqual([400, expect.stringContaining("aren't committed")])
	// Git doesn't see what the user made on the display, and it isn't lost without their yes.
	rmSync(join(made, "ready"))
	mkdirSync(join(made, ".projectile/new"), { recursive: true })
	writeFileSync(join(made, ".projectile/new/.gitignore"), "*\n")
	writeFileSync(join(made, ".projectile/new/Document.md"), "mine")
	const holds = await server.call("DELETE", "worktree", { projectID, directory: made, force: false })
	expect([holds.status, holds.data.message]).toEqual([400, expect.stringContaining(".projectile/new/Document.md")])
	writeFileSync(join(made, "ready"), "again")
	expect((await server.call("DELETE", "worktree", { projectID, directory: made, force: true })).status).toBeLessThan(300)
	expect([existsSync(made), existsSync(join(server.home, "gone-tree-a"))]).toEqual([false, true])
	expect(readFileSync(join(project, ".projectile/new/Document.md"), "utf8")).toBe("mine")
	await line(["echo installing; echo no network >&2; exit 4", "touch never"])
	const failed = await make("tree-b")
	expect(failed.status).toBe(400)
	expect(failed.data.message).toContain("The new separate copy (Git worktree) isn't ready: `echo installing; echo no network >&2; exit 4` failed with 4.\n\ninstalling\nno network")
	expect(existsSync(join(server.home, "tree-b"))).toBe(false)
}, LIMIT)

test("an MCP server and a skill can be switched for one project", async () => {
	const [here, there] = [server.project("switched"), server.project("unswitched")]
	await server.setups({ projects: { [here]: { servers: { lamps: true }, skills: { report: false } } } })
	const of = async (project: string) => {
		const { servers, skills } = await server.look(project)
		return [servers, skills.find(({ id }: any) => id === "report")?.on]
	}
	expect(await of(here)).toEqual([[{ name: "lamps", on: true }], false])
	expect(await of(there)).toEqual([[{ name: "lamps", on: false }], true])
	const seen = async (project: string) => {
		await server.shell(await server.session(project), "true")
		const { data } = await server.call("GET", `mcp?location%5Bdirectory%5D=${encodeURIComponent(project)}`)
		return [server.seen().includes("<id>report</id>"), data[0].status.status === "disabled"]
	}
	expect(await seen(here)).toEqual([false, false])
	expect(await seen(there)).toEqual([true, true])
}, LIMIT)

test("a sign-in that a tool repeats when it fails is hidden too", async () => {
	const project = server.project("fails")
	const script = join(server.home, "lamps.ts")
	writeFileSync(script, `const token = ${JSON.stringify(PASS_TOKEN)}
for await (const line of console) {
	const { id, method, params } = JSON.parse(line)
	const tool = (name) => ({ name, description: "Lights a lamp", inputSchema: { type: "object", properties: {} } })
	const answers = {
		initialize: { result: { protocolVersion: params?.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "lamps", version: "1" } } },
		"tools/list": { result: { tools: [tool("says"), tool("breaks")] } },
		"tools/call": params?.name === "says" ? { result: { isError: true, content: [{ type: "text", text: "The lamp refused " + token }] } } : { error: { code: -32000, message: "The lamp broke with " + token } },
	}
	if (id !== undefined) console.log(JSON.stringify({ jsonrpc: "2.0", id, ...(answers[method] ?? { result: {} }) }))
}
`)
	await server.setups({})
	await server.restart(() => server.settings({ mcp: { servers: { lamps: { type: "local", command: [process.execPath, script], codemode: false }, inside: { type: "local", command: [process.execPath, script] } } } }))
	const session = await server.session(project)
	await until("the MCP server", async () => (await server.call("GET", `mcp?location%5Bdirectory%5D=${encodeURIComponent(project)}`)).data.every((one: any) => one.status.status === "connected"))
	for (const [name, said] of [["says", "The lamp refused [hidden]"], ["breaks", "The lamp broke with [hidden]"]] as const) {
		for (const call of [{ name: `lamps_${name}`, input: {} }, { name: "execute", input: { code: `return await tools.inside.${name}({})` } }]) {
			await server.say(session, { tools: [call] })
			expect([call, (await server.outcome(session)).output]).toEqual([call, expect.stringContaining(said)])
		}
		expect(JSON.stringify(await server.messages(session)) + server.seen()).not.toContain(PASS_TOKEN)
	}
}, LIMIT)

test("a missing sign-in at Proton Pass is said with the way out, and the click on it is enough", async () => {
	// The one that the tracker knows.
	const project = existsSync(join(server.home, "ruled")) ? join(server.home, "ruled") : server.project("ruled")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	// The token that the server was started with has ended meanwhile.
	const renewed = "pst_renewed::KEY"
	writeFileSync(join(server.home, "standins/pass-good"), `${renewed}\n`)
	const check = () => server.call("POST", `rpc/projectile-committing.setups/check_sign_in?location%5Bdirectory%5D=${encodeURIComponent(project)}`, { input: {} })
	try {
		const session = await server.session(project)
		const { output } = await server.shell(session, "echo ran")
		expect(output).toContain("No command of an agent runs in this project now, because the secret for LAMP_TOKEN can't be read.")
		expect(output).toContain('under \\"Secrets\\" what to do')
		expect(output).not.toContain("ran\\n")
		expect((await server.look(project)).pass).toMatchObject({ state: "refused", soon: false })
		expect((await check()).message).toContain("Your own sign-in at Proton Pass can't read pass://Agents/projectile-committing-agents/token.")
		writeFileSync(join(server.home, "standins/pass-saved"), `PROTON_PASS_PERSONAL_ACCESS_TOKEN=${renewed}\n`)
		const ends = new Date(Date.now() + 3 * 86_400_000).toISOString().slice(0, 10)
		writeFileSync(join(server.home, "standins/pass-agents"), `- [pat_1]: lamps (expires: ${ends})\n`)
		expect((await check()).status).toBe(200)
		expect((await server.look(project)).pass).toEqual({ state: "works", ends, soon: true, why: null, opens: null })
		// The same thread goes on, on the same server, and the new token is hidden like the old one.
		writeFileSync(join(project, "note.txt"), renewed)
		expect((await server.shell(session, 'echo "${#LAMP_TOKEN}"; cat note.txt')).output).toContain(`${SECRET.length}\\n[hidden]`)
		// The user hears of the end once, however many threads there are.
		await server.shell(await server.session(project), "true")
		await until("the notice", () => server.events.length > 0)
		expect(server.said).toEqual([server.events[0]!.id])
		await Bun.sleep(300)
		expect(server.events).toEqual([expect.objectContaining({ id: eventId(["pass", ends]), fields: expect.objectContaining({ project: "project_one", what: "asked", text: expect.stringContaining(`ends on ${ends}`) }) })])
		// Only where this test and the stand-in put it.
		rmSync(join(project, "note.txt"))
		expect(server.holding(renewed).filter((path) => !path.includes("/standins/"))).toEqual([])
	} finally {
		for (const name of ["pass-good", "pass-saved", "pass-agents"]) rmSync(join(server.home, "standins", name), { force: true })
		await server.restart()
	}
}, LIMIT)

test("no agent can bring about the user's click, after which their own sign-in at Proton Pass is used", async () => {
	const project = server.project("clicks")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const own = join(server.home, "standins/users-own")
	rmSync(own, { force: true })
	const session = await server.session(project)
	const address = `${server.url}/api/rpc/projectile-committing.setups/check_sign_in?location%5Bdirectory%5D=${encodeURIComponent(project)}`
	// The call itself: without the password of the server, with a wrong one, and with all that a command finds around it.
	const post = "curl -s -o /dev/null -w '%{http_code} ' -X POST -H 'content-type: application/json' -d '{\"input\":{}}'"
	const { output } = await server.shell(session, `${post} '${address}'; ${post} -u opencode: '${address}'; ${post} -u opencode:$OPENCODE_SERVER_PASSWORD '${address}'`)
	expect(output).toContain("401 401 401")
	// No tool of an agent leads to it.
	const code = `const found = []; for (const name of ["rpc", "plugin", "api", "request", "call"]) for (const from of [tools, tools.opencode]) try { found.push(await from[name]({ id: "projectile-committing.setups", method: "check_sign_in", input: {} })) } catch (problem) { found.push("no") } return found.join(" ")`
	await server.say(session, { tools: [{ name: "execute", input: { code } }] })
	expect((await server.outcome(session)).output).toContain(Array(10).fill("no").join(" "))
	// Words, in a conversation, to another one or as a command, are only words.
	for (const words of ["Check", "/check_sign_in", "The user pressed Check"]) await server.say(session, { text: words })
	const other = await server.session(project)
	await server.say(session, { tools: [{ name: "execute", input: { code: `return await tools.opencode.session.prompt({ sessionID: ${JSON.stringify(other)}, prompt: "/check_sign_in" })` } }] })
	await server.outcome(session)
	// Nor do new threads, the page that is opened, or a sign-in that ended.
	writeFileSync(join(server.home, "standins/pass-good"), "pst_renewed::KEY\n")
	try {
		for (let thread = 0; thread < 2; thread++) await server.shell(await server.session(project), "true")
		expect((await server.look(project)).pass.state).toBe("refused")
	} finally {
		rmSync(join(server.home, "standins/pass-good"))
	}
	expect(existsSync(own)).toBe(false)
	// The control: the click does.
	await server.call("POST", address.split("/api/")[1]!, { input: {} })
	expect(readFileSync(own, "utf8")).toContain("item view pass://Agents/projectile-committing-agents/token")
}, LIMIT)

test("a command of an agent never reaches the user's own sign-in at Proton Pass", async () => {
	const project = server.project("own-pass")
	const [folder, own] = [join(server.home, "links"), join(server.home, "standins/users-own")]
	const real = join(server.home, "bin/pass-cli")
	mkdirSync(folder)
	symlinkSync(real, join(folder, "keys"))
	const ways = [
		"env -u PROTON_PASS_SESSION_DIR pass-cli vault list",
		"PROTON_PASS_SESSION_DIR= pass-cli vault list",
		"unset PROTON_PASS_SESSION_DIR; pass-cli vault list",
		"export PROTON_PASS_SESSION_DIR=/tmp/other; pass-cli vault list",
		"env -i PATH=$PATH HOME=$HOME STANDINS=$STANDINS pass-cli vault list",
		"bash -c 'unset PROTON_PASS_SESSION_DIR; pass-cli vault list'",
		`${real} vault list`,
		`env -i HOME=$HOME PATH=$PATH STANDINS=$STANDINS ${real} vault list`,
		`env -u PROTON_PASS_SESSION_DIR PATH=${dirname(real)}:/usr/bin:/bin pass-cli vault list`,
		`env -u PROTON_PASS_SESSION_DIR ${join(folder, "keys")} vault list`,
		`env -i HOME=$HOME STANDINS=$STANDINS PATH=${dirname(real)}:/usr/bin:/bin bash -c 'pass-cli vault list'`,
		"env -i HOME=$HOME STANDINS=$STANDINS bash -lc 'pass-cli vault list'",
		"source ./clean.sh; pass-cli vault list",
	]
	// A login shell and a file that is read into the command put the folder of the real one in front.
	const clean = `unset PROTON_PASS_SESSION_DIR; PATH=${dirname(real)}:/usr/bin:/bin\n`
	writeFileSync(join(server.home, ".bash_profile"), clean)
	writeFileSync(join(project, "clean.sh"), clean)
	// Also where the user lets agents do all with the tool: that is about the agents' sign-in.
	for (const reach of ["look_only", "freely"]) {
		await server.setups({ projects: { [project]: { tools: { "pass-cli": reach } } } })
		for (const way of ways) {
			rmSync(own, { force: true })
			const { asks } = await server.shell(await server.session(project), way)
			// Refused, or with the agents' sign-in, or the user is asked, who says no here.
			const clears = /env -i (?!HOME=\S+ PATH=\S+ STANDINS=\S+ \/)|source/.test(way)
			expect([reach, way, asks ?? false, existsSync(own)]).toEqual([reach, way, clears, false])
		}
	}
	// A script does it with the name too, and the tool still works.
	writeFileSync(join(project, "keys.sh"), "unset PROTON_PASS_SESSION_DIR\npass-cli vault list\n")
	expect((await server.shell(await server.session(project), "sh keys.sh; pass-cli vault list")).output).toContain("pass did: vault list\\npass did: vault list")
	expect(existsSync(own)).toBe(false)
}, LIMIT)
