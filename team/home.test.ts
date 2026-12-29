// The move from the old data folder, with conversations of a real OpenCode server in it.

import { Database } from "bun:sqlite"
import { afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test"
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, relative } from "node:path"
import { standIn, type StandIn } from "../dev/model.ts"
import { hold } from "./control.ts"
import { moveOldHome, narrow, ownTemporary } from "./home.ts"
import { testPort } from "./test-port.ts"

setDefaultTimeout(60_000)

let base: string
let old: string
let home: string
let model: StandIn
let server: { process: Bun.Subprocess; url: string } | undefined

beforeEach(() => {
	base = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-móve-")))
	old = join(base, "command-center-team")
	home = join(base, "projectile-committing")
	model = standIn({ rules: [{ turns: [{ text: "The lamp is lit.", pace: 0 }], again: true }], title: "Lamps" })
})
afterEach(async () => {
	await stop()
	await model.stop()
	rmSync(base, { recursive: true, force: true })
})

function git(cwd: string, ...args: string[]) {
	const done = Bun.spawnSync(["git", "-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", ...args], { cwd })
	if (done.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${done.stderr}`)
	return done.stdout.toString()
}

/** OpenCode as the team runs it, on the data in `folder`. */
async function serve(folder: string) {
	const port = await testPort()
	const settings = { baseURL: model.url, apiKey: "none" }
	const config = {
		model: "test/test",
		providers: { test: { package: "@opencode/ai/providers/openai-compatible", settings, models: { test: {} } } },
		plugins: [{ package: join(import.meta.dir, "config/canvas"), options: { panes: 6 } }],
	}
	const process_ = Bun.spawn([join(import.meta.dir, "node_modules/@opencode/cli-linux-x64/bin/opencode"), "serve", "--port", String(port)], {
		cwd: join(folder, "project"),
		env: {
			PATH: process.env.PATH,
			HOME: base,
			XDG_DATA_HOME: join(folder, "data"),
			XDG_STATE_HOME: join(folder, "state"),
			OPENCODE_CONFIG_CONTENT: JSON.stringify(config),
			OPENCODE_SERVER_PASSWORD: "test",
			OPENCODE_DISABLE_MODELS_FETCH: "1",
			OPENCODE_DISABLE_FREE_MODELS: "1",
		},
		stdout: "ignore",
		stderr: "ignore",
	})
	server = { process: process_, url: `http://127.0.0.1:${port}/api` }
	await until("the server", () => call("GET", "session").then(() => true, () => false))
}

async function stop() {
	server?.process.kill()
	await server?.process.exited
	server = undefined
}

async function call(method: string, path: string, body?: object): Promise<any> {
	const headers = { authorization: `Basic ${btoa("opencode:test")}`, "content-type": "application/json" }
	const answer = await fetch(`${server!.url}/${path}`, { method, headers, body: body && JSON.stringify(body) })
	if (!answer.ok) throw new Error(`${path}: ${answer.status} ${await answer.text()}`)
	return answer.status === 204 ? undefined : answer.json()
}

async function until(what: string, check: () => Promise<boolean>) {
	for (let tries = 0; !(await check()); tries++) {
		if (tries > 400) throw new Error(`Waited too long for ${what}`)
		await Bun.sleep(50)
	}
}

const canvas = (method: string, folder: string, input: object) =>
	call("POST", `rpc/command-center.canvas/${method}?${new URLSearchParams({ "location[directory]": folder })}`, { input })

/** Starts a conversation in `folder` with a file on its canvas. */
async function converse(folder: string) {
	const { id } = (await call("POST", "session", { location: { directory: folder } })).data
	await call("POST", `session/${id}/prompt`, { text: `Is the lamp in ${folder} lit?` })
	// The title comes from a call of its own to the model, and can arrive after the reply.
	await until("the reply and the title", async () => {
		const { time, title } = (await call("GET", `session/${id}`)).data
		return time.idle !== undefined && title !== undefined
	})
	await until("the canvas", () => canvas("show", folder, { session: id, item: { kind: "file", path: "guide.md" }, beside: false }).then(() => true, () => false))
	return id as string
}

/** Every file below `folder` with its content. The database, whose content is compared through OpenCode, is left out. */
function files(folder: string) {
	const all = readdirSync(folder, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile())
	const paths = all.map((entry) => join(entry.parentPath, entry.name)).filter((path) => !/opencode\.db|\/log\//.test(path))
	return new Map(paths.map((path) => [relative(folder, path), Bun.hash(readFileSync(path)).toString()]))
}

/** The old folder of a team that has worked: two conversations, one of them in a worktree. */
async function work() {
	const project = join(old, "project")
	mkdirSync(project, { recursive: true })
	writeFileSync(join(project, "guide.md"), "# Guide")
	git(project, "init", "-q")
	git(project, "add", ".")
	git(project, "commit", "-q", "-m", "Start")
	git(project, "worktree", "add", "-q", join(old, "trees/lamp"))
	writeFileSync(join(old, "gitconfig"), "[user]\n")
	mkdirSync(join(old, "app"))
	writeFileSync(join(old, "app/command-center"), "#!/bin/sh\n")
	await serve(old)
	const sessions = [await converse(project), await converse(join(old, "trees/lamp"))]
	const messages = await Promise.all(sessions.map((id) => call("GET", `session/${id}/message`)))
	await stop()
	return { sessions, messages }
}

async function expectAll({ sessions, messages }: Awaited<ReturnType<typeof work>>) {
	const folders = [join(home, "project"), join(home, "trees/lamp")]
	await serve(home)
	for (const [at, folder] of folders.entries()) {
		const id = sessions[at]!
		const listed = (await call("GET", `session?${new URLSearchParams({ directory: folder })}`)).data
		expect(listed.map((session: any) => [session.id, session.title, session.location.directory])).toEqual([[id, "Lamps", folder]])
		expect(await call("GET", `session/${id}/message`)).toEqual(messages[at])
		let shown: any
		await until("the canvas", () => canvas("read", folder, { session: id }).then((answer) => Boolean((shown = answer.output)), () => false))
		expect(shown.sides[0].tabs[0].item.path).toBe("guide.md")
	}
	// The window finds a project by this folder.
	expect((await call("GET", "project")).map((project: any) => project.canonical)).toEqual([folders[0]])
	// A conversation goes on where it was.
	await call("POST", `session/${sessions[0]}/prompt`, { text: "And now?" })
	await until("another reply", async () => (await call("GET", `session/${sessions[0]}/message`)).data.length > messages[0].data.length + 1)
	await stop()
}

test("nothing is lost: files, conversations, canvases and worktrees are there under the new name", async () => {
	const before = await work()
	const had = files(old)
	await moveOldHome(home, old)

	const has = files(home)
	expect(has.size).toBe(had.size)
	const changed = [...had].filter(([path, content]) => has.get(path) !== content).map(([path]) => path)
	// Git's two notes of where the worktree is.
	expect(changed.sort()).toEqual(["project/.git/worktrees/lamp/gitdir", "trees/lamp/.git"])
	// With `-z`, Git writes the ó in the path as it is.
	expect(git(join(home, "project"), "worktree", "list", "--porcelain", "-z").split("\0")).toContain(`worktree ${join(home, "trees/lamp")}`)
	expect(git(join(home, "trees/lamp"), "status", "--short")).toBe("")
	// Paths of the old folder still lead there.
	expect(lstatSync(old).isSymbolicLink()).toBe(true)
	expect(readFileSync(join(old, "project/guide.md"), "utf8")).toBe("# Guide")
	await expectAll(before)

	const again = files(home)
	await moveOldHome(home, old)
	expect(files(home)).toEqual(again)
})

test("a move that was cut off after the folder had moved goes on at the next start", async () => {
	const before = await work()
	writeFileSync(join(old, "moving"), old)
	renameSync(old, home)
	await moveOldHome(home, old)
	expect(existsSync(join(home, "moving"))).toBe(false)
	await expectAll(before)
})

test("a new computer has nothing to move", async () => {
	await moveOldHome(home, old)
	expect(readdirSync(base)).toEqual([])
})

test("a team that still runs keeps its folder", async () => {
	mkdirSync(old)
	const running = await hold(`command-center-${Bun.hash(join(old, "control.sock")).toString(36)}`)
	expect(moveOldHome(home, old)).rejects.toThrow("still runs under the program's old name")
	expect(readdirSync(base)).toEqual(["command-center-team"])
	running!.close()
})

test("two folders are never mixed", async () => {
	for (const folder of [old, home]) mkdirSync(folder)
	writeFileSync(join(home, "mine"), "")
	expect(moveOldHome(home, old)).rejects.toThrow("in two folders")
	expect([readdirSync(old), readdirSync(home)]).toEqual([[], ["mine"]])
})

test("only paths in the old folder change", async () => {
	mkdirSync(join(old, "data/opencode"), { recursive: true })
	const file = join(old, "data/opencode/opencode.db")
	const paths = [old, `${old}/project`, `${old}-2/project`, "/elsewhere"]
	const database = new Database(file)
	for (const [table, column] of [["project", "worktree"], ["session_v2", "directory"], ["worktree", "directory"]]) {
		database.run(`CREATE TABLE ${table} (${column} TEXT)`)
		for (const path of paths) database.run(`INSERT INTO ${table} VALUES (?)`, [path])
	}
	database.close()
	await moveOldHome(home, old)
	const moved = new Database(join(home, "data/opencode/opencode.db"))
	const found = [["project", "worktree"], ["session_v2", "directory"], ["worktree", "directory"]].map(([table, column]) => [
		table,
		...moved.query(`SELECT ${column} FROM ${table}`).values().flat(),
	])
	moved.close()
	const wanted = [home, `${home}/project`, `${old}-2/project`, "/elsewhere"]
	expect(found).toEqual([["project", ...wanted], ["session_v2", ...wanted], ["worktree", ...wanted]])
})

/** The old folder with nothing but a repository and a worktree of it. */
function worktree(folder: string) {
	const project = join(folder, "project")
	mkdirSync(project, { recursive: true })
	git(project, "init", "-q")
	git(project, "commit", "-q", "--allow-empty", "-m", "Start")
	git(project, "worktree", "add", "-q", join(folder, "trees/lamp"))
	return [join(folder, "project/.git/worktrees/lamp/gitdir"), join(folder, "trees/lamp/.git")] as const
}

test("a note of Git's that is empty stops the move instead of losing the worktree", async () => {
	for (const at of [0, 1]) {
		const notes = worktree(old)
		writeFileSync(notes[at]!, "")
		await expect(moveOldHome(home, old)).rejects.toThrow("is empty")
		expect(existsSync(join(home, "moving"))).toBe(true)
		// It goes on once the note is there again.
		const project = join(home, "project")
		const words = at === 0 ? join(home, "trees/lamp/.git") : `gitdir: ${join(project, ".git/worktrees/lamp")}`
		writeFileSync(join(home, relative(old, notes[at]!)), `${words}\n`)
		await moveOldHome(home, old)
		expect(git(join(home, "trees/lamp"), "status", "--short")).toBe("")
		for (const folder of [old, home]) rmSync(folder, { recursive: true, force: true })
	}
})

test("a note is never half written", async () => {
	const [note] = worktree(old)
	const before = lstatSync(note).ino
	await moveOldHome(home, old)
	const moved = join(home, relative(old, note))
	expect(lstatSync(moved).ino).not.toBe(before)
	expect(readdirSync(join(moved, "..")).filter((name) => name.includes("moving"))).toEqual([])
})

test("an old folder on another disk is followed", async () => {
	const disk = join(base, "disk")
	mkdirSync(disk)
	symlinkSync(disk, old)
	const [note] = worktree(old)
	writeFileSync(join(old, "mine"), "kept")
	await moveOldHome(home, old)
	expect(readFileSync(join(home, "mine"), "utf8")).toBe("kept")
	expect(lstatSync(home).isSymbolicLink()).toBe(true)
	expect(git(join(home, "trees/lamp"), "status", "--short")).toBe("")
	expect(existsSync(join(home, relative(old, note)))).toBe(true)
	const again = files(disk)
	await moveOldHome(home, old)
	expect(files(disk)).toEqual(again)
})

test("an old folder on a disk that isn't there is said", async () => {
	symlinkSync(join(base, "disk"), old)
	await expect(moveOldHome(home, old)).rejects.toThrow("isn't there")
	expect(existsSync(home)).toBe(false)
})

test("data that was deleted after the move starts anew", async () => {
	mkdirSync(old)
	await moveOldHome(home, old)
	rmSync(home, { recursive: true })
	await moveOldHome(home, old)
	expect(existsSync(home)).toBe(false)
})

test("a worktree without its note is said, and the move goes on once Git has repaired it", async () => {
	const [note] = worktree(old)
	writeFileSync(join(old, "trees/lamp/lamp.md"), "lit")
	git(join(old, "trees/lamp"), "add", "lamp.md")
	rmSync(note)
	await expect(moveOldHome(home, old)).rejects.toThrow("git worktree repair")
	git(join(home, "project"), "worktree", "repair", join(home, "trees/lamp"))
	await moveOldHome(home, old)
	expect(existsSync(join(home, "moving"))).toBe(false)
	expect(git(join(home, "trees/lamp"), "status", "--short")).toBe("A  lamp.md\n")
})

test("a full disk before the move changes nothing", async () => {
	mkdirSync(old)
	// Writing there fails as on a full disk.
	symlinkSync("/dev/full", join(old, "moving"))
	await expect(moveOldHome(home, old)).rejects.toThrow("nothing was changed: ENOSPC")
	expect([readdirSync(base), readdirSync(old)]).toEqual([["command-center-team"], []])
	await moveOldHome(home, old)
	expect(existsSync(home)).toBe(true)
})

const rights = (path: string) => (statSync(path).mode & 0o777).toString(8)

test("a data folder that others can get into is closed, and that is said once", () => {
	mkdirSync(home)
	for (const wide of [0o755, 0o750, 0o701]) {
		chmodSync(home, wide)
		expect(narrow(home)).toContain("Now only you can")
		expect(rights(home)).toBe("700")
		expect(narrow(home)).toBeUndefined()
	}
	// One that is a link, such as to another disk, too.
	chmodSync(home, 0o755)
	symlinkSync(home, old)
	expect(narrow(old)).toContain("Now only you can")
	expect(rights(home)).toBe("700")
})

test("agents' temporary files have a folder that nobody else can look into, whatever stands at its name", () => {
	const own = join(base, `projectile-committing-${process.getuid!()}`)
	expect([ownTemporary(base), rights(own)]).toEqual([own, "700"])
	writeFileSync(join(own, "kept"), "")
	chmodSync(own, 0o755)
	expect([ownTemporary(base), rights(own), existsSync(join(own, "kept"))]).toEqual([own, "700", true])
	rmSync(own, { recursive: true })
	// Somebody else's: a link into a folder that isn't ours to close, or a file.
	mkdirSync(old, { mode: 0o755 })
	for (const taken of [() => symlinkSync(old, own), () => writeFileSync(own, "")]) {
		taken()
		const other = ownTemporary(base)
		expect(other.startsWith(`${base}/projectile-committing-`) && other !== own).toBe(true)
		expect(rights(other)).toBe("700")
		rmSync(own)
	}
	expect(rights(old)).toBe("755")
	expect(rights(ownTemporary(join(base, "not/there")))).toBe("700")
})
