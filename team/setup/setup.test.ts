// The rows of the page "Set up", on computers that don't exist, and the program that the window talks with on this one.

import { afterEach, beforeEach, expect, test } from "bun:test"
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { BLOOD, computer } from "../needs.ts"
import { author } from "./git.ts"
import { passCli } from "./pass.ts"
import { DNF, PKEXEC } from "./programs.ts"
import { carryOut, lacks, look, ROWS, type At, type Row } from "./rows.ts"
import { here } from "./run.ts"

const FEDORA = 'NAME="Fedora Linux"\nID=fedora\nVERSION_ID=44\n'
const USES = ["git", "gh", "notify-send", "setpriv"]

/** A computer with these programs. `installs`: how `pkexec` ends, and which programs are there after that. Git is the real one,
 * with `settings` as those of the user. */
function having(programs: string[], { release = FEDORA, files = [PKEXEC, DNF], installs = { code: 0, adds: USES, errors: "" }, settings = "" } = {}) {
	if (settings) writeFileSync(join(home, ".gitconfig"), settings)
	const ran: string[][] = []
	const has = new Set(programs)
	const at: At = {
		home: join(home, "data"),
		computer: { ...computer, which: (program) => (has.has(program) ? `/usr/bin/${program}` : null), exists: (path) => files.includes(path) },
		real: here.real,
		write: here.write,
		setups: here.setups,
		fetch: () => Promise.reject(new Error("nothing is asked here")),
		read: (path) => (path === "/etc/os-release" ? release : here.read(path)),
		async run(command, say) {
			ran.push(command)
			if (command[0] === PKEXEC) {
				say?.("Installing")
				for (const program of installs.adds) has.add(program)
				return { code: installs.code, out: "", errors: installs.errors }
			}
			const { exitCode, stdout, stderr } = Bun.spawnSync(command, { env: { PATH: process.env.PATH, HOME: home, GIT_CONFIG_NOSYSTEM: "1" } })
			return { code: exitCode, out: stdout.toString(), errors: stderr.toString() }
		},
	}
	return { at, ran, has }
}
const ADA = "[user]\n\tname = Ada\n\temail = ada@example.com\n"
const settings = () => (existsSync(join(home, ".gitconfig")) ? readFileSync(join(home, ".gitconfig"), "utf8") : "")
const rowOf = async (at: At, id: string, rows = ROWS) => (await look(at, rows)).find((row) => row.id === id)!
/** Clicks the button, with what stands beside it now. */
const click = async (at: At, id: string, given: Record<string, string> = {}, say: (line: string) => void = nothing, rows = ROWS) =>
	carryOut(at, { id, given, shown: (await rowOf(at, id, rows))?.shows }, say, rows)
const nothing = () => {}

test("nothing is asked for where everything is there", async () => {
	const { at } = having([...USES, "pw-play", "pw-cat"], { settings: ADA })
	// The accounts have tests of their own (accounts.test.ts).
	const states = (await look(at)).filter(({ id }) => ["programs", "git", "sound"].includes(id)).map(({ state }) => state)
	expect(states).toEqual(["there", "there", "there"])
	expect(await lacks(at)).toBe(false)
	expect((await rowOf(at, "git")).says).toBe("Ada <ada@example.com>")
})

test("only what the team can't do without keeps it from starting", async () => {
	expect(await lacks(having(USES).at)).toBe(true)
	expect(await lacks(having(USES, { settings: ADA }).at)).toBe(false)
	for (const program of USES) expect(await lacks(having(USES.filter((each) => each !== program)).at)).toBe(true)
})

test("Fedora installs exactly what is missing, and the command is seen before", async () => {
	const { at, ran } = having(["git", "setpriv"])
	const { says, shows, button } = await rowOf(at, "programs")
	expect([says, button]).toEqual(["Missing: GitHub's `gh`, `notify-send`.", "Install"])
	expect(shows).toContain("dnf install -y gh libnotify.")
	const wrote: string[] = []
	expect(await click(at, "programs", {}, (line) => wrote.push(line))).toBeUndefined()
	expect(ran.filter(([program]) => program === PKEXEC)).toEqual([["/usr/bin/pkexec", "--disable-internal-agent", "/usr/bin/dnf", "install", "-y", "gh", "libnotify"]])
	expect(wrote).toEqual(["Installing"])
	expect((await rowOf(at, "programs")).state).toBe("there")
})

test("what the window sends changes nothing about what is installed", async () => {
	const { at, ran } = having(["git", "setpriv", "notify-send"])
	await click(at, "programs", { packages: "evil", program: "evil", "0": "--nogpgcheck" })
	expect(ran.at(-1)).toEqual([PKEXEC, "--disable-internal-agent", DNF, "install", "-y", "gh"])
	for (const id of ["evil", "../programs", "__proto__", ""]) expect(await click(at, id)).toContain("Nothing is known")
	// A second click after it is there asks for no password.
	expect(await click(at, "programs")).toBeUndefined()
	expect(ran.filter(([program]) => program === PKEXEC).length).toBe(1)
})

test("nothing is installed that didn't stand beside the button", async () => {
	const { at, ran, has } = having(["git", "setpriv", "notify-send"])
	const { shows: shown } = await rowOf(at, "programs")
	has.delete("setpriv")
	expect(await carryOut(at, { id: "programs", given: {}, shown }, nothing)).toContain("Something else is missing by now")
	expect(await carryOut(at, { id: "programs", given: {} }, nothing)).toContain("Something else is missing by now")
	expect(ran.filter(([program]) => program === PKEXEC)).toEqual([])
	// All of it came by a terminal meanwhile.
	for (const program of USES) has.add(program)
	expect(await carryOut(at, { id: "programs", given: {}, shown }, nothing)).toBeUndefined()
	expect(ran.filter(([program]) => program === PKEXEC)).toEqual([])
})

test("a refusal and a failure are said in plain words", async () => {
	const fails = (code: number, errors = "", adds: string[] = []) => click(having([], { installs: { code, errors, adds } }).at, "programs")
	expect(await fails(126)).toContain("the password wasn't given")
	expect(await fails(127, "Error executing command as another user: No authentication agent found.")).toMatch(/couldn't ask for your password.*No authentication agent found/)
	// As Fedora says it after a wrong password.
	expect(await fails(127, "Error executing command as another user: Not authorized")).toMatch(/^Nothing was installed\. The password may have been wrong/)
	expect(await fails(1, "Curl error (6): Could not resolve host: mirrors.fedoraproject.org")).toContain("A download failed")
	expect(await fails(1, "No match for argument: gh")).toContain("couldn't install them")
	expect(await fails(0, "", ["git", "gh", "setpriv"])).toContain("`notify-send` still can't be found")
})

test("where no button can do it, there is the command", async () => {
	const uses = async (given: Parameters<typeof having>[1]) => rowOf(having(["git", "setpriv"], given).at, "programs")
	const debian = await uses({ release: 'ID=linuxmint\nID_LIKE="ubuntu debian"\n' })
	expect([debian.copy, debian.button]).toEqual(["sudo apt install gh libnotify-bin", undefined])
	const kinoite = await uses({ files: [PKEXEC, DNF, "/run/ostree-booted"] })
	expect([kinoite.copy, kinoite.button]).toEqual(["sudo rpm-ostree install gh libnotify", undefined])
	expect(kinoite.says).toContain("Restart the computer")
	expect((await uses({ files: [DNF] })).copy).toBe("sudo dnf install gh libnotify")
	for (const release of ["ID=arch\n", 'ID="rhel"\nID_LIKE="fedora"\n', ""]) {
		const other = await uses({ release })
		expect([other.copy, other.button]).toEqual([undefined, undefined])
		expect(other.says).toContain("gh, libnotify")
	}
})

test("Git's name and address are saved, and what can't be one isn't", async () => {
	const { at } = having(USES)
	expect((await rowOf(at, "git")).says).toBe("Git doesn't know your name and email address yet.")
	for (const given of [{}, { name: " ", email: "a@b" }, { name: "Ada <x>", email: "a@b" }, { name: "--unset", email: "a@b" }, { name: "Ada\nB", email: "a@b" }, { name: "Ada\rB", email: "a@b" }, { name: "Ada", email: "ada" }, { name: "Ada", email: "-a@b" }])
		expect(await click(at, "git", given as Record<string, string>)).toStartWith("Write ")
	// Git leaves nothing of it in a commit.
	expect(await click(at, "git", { name: '"\'"', email: "a@b" })).toContain("disallowed characters")
	expect(existsSync(at.home)).toBe(false)
	const name = `Ada "Żółw" \\ $(x); #1`
	expect(await click(at, "git", { name: ` ${name} `, email: " ada@example.com " })).toBeUndefined()
	expect((await rowOf(at, "git")).fields!.map(({ value }) => value)).toEqual([name, "ada@example.com"])
	expect(settings()).toBe("")
	expect(await rowOf(having([]).at, "git")).toMatchObject({ state: "unknown", says: "Git has to be installed first." })
})

test("a name from a file that Git's settings include is known", async () => {
	writeFileSync(join(home, "mine"), ADA)
	const { at } = having(USES, { settings: `[include]\n\tpath = ${join(home, "mine")}\n` })
	expect(await rowOf(at, "git")).toMatchObject({ state: "there", says: "Ada <ada@example.com>" })
})

test("saving a name never changes who the user's own commits are by", async () => {
	const work = join(home, "work")
	mkdirSync(work)
	const before = `[includeIf "gitdir:${work}/"]\n\tpath = ${join(home, "employer")}\n`
	writeFileSync(join(home, "employer"), "[user]\n\tname = W\n\temail = w@work.example\n")
	const { at } = having(USES, { settings: before })
	Bun.spawnSync(["git", "init", "-q", work])
	const who = async () => (await at.run(["git", "-C", work, "var", "GIT_AUTHOR_IDENT"])).out.split(">")[0]
	expect(await who()).toBe("W <w@work.example")
	expect(await click(at, "git", { name: "Ada", email: "ada@example.com" })).toBeUndefined()
	expect([await who(), settings()]).toEqual(["W <w@work.example", before])
	expect(await author(at)).toEqual({ name: "Ada", email: "ada@example.com" })
	// What was saved for the team counts before what Git learns later.
	writeFileSync(join(home, ".gitconfig"), ADA.replace("Ada", "Ben"))
	expect((await author(at)).name).toBe("Ada")
})

test("a row that can't be checked says why, hides no other and blocks nothing", async () => {
	const row = (id: string, check: Row["check"]): Row => ({ id, group: "start", title: id, why: "", check })
	const rows = [row("broken", () => Promise.reject(new Error("no reason"))), row("fine", async () => ({ state: "there" }))]
	const { at } = having([])
	expect((await look(at, rows)).map(({ state, says }) => [state, says])).toEqual([["unknown", "no reason"], ["there", undefined]])
	expect(await lacks(at, rows)).toBe(false)
})

test("each row has a name of its own", () => {
	expect(new Set(ROWS.map(({ id }) => id)).size).toBe(ROWS.length)
})

// Proton Pass

test("Proton Pass' program is downloaded, and only the right one is put in place", async () => {
	const program = "#!/bin/sh\necho pass\n"
	const given = { body: program, status: 200 }
	const server = Bun.serve({ port: 0, fetch: () => new Response(given.body, { status: given.status }) })
	try {
		// Without the stand-in that the other tests have in `bin`.
		const own = join(home, "own")
		const folder = join(own, ".local/bin")
		const at: At = { ...having([]).at, fetch, computer: { ...computer, home: own, exists: (path) => path.startsWith(own) && existsSync(path), which: (name) => Bun.which(name, { PATH: folder }) } }
		const row = passCli({ version: "1", url: `http://127.0.0.1:${server.port}/pass-cli`, sha256: new Bun.CryptoHasher("sha256").update(program).digest("hex") })
		const does = () => click(at, "pass-cli", {}, nothing, [row])
		expect((await look(at, [row]))[0]!.state).toBe("missing")
		// The team starts without it.
		expect(await lacks(at, [row])).toBe(false)
		given.status = 503
		expect(await does()).toContain("failed: it answered 503. Nothing was installed")
		given.status = 200
		given.body = "something else"
		expect(await does()).toContain("isn't the program that this app knows")
		expect(existsSync(folder)).toBe(false)
		given.body = program
		expect(await does()).toBeUndefined()
		expect(readdirSync(folder)).toEqual(["pass-cli"])
		expect(Bun.spawnSync([join(folder, "pass-cli")]).stdout.toString()).toBe("pass\n")
		expect((await look(at, [row]))[0]!.state).toBe("there")
		// One that is there already is never replaced, also not when it isn't found where programs are looked for.
		writeFileSync(join(folder, "pass-cli"), "the user's own")
		const unseen: At = { ...at, computer: { ...at.computer, which: () => null } }
		expect((await look(unseen, [row]))[0]).toMatchObject({ state: "missing", says: expect.stringContaining(join(folder, "pass-cli")) })
		expect((await look(unseen, [row]))[0]!.button).toBeUndefined()
		expect(await click(unseen, "pass-cli", {}, nothing, [row])).toContain("is there already")
		// It came during the download, or is a link that leads nowhere at the moment.
		const blind: At = { ...unseen, computer: { ...unseen.computer, exists: () => false } }
		expect(await click(blind, "pass-cli", {}, nothing, [row])).toContain("is there already")
		expect([readFileSync(join(folder, "pass-cli"), "utf8"), readdirSync(folder)]).toEqual(["the user's own", ["pass-cli"]])
		for (const place of ["/usr/local/bin", "/snap/bin", "/nix/var/nix/profiles/default/bin", join(own, ".nix-profile/bin")]) {
			const elsewhere: At = { ...unseen, computer: { ...unseen.computer, exists: (path) => path === join(place, "pass-cli") } }
			expect(await click(elsewhere, "pass-cli", {}, nothing, [row])).toContain(`${place}/pass-cli is there already`)
		}
		// It is there, so nothing is fetched again.
		given.status = 500
		expect(await does()).toBeUndefined()
	} finally {
		server.stop(true)
	}
	expect(await click({ ...having([]).at, computer: { ...computer, home: join(home, "other"), exists: () => false, which: () => null } }, "pass-cli", {}, nothing, [passCli({ version: "1", url: `http://127.0.0.1:${server.port}/pass-cli`, sha256: "" })])).toContain("Nothing was installed")
})

// The program

let home: string
beforeEach(() => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-setup-"))
	mkdirSync(join(home, "bin"))
	// Not the real Claude Code, which takes long to answer.
	for (const program of ["gh", "notify-send", "claude"]) {
		writeFileSync(join(home, "bin", program), "#!/bin/sh\n")
		chmodSync(join(home, "bin", program), 0o755)
	}
})
afterEach(() => rmSync(home, { recursive: true, force: true }))

/** Asks it all of this at once, and returns what it tells until its input ends. */
async function told(...asks: object[]) {
	const { child, lines } = await asked(asks)
	expect(await child.exited).toBe(0)
	return lines.map((line) => JSON.parse(line))
}

async function asked(asks: object[], ...more: string[]) {
	const child = Bun.spawn([process.execPath, join(import.meta.dir, "run.ts")], {
		env: { PATH: `${join(home, "bin")}:${process.env.PATH}`, HOME: home },
		stdio: [new Blob([...asks.map((ask) => `${JSON.stringify(ask)}\n`), ...more]), "pipe", "pipe"],
	})
	const [out, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
	return { child, lines: out.trim().split("\n"), errors }
}

test("a line that can't be read is never repeated", async () => {
	const { child, lines, errors } = await asked([], '{"ask":"do","given":{"token":my-secret}}\n')
	expect(await child.exited).not.toBe(0)
	expect(errors).toContain("can't be read")
	expect(lines.join() + errors).not.toContain("my-secret")
})

test("what a step starts goes on to its end, whoever is gone meanwhile", async () => {
	const step = `
		import { here } from ${JSON.stringify(join(import.meta.dir, "run.ts"))}
		const { code, errors } = await here.run(["sh", "-c", 'echo began; until [ -e "$HOME/go" ]; do sleep 0.02; done; i=0; while [ $i -lt 20000 ]; do echo "Installing: lamp $i"; i=$((i+1)); done; echo last >&2; touch "$HOME/through"; exit 3'], (line) => { if (/began|last|lamp 19999$/.test(line)) console.log(line) }, { whole: true })
		console.log(code, errors.endsWith("last\\n"))`
	writeFileSync(join(home, "step.ts"), step)
	const start = () => Bun.spawn([process.execPath, join(home, "step.ts")], { env: { PATH: process.env.PATH, HOME: home }, stdout: "pipe", detached: true })
	const whole = start()
	writeFileSync(join(home, "go"), "")
	expect(await new Response(whole.stdout).text()).toBe("began\nInstalling: lamp 19999\nlast\n3 true\n")
	// Now all of the app is killed in the middle, and what a terminal would end with it.
	for (const file of ["go", "through"]) renameSync(join(home, file), join(home, `${file}-before`))
	const killed = start()
	const reader = killed.stdout.getReader()
	await reader.read()
	process.kill(-killed.pid, "SIGKILL")
	await killed.exited
	writeFileSync(join(home, "go"), "")
	for (const end = Date.now() + 10_000; !existsSync(join(home, "through")) && Date.now() < end; ) await Bun.sleep(20)
	expect(existsSync(join(home, "through"))).toBe(true)
}, 30_000)

test("the program goes on when nobody reads what it says, however much that is", async () => {
	const lines = join(home, "lines")
	const ask = JSON.stringify({ ask: "do", id: "git", given: { name: "Ada", email: "ada@example.com" }, shown: "It is saved for the team alone. Git's own settings stay as they are." })
	writeFileSync(lines, `${'{"ask":"check"}\n'.repeat(20)}${ask}\n`)
	const child = Bun.spawn(["sh", "-c", `{ "$0" "$1" < "$2"; echo $? > "$2-ended"; } | head -c 1 > /dev/null`, process.execPath, join(import.meta.dir, "run.ts"), lines], {
		env: { PATH: `${join(home, "bin")}:${process.env.PATH}`, HOME: home },
	})
	await child.exited
	expect(readFileSync(join(home, ".local/share/projectile-committing/author"), "utf8")).toContain("email = ada@example.com")
	// Nothing went wrong for it either.
	expect(readFileSync(`${lines}-ended`, "utf8")).toBe("0\n")
}, 30_000)

test("a step goes on to its end when the window is gone", async () => {
	// Git is slow here, and by the time it saves the address nobody reads any more.
	writeFileSync(join(home, "bin/git"), `#!/bin/sh\nsleep 0.2\nexec ${Bun.which("git")} "$@"\n`)
	chmodSync(join(home, "bin/git"), 0o755)
	const script = `echo '{"ask":"check"}'; echo '{"ask":"do","id":"git","given":{"name":"Ada","email":"ada@example.com"},"shown":"It is saved for the team alone. Git\'\\\'\'s own settings stay as they are."}'`
	const child = Bun.spawn(["sh", "-c", `{ ${script}; } | "$0" "$1" | head -c 1 > /dev/null; exit 0`, process.execPath, join(import.meta.dir, "run.ts")], {
		env: { PATH: `${join(home, "bin")}:${process.env.PATH}`, HOME: home },
	})
	await child.exited
	expect(readFileSync(join(home, ".local/share/projectile-committing/author"), "utf8")).toContain("email = ada@example.com")
})

test("it answers each line in order and ends with its input", async () => {
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../../format/setup.json"), "utf8"))
	expect(example.asks.do).toMatchObject({ ask: "do", id: "git", given: { name: "Ada", email: "ada@example.com" } })
	const [first, second, ended, refused, problem] = await told(example.asks.check, example.asks.do, { ...example.asks.do, given: {} })
	const git = (tell: { rows: { id: string }[] }) => tell.rows.find(({ id }) => id === "git")
	expect(git(first)).toEqual(example.tells.rows.rows.find(({ id }: { id: string }) => id === "git"))
	expect(git(second)).toMatchObject({ state: "there", says: "Ada <ada@example.com>" })
	expect(ended).toEqual({ tell: "ended", id: "git" })
	expect(git(refused)).toEqual(git(second))
	expect(problem).toEqual(example.tells.ended)
	expect([readFileSync(join(home, ".local/share/projectile-committing/author"), "utf8"), settings()]).toEqual([expect.stringContaining("name = Ada"), ""])
})

test("what builds updates comes as packages, and keeps nobody from starting", async () => {
	const { at, ran } = having([...USES, "cc"], { settings: ADA, installs: { code: 0, adds: ["clang", "ld.lld"], errors: "" } })
	at.computer.version = () => "clang version 22.1.0"
	expect(await lacks(at)).toBe(false)
	expect((await rowOf(at, "compilers")).says).toBe("Missing: Clang 16 or newer, the linker `lld`.")
	expect(await click(at, "compilers")).toBeUndefined()
	expect(ran.filter(([program]) => program === PKEXEC)).toEqual([[PKEXEC, "--disable-internal-agent", DNF, "install", "-y", "clang", "lld"]])
	expect((await rowOf(at, "compilers")).state).toBe("there")
	at.computer.version = () => "clang version 14.0.0"
	const old = await rowOf(at, "compilers")
	expect([old.state, old.button]).toEqual(["missing", undefined])
	expect(old.says).toContain("too old")
})

test("Rust comes with rustup beside another one, and is found where a terminal would find it", async () => {
	const { at, ran, has } = having([...USES, "cargo"], { settings: ADA, installs: { code: 0, adds: ["rustup-init"], errors: "" } })
	const cargo = join(at.computer.home, ".cargo/bin/cargo")
	let set = false
	const { exists } = at.computer
	at.computer.exists = (path) => (path === cargo ? set : !path.startsWith(join(at.computer.home, ".cargo")) && exists(path))
	at.computer.complains = (program) => (program === cargo ? "toolchain isn't installed" : "error: no such command")
	const { run } = at
	at.run = async (command, say, how) => {
		if (command[0] !== "rustup-init") return run(command, say, how)
		expect([has.has("rustup-init"), how?.env]).toEqual([true, { RUSTUP_INIT_SKIP_PATH_CHECK: "yes" }])
		set = true
		return { code: 0, out: "", errors: "" }
	}
	const { shows, says } = await rowOf(at, "rust")
	expect(says).toContain("The Rust at /usr/bin/cargo stays as it is")
	expect(shows).toContain("dnf install -y rustup.")
	expect(shows).toContain("rustup-init -y --no-modify-path")
	expect(await click(at, "rust")).toBeUndefined()
	expect(ran.filter(([program]) => program === PKEXEC).at(-1)?.at(-1)).toBe("rustup")
	expect((await rowOf(at, "rust")).state).toBe("there")
})

test("Blood comes from its own installer, and only from the one that is known", async () => {
	const { at } = having(USES, { settings: ADA })
	at.computer.home = home
	at.computer.exists = (path) => existsSync(path)
	at.fetch = async () => new Response("echo another")
	expect((await rowOf(at, "blood")).shows).toContain("raw.githubusercontent.com/anomalyco/blood")
	expect(await click(at, "blood")).toContain("isn't the installer that this app knows")
	expect(existsSync(join(home, `.blood/toolchains/v${BLOOD}/blood`))).toBe(false)
})
