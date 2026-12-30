// OpenCode loads the plugin once for each folder. What the app hands over once, in one folder, has to count in all of them.

import { expect, test } from "bun:test"
import { existsSync, rmSync } from "node:fs"
import { join } from "node:path"
import { PASS_TOKEN, SECRET, Server } from "./stand-ins.ts"

const LAMP = { LAMP_TOKEN: "pass://work/lamp/token" }
const OLD = "ghp_theOldLampOil0123456789"
const NEW = "ghp_theNewLampOil0123456789"

/** A server as team/start.ts starts it: what it hands over afterwards isn't in the variables. */
async function started(given: Record<string, string> = {}) {
	const server = await Server.start({ pass: false, given })
	const [team, before, after] = [server.project("team"), server.project("before"), server.project("after")]
	await server.setups({ projects: { [before]: { secrets: LAMP }, [after]: { secrets: LAMP } } })
	const hand = (method: string, input: object) => server.call("POST", `rpc/projectile-committing.setups/${method}?location%5Bdirectory%5D=${encodeURIComponent(team)}`, { input })
	await server.look(team)
	return { server, before, after, hand }
}

test("the agents' token for Proton Pass counts and is hidden in each folder, whether it was open before or not", async () => {
	const { server, before, after, hand } = await started()
	try {
		const early = await server.session(before)
		expect((await server.shell(early, "true")).output).toContain("aren't signed in to Proton Pass")
		expect((await hand("take_sign_in", { token: PASS_TOKEN })).status).toBe(200)
		for (const session of [early, await server.session(after)]) {
			// Nobody signed in before: each folder has to know the token itself, also once the sign-in has ended.
			const signIn = join(server.home, ".local/share/projectile-committing/proton-pass/in")
			rmSync(signIn, { force: true })
			// Split, so that it isn't hidden for standing in the command.
			const { output } = await server.shell(session, `echo "\${#LAMP_TOKEN}"; echo "${PASS_TOKEN.slice(0, 6)}""${PASS_TOKEN.slice(6)}"`)
			expect(output).toContain(`${SECRET.length}\\n[hidden]`)
			expect(output).not.toContain(PASS_TOKEN)
			expect(existsSync(signIn)).toBe(true)
		}
	} finally {
		await server.stop()
	}
}, 60_000)

test("a token for GitHub that was replaced stays hidden in each folder", async () => {
	const { server, before, after, hand } = await started({ GH_TOKEN: OLD })
	try {
		await server.setups({})
		const early = await server.session(before)
		await server.shell(early, "true")
		expect((await hand("take_github_token", { token: NEW })).status).toBe(200)
		for (const session of [early, await server.session(after)]) {
			const { output } = await server.shell(session, `echo "\${#GH_TOKEN}"; echo "$GH_TOKEN"; echo "${OLD.slice(0, 9)}""${OLD.slice(9)}"`)
			expect(output).toContain(`${NEW.length}\\n[hidden]\\n[hidden]`)
		}
		expect(server.holding(OLD)).toEqual([])
	} finally {
		await server.stop()
	}
}, 60_000)

test("nobody hands anything over without the server's password", async () => {
	const { server, before } = await started()
	try {
		for (const [method, input] of [["take_github_token", { token: NEW }], ["take_sign_in", { token: PASS_TOKEN }], ["check_sign_in", {}]] as const)
			for (const authorization of [undefined, `Basic ${btoa("opencode:guess")}`]) {
				const response = await fetch(`${server.url}/api/rpc/projectile-committing.setups/${method}`, { method: "POST", headers: { "content-type": "application/json", ...(authorization && { authorization }) }, body: JSON.stringify({ input }) })
				expect([method, response.status]).toEqual([method, 401])
			}
		expect((await server.shell(await server.session(before), 'echo "[$GH_TOKEN]"')).output).toContain("aren't signed in to Proton Pass")
	} finally {
		await server.stop()
	}
}, 60_000)
