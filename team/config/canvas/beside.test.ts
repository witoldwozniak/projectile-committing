// Which files a web page of the project gets. It is written by an agent, so it asks for whatever it wants.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, truncateSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import type { Rule } from "../setups/denied.ts"
import { beside } from "./beside.ts"

/** Files that hold secrets by their names, and some that only sound like it. */
const HIDDEN = [
	"token.txt", "passwords.txt", "credentials-prod.json", "aws_credentials", "service-account.json", "client_secret.json", "terraform.tfstate",
	"env.local", "id_rsa.bak", "kubeconfig", "wallet.dat", "dump.sql", "clientSecret.json", "terraform.tfstate.backup", "keys/server.pem.old",
]
const PLAIN = ["tokens.css", "docs/password-reset.html", "docs/secret-garden.png", "keyboard.json", "environment.md", "docs/tokenizer.js"]

let base: string
let project: string
const ALL: Rule[] = [{ action: "*", resource: "*", effect: "allow" }]
const text = async (path: string, ...rules: Rule[][]) =>
	new TextDecoder().decode(await beside(project, path, async () => (rules.length > 0 ? rules : [ALL])))

beforeAll(() => {
	base = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-beside-")))
	project = join(base, "project")
	for (const file of ["docs/style.css", "docs/data/rooms.json", ".env", "docs/.env.local", "prod.env", "keys/server.pem", "id_ed25519", "secrets.json", "secrets/a.txt", ".git/config", "docs/private/plan.md", ...HIDDEN, ...PLAIN]) {
		mkdirSync(dirname(join(project, file)), { recursive: true })
		writeFileSync(join(project, file), `content of ${file}`)
	}
	writeFileSync(join(base, "outside"), "outside")
	const links = { "docs/fine.css": "docs/style.css", "docs/theme.css": ".env", "docs/logo.png": "../outside", "docs/more": ".git", "docs/up": ".." }
	for (const [link, to] of Object.entries(links)) symlinkSync(join(project, to), join(project, link))
	writeFileSync(join(project, "film.mp4"), "")
	truncateSync(join(project, "film.mp4"), 33 * 1024 * 1024)
})
afterAll(() => rmSync(base, { recursive: true, force: true }))

test("a page gets the files of the project, also through a link inside of it", async () => {
	expect(await text("docs/style.css")).toBe("content of docs/style.css")
	expect(await text("docs/data/rooms.json")).toBe("content of docs/data/rooms.json")
	expect(await text("docs/fine.css")).toBe("content of docs/style.css")
})

test("nothing outside of the project, by whatever way", async () => {
	for (const path of ["../outside", join(base, "outside"), "docs/logo.png", "docs/up/outside", "docs/../../outside", "/etc/passwd"])
		await expect(text(path)).rejects.toThrow("outside the project")
})

test("nothing that holds secrets, also by a link with a harmless name", async () => {
	for (const path of [".env", "docs/.env.local", "prod.env", "keys/server.pem", "id_ed25519", "secrets.json", "secrets/a.txt", ".git/config", "docs/theme.css", "docs/more/config"])
		await expect(text(path)).rejects.toThrow("A page doesn't get")
})

test("nothing that is named like a secret, and what only sounds like it", async () => {
	for (const path of HIDDEN) await expect(text(path)).rejects.toThrow("A page doesn't get")
	for (const path of PLAIN) expect(await text(path)).toBe(`content of ${path}`)
})

test("nothing that an agent would have to ask for", async () => {
	const ask: Rule[] = [...ALL, { action: "read", resource: "docs/*", effect: "ask" }]
	await expect(text("docs/style.css", ALL, ask)).rejects.toThrow("A page doesn't get")
	expect(await text("keyboard.json", ALL, ask)).toContain("keyboard")
})

test("nothing from outside while somebody swaps a folder for a link", async () => {
	for (const [folder, content] of [["swap/a", "inside"], ["swap/b", "inside"]] as const) {
		mkdirSync(join(project, folder), { recursive: true })
		writeFileSync(join(project, folder, "style.css"), content)
	}
	mkdirSync(join(base, "away"))
	writeFileSync(join(base, "away/style.css"), "outside")
	symlinkSync(join(base, "away"), join(project, "swap/out"))
	const script = `const { renameSync } = require("fs"); process.chdir(process.argv[1]);
		for (;;) { renameSync("a", "c"); renameSync("out", "a"); renameSync("a", "out"); renameSync("c", "a") }`
	const swaps = Bun.spawn([process.execPath, "-e", script, join(project, "swap")], { stdout: "ignore", stderr: "ignore" })
	const got = { inside: 0, outside: 0, refused: 0 }
	try {
		for (const until = Date.now() + 2_000; Date.now() < until; ) {
			const answer = await text("swap/a/style.css").catch(() => "refused")
			got[answer as keyof typeof got]++
		}
	} finally {
		swaps.kill()
		await swaps.exited
	}
	expect(got.outside).toBe(0)
	// Otherwise nothing was swapped, or nothing was ever handed out.
	expect(Math.min(got.inside, got.refused)).toBeGreaterThan(0)
}, 20_000)

test("a pipe doesn't hold anything up", async () => {
	expect(Bun.spawnSync(["mkfifo", join(project, "pipe.css")]).exitCode).toBe(0)
	await expect(text("pipe.css")).rejects.toThrow("not a file")
})

test("nothing that the settings deny any agent to read, by its name or by a link to it", async () => {
	symlinkSync(join(project, "docs/private/plan.md"), join(project, "docs/public.md"))
	const deny = (resource: string): Rule[] => [...ALL, { action: "read", resource, effect: "deny" }]
	expect(await text("docs/public.md")).toBe("content of docs/private/plan.md")
	for (const resource of ["docs/private/*", "*/private/*", `${project}/docs/private/*`])
		for (const path of ["docs/private/plan.md", "docs/public.md"]) await expect(text(path, ALL, deny(resource))).rejects.toThrow("A page doesn't get")
	// Another tool's rule says nothing about reading, and the last one counts.
	expect(await text("docs/style.css", [...ALL, { action: "edit", resource: "*", effect: "deny" }])).toContain("style.css")
	expect(await text("docs/style.css", [...deny("*"), { action: "read", resource: "docs/*", effect: "allow" }])).toContain("style.css")
})

test("an agent that reads nothing at all doesn't count, unless all are like that", async () => {
	const titles: Rule[] = [...ALL, { action: "*", resource: "*", effect: "deny" }]
	const also: Rule[] = [...titles, { action: "read", resource: "docs/private/*", effect: "deny" }]
	expect(await text("docs/style.css", titles, ALL, also)).toContain("style.css")
	await expect(text("docs/style.css", titles, also)).rejects.toThrow("a page gets nothing")
	// One that reads some files is asked about the others.
	const some: Rule[] = [...titles, { action: "read", resource: "docs/*", effect: "allow" }]
	await expect(text("film.mp4", ALL, some)).rejects.toThrow("A page doesn't get")
})

test("nothing when nobody knows what agents may read, and nothing that is too large", async () => {
	await expect(beside(project, "docs/style.css", async () => [])).rejects.toThrow("a page gets nothing")
	await expect(beside(project, "docs/style.css", async () => { throw new Error("no answer") })).rejects.toThrow("no answer")
	await expect(text("film.mp4")).rejects.toThrow("too large")
})
