import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { loses, made } from "./made.ts"

let home: string
const git = (cwd: string, ...words: string[]) => {
	const name = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"]
	expect(Bun.spawnSync(["git", ...name, ...words], { cwd }).exitCode).toBe(0)
}

beforeAll(() => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-made-")))
	mkdirSync(join(home, "project"))
	git(join(home, "project"), "init", "-q")
	git(join(home, "project"), "commit", "-q", "--allow-empty", "-m", "Start")
	git(join(home, "project"), "worktree", "add", "-q", "--detach", "../tree")
})
afterAll(() => rmSync(home, { recursive: true, force: true }))

test("an agent asks before it removes a worktree with what the user made", () => {
	const [project, tree] = [join(home, "project"), join(home, "tree")]
	const removes = ["git worktree remove ../tree", "git -C ../tree worktree remove --force .", "cd .. && git worktree  remove tree"]
	for (const command of removes) expect(loses(command, project)).toBeUndefined()
	mkdirSync(join(tree, ".projectile/new/more"), { recursive: true })
	writeFileSync(join(tree, ".projectile/new/.gitignore"), "*\n")
	expect(made(tree)).toEqual([])
	writeFileSync(join(tree, ".projectile/new/Document.md"), "mine")
	writeFileSync(join(tree, ".projectile/new/more/Board.excalidraw"), "{}")
	expect(made(tree)).toEqual([".projectile/new/Document.md", ".projectile/new/more/Board.excalidraw"])
	for (const command of removes) expect(loses(command, project)).toMatch(/deleted for good.*: .*\.projectile\/new\/Document\.md/)
	expect(loses("git worktree list", project)).toBeUndefined()
	expect(loses("git worktree remove tree", home)).toContain("deleted for good")
})
