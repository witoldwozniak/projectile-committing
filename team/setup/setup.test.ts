// The rows of the page "Set up", on computers that don't exist, and the program that the window talks with on this one.

import { afterEach, beforeEach, expect, test } from "bun:test"
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { computer } from "../needs.ts"
import { DNF, PKEXEC } from "./programs.ts"
import { carryOut, lacks, look, ROWS, type At, type Row } from "./rows.ts"

const FEDORA = 'NAME="Fedora Linux"\nID=fedora\nVERSION_ID=44\n'
const USES = ["git", "gh", "notify-send", "setpriv"]

/** A computer with these programs. `installs`: how `pkexec` ends, and which programs are there after that. */
function having(programs: string[], { release = FEDORA, files = [PKEXEC, DNF], installs = { code: 0, adds: USES, errors: "" }, git = {} as Record<string, string> } = {}) {
	const ran: string[][] = []
	const has = new Set(programs)
	const at: At = {
		computer: { ...computer, which: (program) => (has.has(program) ? `/usr/bin/${program}` : null), exists: (path) => files.includes(path) },
		read: (path) => (path === "/etc/os-release" ? release : undefined),
		async run(command, say) {
			ran.push(command)
			if (command[0] === PKEXEC) {
				say?.("Installing")
				for (const program of installs.adds) has.add(program)
				return { code: installs.code, out: "", errors: installs.errors }
			}
			const key = command[3]!
			if (key !== "--replace-all") return { code: key in git ? 0 : 1, out: `${git[key] ?? ""}\n`, errors: "" }
			git[command[4]!] = command[5]!
			return { code: 0, out: "", errors: "" }
		},
	}
	return { at, ran, git }
}
const rowOf = async (at: At, id: string) => (await look(at)).find((row) => row.id === id)!
const nothing = () => {}

test("nothing is asked for where everything is there", async () => {
	const { at } = having([...USES, "pw-play", "pw-cat"], { git: { "user.name": "Ada", "user.email": "ada@example.com" } })
	expect((await look(at)).map(({ state }) => state)).toEqual(["there", "there", "there"])
	expect(await lacks(at)).toBe(false)
	expect((await rowOf(at, "git")).says).toBe("Ada <ada@example.com>")
})

test("only what the team can't do without keeps it from starting", async () => {
	const git = { "user.name": "Ada", "user.email": "ada@example.com" }
	expect(await lacks(having(USES, { git }).at)).toBe(false)
	expect(await lacks(having(USES).at)).toBe(true)
	for (const program of USES) expect(await lacks(having(USES.filter((each) => each !== program), { git }).at)).toBe(true)
})

test("Fedora installs exactly what is missing, and the command is seen before", async () => {
	const { at, ran } = having(["git", "setpriv"])
	const { says, shows, button } = await rowOf(at, "programs")
	expect([says, button]).toEqual(["Missing: GitHub's `gh`, `notify-send`.", "Install"])
	expect(shows).toEndWith("dnf install gh libnotify")
	const wrote: string[] = []
	expect(await carryOut(at, "programs", {}, (line) => wrote.push(line))).toBeUndefined()
	expect(ran.filter(([program]) => program === PKEXEC)).toEqual([["/usr/bin/pkexec", "/usr/bin/dnf", "install", "-y", "gh", "libnotify"]])
	expect(wrote).toEqual(["Installing"])
	expect((await rowOf(at, "programs")).state).toBe("there")
})

test("what the window sends changes nothing about what is installed", async () => {
	const { at, ran } = having(["git", "setpriv", "notify-send"])
	await carryOut(at, "programs", { packages: "evil", program: "evil", "0": "--nogpgcheck" }, nothing)
	expect(ran.at(-1)).toEqual([PKEXEC, DNF, "install", "-y", "gh"])
	for (const id of ["evil", "../programs", "__proto__", ""]) expect(await carryOut(at, id, {}, nothing)).toContain("Nothing is known")
	// A second click after it is there asks for no password.
	const before = ran.length
	await carryOut(having([...USES]).at, "programs", {}, nothing)
	expect(ran.length).toBe(before)
})

test("a refusal and a failure are said in plain words", async () => {
	const fails = (code: number, errors = "", adds: string[] = []) => carryOut(having([], { installs: { code, errors, adds } }).at, "programs", {}, nothing)
	expect(await fails(126)).toContain("the password wasn't given")
	expect(await fails(127, "Error executing command as another user: No authentication agent found.")).toContain("No authentication agent found")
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
	for (const release of ["ID=arch\n", ""]) {
		const other = await uses({ release })
		expect([other.copy, other.button]).toEqual([undefined, undefined])
		expect(other.says).toContain("gh, libnotify")
	}
})

test("Git's name and address are saved, and what can't be one isn't", async () => {
	const { at, git } = having(USES)
	expect((await rowOf(at, "git")).says).toBe("Git doesn't know your name and email address yet.")
	for (const given of [{}, { name: " ", email: "a@b" }, { name: "Ada <x>", email: "a@b" }, { name: "--unset", email: "a@b" }, { name: "Ada\nB", email: "a@b" }, { name: "Ada", email: "ada" }, { name: "Ada", email: "-a@b" }])
		expect(await carryOut(at, "git", given as Record<string, string>, nothing)).toStartWith("Write ")
	expect(git).toEqual({})
	expect(await carryOut(at, "git", { name: " Ada Żółw ", email: " ada@example.com " }, nothing)).toBeUndefined()
	expect(git).toEqual({ "user.name": "Ada Żółw", "user.email": "ada@example.com" })
	expect((await rowOf(at, "git")).fields!.map(({ value }) => value)).toEqual(["Ada Żółw", "ada@example.com"])
	expect(await rowOf(having([]).at, "git")).toMatchObject({ state: "unknown", says: "Git has to be installed first." })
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

// The program

let home: string
beforeEach(() => {
	home = mkdtempSync(join(tmpdir(), "projectile-committing-setup-"))
	mkdirSync(join(home, "bin"))
	for (const program of ["gh", "notify-send"]) {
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

test("a step goes on to its end when the window is gone", async () => {
	// Git is slow here, and by the time it saves the address nobody reads any more.
	writeFileSync(join(home, "bin/git"), `#!/bin/sh\nsleep 0.2\nexec ${Bun.which("git")} "$@"\n`)
	chmodSync(join(home, "bin/git"), 0o755)
	const script = `echo '{"ask":"check"}'; echo '{"ask":"do","id":"git","given":{"name":"Ada","email":"ada@example.com"}}'`
	const child = Bun.spawn(["sh", "-c", `{ ${script}; } | "$0" "$1" | head -c 1 > /dev/null; exit 0`, process.execPath, join(import.meta.dir, "run.ts")], {
		env: { PATH: `${join(home, "bin")}:${process.env.PATH}`, HOME: home },
	})
	await child.exited
	expect(readFileSync(join(home, ".gitconfig"), "utf8")).toContain("email = ada@example.com")
})

test("it answers each line in order and ends with its input", async () => {
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../../format/setup.json"), "utf8"))
	expect(example.asks.do).toEqual({ ask: "do", id: "git", given: { name: "Ada", email: "ada@example.com" } })
	const [first, second, ended, refused, problem] = await told(example.asks.check, example.asks.do, { ...example.asks.do, given: {} })
	const git = (tell: { rows: { id: string }[] }) => tell.rows.find(({ id }) => id === "git")
	expect(git(first)).toEqual(example.tells.rows.rows.find(({ id }: { id: string }) => id === "git"))
	expect(git(second)).toMatchObject({ state: "there", says: "Ada <ada@example.com>" })
	expect(ended).toEqual({ tell: "ended", id: "git" })
	expect(git(refused)).toEqual(git(second))
	expect(problem).toEqual(example.tells.ended)
	expect(readFileSync(join(home, ".gitconfig"), "utf8")).toContain("name = Ada")
})
