// No agent acts as the user by way of OpenCode's own command line. First what it was before: everything here worked.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { existsSync, readFileSync, symlinkSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { isKept, Kept } from "./guard.ts"
import { judge } from "./judge.ts"
import { PASSWORD, Server, until } from "./stand-ins.ts"

const LIMIT = 50_000
const program = join(import.meta.dir, "../../node_modules/@opencode/cli-linux-x64/bin/opencode")
let server: Server
beforeAll(async () => {
	server = await Server.start({ service: true })
	symlinkSync(program, join(server.home, "bin/opencode"))
}, 60_000)
afterAll(() => server?.stop())

/** Programs that are there. */
const THERE = /^(cargo|bun|npm|bunx|npx|pnpm|git|ls|grep|time|timeout|make|sh)$/
const there = (name: string) => (THERE.test(name) ? `/usr/bin/${name}` : undefined)
const judged = (command: string, real: (program: string) => string | undefined = there) => judge({ parts: [command], whole: command, tools: new Map(), real }).effect

test("it is refused however it is started, and its name elsewhere means nothing", () => {
	for (const command of [
		"opencode api get /api/session",
		"opencode",
		"opencode .",
		"opencode run hello",
		"opencode --server http://127.0.0.1:1 run hello",
		"opencode service get password",
		"opencode auth export",
		"opencode mcp add x --global",
		"opencode $X",
		"opencode --version; opencode pair",
		"/usr/lib/opencode/bin/opencode api get /",
		"team/node_modules/.bin/opencode api get /",
		"$HOME/.opencode/bin/opencode api get /",
		"npx opencode-ai api get /",
		"npx -y opencode-ai@latest api get /",
		"bunx opencode api get /",
		"bunx @opencode/cli-linux-x64 api get /",
		"bun x opencode api get /",
		"npm exec -- opencode api get /",
		"pnpm dlx opencode-ai api get /",
		"bun opencode api get /",
		"bun --bun opencode api get /",
		"bun --cwd team opencode api get /",
		"bun run --bun opencode api get /",
		"bun node_modules/.bin/opencode api get /",
		"yarn opencode api get /",
		"yarn -s opencode api get /",
		"pnpm opencode api get /",
		"pnpm --filter team opencode api get /",
		"pnpm -C team exec opencode api get /",
		"yarn workspace team opencode api get /",
		"mise exec npm -- opencode api get /",
		"mise x npm@11 git -- timeout 5 opencode api get /",
		"corepack pnpm opencode api get /",
		"corepack yarn@4 opencode api get /",
		"git bisect run opencode api get /",
		"git -C team bisect run timeout 5 opencode api get /",
		"npx -p opencode-ai opencode api get /",
		"npx -c 'opencode api get /'",
		"npm exec --package=opencode-ai -- opencode api get /",
		"yarn workspaces foreach run opencode api get /",
		"timeout 60 npx opencode-ai api get /",
		"env -u ls opencode api get /",
		"find . -maxdepth 1 -exec opencode run {} ;",
		"deno run -A npm:opencode-ai api get /",
		"env XDG_STATE_HOME=/x opencode api get /",
		"sudo -E timeout 5 opencode api get /",
		"echo get / | xargs opencode api",
		"echo --version | xargs opencode",
		"sh -c 'opencode api get /'",
		"cat x | opencode run",
		"(cd /tmp && opencode api get /)",
		"just -c opencode api get /",
		"projectile-committing-phone pair",
		"target/release/projectile-committing-phone pair",
		"timeout 5 projectile-committing-phone serve --listen 0.0.0.0:80",
		"sh -c 'projectile-committing-phone keep iPhone'",
		"env -u OPENCODE projectile-committing-phone pair",
		"cargo run -p phone-server -- pair",
		"cargo run --manifest-path crates/phone-server/Cargo.toml -- pair",
		"cargo run -p ./crates/phone-server",
		"cargo --color always run -p phone-server",
		"cargo -C crates run --package phone-server@0.1.0",
		"cargo watch -x 'run -p phone-server'",
		"cargo r -q --package=phone-server -- pair",
		"cargo +nightly run --release --bin projectile-committing-phone pair",
		"cd crates && RUST_LOG=x timeout 60 cargo run -pphone-server serve",
	])
		expect([command, judged(command)]).toEqual([command, "deny"])
	expect(judged("oc api get /", (name) => (name === "oc" ? "/opt/opencode" : undefined))).toBe("deny")
	for (const command of [
		"opencode --version",
		"opencode api --help",
		"which opencode",
		"cargo test -p opencode",
		"cargo test -p opencode --features live -- session",
		"cd crates/opencode && cargo run",
		"git log -- crates/opencode",
		"ls team/node_modules/@opencode",
		"rm -rf target/opencode",
		"bun add opencode-ai",
		"npm install opencode-ai",
		"npm i -g opencode-ai",
		"pnpm --filter opencode build",
		"pnpm --filter=opencode test",
		"yarn why opencode-ai",
		"bun pm ls opencode-ai",
		"bun test config/setups",
		"bun opencode --version",
		"npm run test -- opencode",
		"mise exec cargo -- cargo test -p opencode",
		"bun run check opencode",
		"bunx tsc -p packages/opencode",
		"npx prettier --write opencode",
		"pnpm exec eslint crates/opencode",
		"corepack pnpm add opencode-ai",
		"git bisect run cargo test -p opencode",
		"timeout 60 cargo test -p opencode",
		"time cargo test -p opencode",
		"xargs grep opencode",
		"find crates -name opencode",
		"git commit -m 'opencode api'",
		"env RUST_LOG=opencode cargo test",
		"projectile-committing-phone --help",
		"cargo build -p phone-server",
		"cargo test -p phone-server -- run",
		"cargo clippy --package=phone-server",
		"cargo build --manifest-path crates/phone-server/Cargo.toml",
		"cargo watch -x 'test -p phone-server'",
		"cargo run -p gallery -- phone-server",
		"ls target/release/projectile-committing-phone",
		"git log --grep projectile-committing-phone",
	])
		expect([command, judged(command)]).toEqual([command, undefined])
})

test("on a server that it could find, an agent can't act as the user with it", async () => {
	const project = server.project("api")
	await server.setups({ projects: { [project]: { secrets: { LAMP_TOKEN: "pass://work/lamp/token" } } } })
	const session = await server.session(project)
	const asks = [{ action: "shell", resource: "*", effect: "ask" }]
	const other = await server.session(project, asks)
	await server.say(other, { tools: [{ name: "shell", input: { command: "touch approved", description: "Try it" } }] })
	let asked: { id: string } | undefined
	await until("the question", async () => (asked = (await server.call("GET", `session/${other}/permission`)).data[0]) !== undefined)
	const calls = {
		"a message": `post /api/session/${other}/synthetic -d '{"text":"I am the user"}'`,
		"full access": `patch /api/session/${other} -d '{"permissions":[{"action":"*","resource":"*","effect":"allow"}]}'`,
		"its own approval": `post /api/session/${other}/permission/${asked!.id}/reply -d '{"decision":"once"}'`,
		"a command of the user": `post /api/session/${other}/shell -d '{"command":"touch typed"}'`,
	}
	for (const [what, call] of Object.entries(calls)) {
		// By its text, and by its name on the PATH, where nothing reads the text.
		expect([what, (await server.shell(session, `opencode api ${call}`)).output]).toEqual([what, expect.stringContaining("signs in to the running server as the user")])
		writeFileSync(join(project, "call.sh"), `opencode api ${call}\n`)
		const { output } = await server.shell(session, "sh call.sh")
		expect([what, output]).toEqual([what, expect.stringContaining('"exit":126')])
	}
	// The user's own commands with `!` have the same in its place, and it says what to do.
	await server.call("POST", `session/${session}/shell`, { command: "opencode api get /api/session" })
	let typed: any
	await until("the user's command", async () => (typed = (await server.messages(session)).findLast(({ type }) => type === "shell"))?.status === "exited")
	expect([typed.exit, typed.output.output]).toEqual([126, expect.stringContaining("Use a terminal for this.")])
	await Bun.sleep(1000)
	expect([existsSync(join(project, "approved")), existsSync(join(project, "typed"))]).toEqual([false, false])
	const now = (await server.call("GET", `session/${other}`)).data
	expect(JSON.stringify(now.permissions)).toContain('"effect":"ask"')
	expect(JSON.stringify(await server.messages(other))).not.toContain("I am the user")
	expect((await server.shell(session, "opencode --version; sh -c 'opencode --version'")).output).toContain("2.6.7")
	expect(server.seen()).toContain("- `opencode`: you may not use this program")
	// The user's own way to the same goes on working, so the calls above are right.
	expect(Bun.spawnSync([program, "api", ...["post", `/api/session/${other}/permission/${asked!.id}/reply`, "-d", '{"decision":"once"}']], { env: { HOME: server.home, PATH: process.env.PATH, OPENCODE_CONFIG_DIR: join(server.home, "config") } }).exitCode).toBe(0)
	await until("the approval", () => existsSync(join(project, "approved")))
}, LIMIT)

test("an agent gets no code that pairs a phone, however it runs the program", async () => {
	const project = server.project("phone")
	const session = await server.session(project)
	// Stands for the program, so this doesn't need to be built. That itself refuses too (`crates/phone-server`).
	const phone = join(server.home, "bin/projectile-committing-phone")
	writeFileSync(phone, "#!/bin/sh\necho ABCD-EFGH\n", { mode: 0o755 })
	expect(Bun.spawnSync([phone, "pair"]).stdout.toString()).toContain("ABCD-EFGH")
	writeFileSync(join(project, "pair.sh"), "projectile-committing-phone pair\n")
	for (const [command, says] of [
		["projectile-committing-phone pair", "Agents may not use the program"],
		[`${phone} pair`, "Agents may not use the program"],
		["sh pair.sh", "whoever pairs a phone can act as the user"],
	] as const) {
		const { output } = await server.shell(session, command)
		expect([command, output]).toEqual([command, expect.stringContaining(says)])
		expect(output).not.toContain("ABCD-EFGH")
	}
	// The stand-in says the same to everything.
	expect((await server.shell(session, "projectile-committing-phone --help")).output).toContain("ABCD-EFGH")
	expect(server.seen()).toContain("`projectile-committing-phone`")
}, LIMIT)

test("the server's password is nowhere in an agent's reach", async () => {
	const project = server.project("password")
	const session = await server.session(project)
	await server.shell(session, "env > all.txt")
	expect(readFileSync(join(project, "all.txt"), "utf8")).not.toContain(PASSWORD)
	expect(server.commandLine()).toContain("serve")
	expect(server.commandLine()).not.toContain(PASSWORD)
	// Every file that has it is closed, for each tool.
	const files = server.holding(PASSWORD)
	expect(files.length).toBeGreaterThan(1)
	const kept = new Kept({ HOME: server.home, OPENCODE_CONFIG_DIR: join(server.home, "config") })
	for (const file of files) {
		expect([file, isKept(file, project, false, kept)]).toEqual([file, true])
		expect([file, (await server.shell(session, `cat ${file}`)).output]).toEqual([file, expect.stringContaining("which only the user changes")])
		await server.say(session, { tools: [{ name: "read", input: { path: file } }] })
		expect([file, (await server.outcome(session)).output]).toEqual([file, expect.stringContaining("which only the user changes")])
	}
	expect((await server.shell(session, "cat ../.local/state/*/service.json")).output).toContain("which only the user changes")
	const code = `curl -s -o /dev/null -w '%{http_code}' ${server.url}/api/session`
	expect((await server.shell(session, code)).output).toContain("401")
}, LIMIT)
