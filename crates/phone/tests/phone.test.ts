// The app in a browser the size of a phone, used with touch, on a real OpenCode server with the stand-in model. It comes
// through a stand-in for the user's own server, under a path of its own.

import { afterAll, beforeAll, expect, setDefaultTimeout, test } from "bun:test"
import { World, touch, until, words } from "./world.ts"

setDefaultTimeout(90_000)

let world: World
beforeAll(async () => {
	world = await World.start({ rules: [], otherwise: "words", title: "Lamps" })
})
afterAll(() => world?.stop())

const says = (page: Parameters<typeof words>[0], text: string, patience?: number) => until(`“${text}”`, async () => (await words(page)).includes(text), patience)
const requests = async (session: string) => ((await (await world.opencode("GET", `/api/session/${session}/permission`)).json()) as { data: { id: string }[] }).data

test("a phone is paired, sees what waits and answers it", async () => {
	const session = await world.say("run")
	await until("the request", async () => (await requests(session)).length > 0)
	const { page, context } = await world.phone()
	await page.goto(world.url)
	const code = page.getByLabel("Code from the computer")
	await code.fill("AAAA-AAAA")
	await page.getByRole("button", { name: "Pair" }).tap()
	await page.getByRole("alert").getByText("This code isn't right").waitFor()
	await code.fill(world.code())
	await page.getByRole("button", { name: "Pair" }).tap()
	await world.opened(page)
	await says(page, "Asks to use shell")
	await touch(page, "button", /Asks to use shell/)
	await touch(page, "button", "Allow once")
	await until("the answer at OpenCode", async () => (await requests(session)).length === 0)
	await says(page, "made-by-agent.txt")
	await context.close()
})

test("what was answered on the computer goes away on the phone", async () => {
	const { page, context } = await world.paired()
	const session = await world.say("run")
	await says(page, "Home, 1 wait for you")
	const [request] = await requests(session)
	await world.opencode("POST", `/api/session/${session}/permission/${request!.id}/reply`, { decision: "once" })
	await until("nothing to wait", async () => !(await words(page)).includes("wait for you\n") && !(await words(page)).includes("1 wait for you"))
	await context.close()
})

test("without a connection it shows what it last knew and says so, and catches up afterwards", async () => {
	const { page, context } = await world.paired()
	const session = await world.say("Hello before")
	await page.goto(`${world.url}#session/${session}`)
	await says(page, "Hello before")
	await until("the worker", () => page.evaluate(() => navigator.serviceWorker.controller !== null))
	// The phone puts the app away, which is when it keeps what it knows.
	await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pagehide")))

	world.front.stop()
	await says(page, "No connection to the computer.", 60_000)
	expect(await words(page)).toContain("Hello before")

	await page.reload()
	await says(page, "This is from")
	expect(await words(page)).toContain("Hello before")

	await world.tell(session, "Hello meanwhile")
	world.front.start()
	await says(page, "Hello meanwhile", 60_000)
	await until("the note to go", async () => !(await words(page)).includes("This is from"))
	await context.close()
})

test("a removed phone is asked to pair again, and keeps nothing", async () => {
	const { page, context } = await world.paired()
	const names = world.command("phones").text.trim().split("\n").map((line) => line.split(" (")[0]!)
	expect(world.command("remove", names.at(-1)!).ok).toBe(true)
	await page.getByLabel("Code from the computer").waitFor({ timeout: 60_000 })
	expect(await page.evaluate(() => Object.keys(localStorage))).toEqual([])
	await context.close()
})
