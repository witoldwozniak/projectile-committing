import { afterAll, expect, test } from "bun:test"
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { look, undo } from "./undo.ts"

const home = mkdtempSync(join(tmpdir(), "projectile-committing-undo-"))
afterAll(() => rmSync(home, { recursive: true, force: true }))

function git(...words: string[]) {
	const { exitCode, stdout, stderr } = Bun.spawnSync(["git", ...words], { cwd: home })
	if (exitCode !== 0) throw new Error(`${words}: ${stderr}`)
	return stdout.toString().trim()
}

function commit(file: string, text: string) {
	writeFileSync(join(home, file), text)
	git("add", "-A")
	git("commit", "-qm", `${file} ${text}`)
	return git("rev-parse", "HEAD")
}

test("it takes back the newest first, and stops at the first that doesn't go back", async () => {
	git("init", "-q", "-b", "main")
	git("config", "user.name", "A")
	git("config", "user.email", "a@example.com")
	commit("a", "0")
	const [oldest, middle] = [commit("free", "1"), commit("a", "1")]
	commit("a", "later")
	const newest = commit("b", "1")
	const found = await look(home, "main", [oldest, newest, middle])
	expect(found.commits).toEqual([newest, middle, oldest])
	const made = await undo(home, found, "back", "Take it back", "Role: builder")
	// The oldest would go back by itself, but the one after it may be built on it.
	expect(made).toEqual({ branch: "back", done: [newest], left: [middle, oldest] })
	expect([git("status", "--porcelain"), readFileSync(join(home, "a"), "utf8"), readFileSync(join(home, "free"), "utf8")]).toEqual(["", "later", "1"])
})
