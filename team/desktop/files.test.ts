import { afterAll, expect, test } from "bun:test"
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { own as agentsOwn } from "../config/setups/secrets.ts"
import { Shells } from "../config/setups/shells.ts"
import { refusing } from "../config/setups/shims.ts"
import { launcher, menuEntry } from "./files.ts"

// A folder name that a shell would take apart.
const app = join(mkdtempSync(join(tmpdir(), "projectile-committing-app-")), `it's "here" $HOME`)
afterAll(() => rmSync(join(app, ".."), { recursive: true, force: true }))

test("the program starts the installed team with the installed window, and passes its arguments on", async () => {
	for (const folder of ["bin", "team"]) mkdirSync(join(app, folder), { recursive: true })
	writeFileSync(join(app, "bin/projectile-committing"), "#!/bin/sh\n")
	chmodSync(join(app, "bin/projectile-committing"), 0o755)
	writeFileSync(join(app, "team/start.ts"), `console.log(JSON.stringify([Bun.which("projectile-committing"), ...process.argv.slice(2)]))`)
	const program = join(app, "projectile-committing")
	writeFileSync(program, launcher(app, process.execPath))
	chmodSync(program, 0o755)
	// Where somebody else's settings for Bun are, such as in a project, they count for nothing.
	const project = join(app, "project")
	mkdirSync(project)
	writeFileSync(join(project, "bunfig.toml"), 'preload = ["./first.ts"]\n')
	writeFileSync(join(project, "first.ts"), 'console.log("foreign")')
	const started = Bun.spawn([program, "--new"], { stdout: "pipe", cwd: project })
	expect(JSON.parse(await new Response(started.stdout).text())).toEqual([join(app, "bin/projectile-committing"), "--desktop", "--new"])
})

test("a program that is only in the user's own folder is found, but takes the place of none", async () => {
	const home = join(app, "home")
	for (const folder of ["other", "home/.local/bin"]) mkdirSync(join(app, folder), { recursive: true })
	for (const file of ["home/.local/bin/mine", "home/.local/bin/both", "other/both"]) {
		writeFileSync(join(app, file), "#!/bin/sh\n")
		chmodSync(join(app, file), 0o755)
	}
	mkdirSync(join(app, "team"), { recursive: true })
	writeFileSync(join(app, "team/start.ts"), `console.log(JSON.stringify(["mine", "both"].map((name) => Bun.which(name))))`)
	const program = join(app, "projectile-committing")
	writeFileSync(program, launcher(app, process.execPath))
	chmodSync(program, 0o755)
	const started = Bun.spawn([program], { stdout: "pipe", env: { HOME: home, PATH: `${join(app, "other")}:${process.env.PATH}` } })
	expect(JSON.parse(await new Response(started.stdout).text())).toEqual([join(home, ".local/bin/mine"), join(app, "other/both")])
})

test("agents still get the stand-in for Proton Pass' program once the user has that in their own folder", async () => {
	const home = join(app, "installs")
	const own = join(home, ".local/bin")
	mkdirSync(own, { recursive: true })
	mkdirSync(join(app, "team"), { recursive: true })
	writeFileSync(join(app, "team/start.ts"), "console.log(process.env.PATH)")
	const program = join(app, "projectile-committing")
	writeFileSync(program, launcher(app, process.execPath))
	chmodSync(program, 0o755)
	const started = Bun.spawn([program], { stdout: "pipe", env: { HOME: home, PATH: "/nowhere" } })
	/** Where the app that runs looks for programs. */
	const path = (await new Response(started.stdout).text()).trim()
	const shells = new Shells()
	/** What an agent's command does with it, as the plugin puts its folder in front of each. */
	const agents = () => Bun.spawnSync(["/bin/sh", "-c", "pass-cli whose"], { env: { PATH: `${refusing(shells, [], path)}:${path}` } })
	try {
		expect(agents().exitCode).toBe(127)
		writeFileSync(join(own, "pass-cli"), '#!/bin/sh\necho "$1 $PROTON_PASS_SESSION_DIR"\n')
		chmodSync(join(own, "pass-cli"), 0o755)
		// The app finds the user's own, and the app wasn't started again.
		expect(Bun.which("pass-cli", { PATH: path })).toBe(join(own, "pass-cli"))
		const said = agents().stdout.toString()
		expect(said).toBe(`whose ${agentsOwn().PROTON_PASS_SESSION_DIR}\n`)
		expect(said).toContain("projectile-committing")
	} finally {
		shells.clear()
	}
})

test("a missing Bun is said in a window", async () => {
	writeFileSync(join(app, "bin/projectile-committing"), `#!/bin/sh\necho "$1: $2"\n`)
	const program = join(app, "projectile-committing")
	writeFileSync(program, launcher(app, "/gone/it's bun"))
	const started = Bun.spawn([program], { stdout: "pipe" })
	const said = await new Response(started.stdout).text()
	expect(said).toStartWith("--problem: Bun isn't at /gone/it's bun anymore.")
	// The folder that it was installed from may be gone.
	expect(said).toContain("https://github.com/witoldwozniak/projectile-committing")
	expect(said).toContain("`bun install` and `bun run install-app` in its `team` folder")
})

test("the menu entry quotes the program as its format wants", () => {
	const entry = menuEntry("some.id", "/home/w/a \"b\" $c 100%/run")
	expect(entry).toContain('\nExec="/home/w/a \\\\"b\\\\" \\\\$c 100%%/run"\n')
	expect(entry).toContain('100%%/run" --new\n')
	expect(entry).toContain('100%%/run" stop\n')
})

test("the window finds its icon by the name that it gives itself", async () => {
	const main = await Bun.file(join(import.meta.dir, "../../crates/app/src/main.rs")).text()
	const id = main.match(/APP_ID: &str = "([^"]+)"/)?.[1]
	expect(id).toBeDefined()
	expect(await Bun.file(join(import.meta.dir, "../install.ts")).text()).toContain(`ID = "${id}"`)
})
