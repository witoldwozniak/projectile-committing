import { expect, test } from "bun:test"
import { existsSync, mkdtempSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { Problem } from "./problem.ts"
import { inWords, room } from "./room.ts"

test("whether something can be written is tried, and nothing of that stays", () => {
	const folder = mkdtempSync(join(tmpdir(), "projectile-committing-room-"))
	try {
		room(join(folder, "new"))
		expect(readdirSync(join(folder, "new"))).toEqual([])
		symlinkSync("/dev/full", join(folder, ".room"))
		expect(() => room(folder)).toThrow(new Problem(`The disk is full, so the app can't start or go on. Make room on the disk that has ${folder}, then try again.`))
		expect(existsSync(join(folder, ".room"))).toBe(false)
		// Something that isn't about a disk stays what it is.
		writeFileSync(join(folder, "file"), "")
		expect(() => room(join(folder, "file/in"))).toThrow("ENOTDIR")
	} finally {
		rmSync(folder, { recursive: true })
	}
})

test("each reason has its own words", () => {
	const words = (code: string) => inWords(Object.assign(new Error(code), { code, path: "/data/x" }), "/data")
	expect(words("ENOSPC")).toContain("The disk is full")
	expect(words("EDQUOT")).toContain("The disk is full")
	expect(words("EROFS")).toContain("Nothing can be written to /data/x")
	expect([words("ENOENT"), words("EACCES")]).toEqual([undefined, undefined])
})
