import { afterAll, beforeAll, expect, test } from "bun:test"
import { chownSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { repository } from "./repository.ts"

let home: string
beforeAll(() => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-repository-")))
})
afterAll(() => rmSync(home, { recursive: true, force: true }))

const env = () => ({ PATH: process.env.PATH, HOME: home })
function made(name: string, ...words: string[]) {
	const folder = join(home, name)
	mkdirSync(folder)
	Bun.spawnSync(["git", "init", "-q", ...words], { cwd: folder, env: env() })
	return folder
}

test("each reason is told from the others", async () => {
	expect(await repository(made("works"), env())).toEqual({ state: "works", says: null })
	mkdirSync(join(home, "works/below"))
	expect(await repository(join(home, "works/below"), env())).toEqual({ state: "works", says: null })
	expect(await repository(join(home, "works/.git"), env())).toEqual({ state: "none", says: null })
	expect(await repository(join(home, "gone"), env())).toEqual({ state: "no_folder", says: null })
	expect(await repository(join(home, "works"), { PATH: join(home, "nothing") })).toEqual({ state: "no_git", says: null })
	mkdirSync(join(home, "plain"))
	expect(await repository(join(home, "plain"), env())).toEqual({ state: "none", says: null })
	expect(await repository(made("bare", "--bare"), env())).toEqual({ state: "bare", says: null })
})

test("a damaged one is no missing one, and Git's words come with it", async () => {
	const head = made("head")
	writeFileSync(join(head, ".git/HEAD"), "garbage\n")
	expect(await repository(head, env())).toEqual({ state: "broken", says: expect.stringContaining("not a git repository") as any })
	const settings = made("settings")
	writeFileSync(join(settings, ".git/config"), "[x\n")
	const found = await repository(settings, env())
	const example = JSON.parse(readFileSync(join(import.meta.dir, "../../../format/setups/repository.json"), "utf8")).response.output
	expect(found).toEqual(example)
})

// Only root can give a file away.
test.if(process.getuid?.() === 0)("one of another user is refused by Git, which is said", async () => {
	const folder = made("theirs")
	chownSync(folder, 12345, 12345)
	chownSync(join(folder, ".git"), 12345, 12345)
	const { state, says } = await repository(folder, env())
	expect(state).toBe("not_yours")
	expect(says).toContain("safe.directory")
})
