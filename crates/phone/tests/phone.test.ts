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
	await says(page, "The tool answered")
	await context.close()
})

test("an answer is followed while it is written, and the agent is stopped", async () => {
	const { page, context } = await world.paired()
	await touch(page, "tab", /Projects/)
	const session = await world.say("slow")
	await until("its channel", () => page.locator("[data-rune-a11y]").getByRole("button", { name: /works/ }).count())
	await touch(page, "button", /works/)
	const length = async () => (await words(page)).length
	const first = await until("the beginning", async () => ((await words(page)).includes("standin") || (await length()) > 200) && (await length()))
	await until("more of it", async () => (await length()) > first + 40)
	await touch(page, "button", "Stop")
	const works = async () => Object.keys(((await (await world.opencode("GET", "/api/session/active")).json()) as { data: object }).data)
	await until("the end of the work", async () => !(await works()).includes(session))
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
	// It keeps what it knows every few seconds, because a phone may end it without a word.
	const kept = () => page.evaluate(() => localStorage.getItem("projectile-committing/known"))
	await until("what it knows to be kept", async () => (await kept())?.includes("Hello before"))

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
