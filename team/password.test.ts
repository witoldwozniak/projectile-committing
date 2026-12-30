import { expect, test } from "bun:test"
import { tellPassword } from "./password.ts"

test("a program hears the password on its input", async () => {
	const program = Bun.spawn(["cat"], { stdio: ["pipe", "pipe", "ignore"] })
	tellPassword(program, "lamp")
	expect(await new Response(program.stdout).text()).toBe("lamp\n")
})

test("a program that ended before it heard the password is no fault here: its own end says why", async () => {
	const program = Bun.spawn(["true"], { stdio: ["pipe", "ignore", "ignore"] })
	// Not `await program.exited`: it is about the moment in which this process doesn't know of the end yet.
	Bun.sleepSync(300)
	const lost: unknown[] = []
	const notes = (problem: unknown) => void lost.push(problem)
	process.on("unhandledRejection", notes)
	try {
		expect(() => tellPassword(program, "lamp")).not.toThrow()
		await Bun.sleep(100)
	} finally {
		process.off("unhandledRejection", notes)
	}
	expect(lost).toEqual([])
})
