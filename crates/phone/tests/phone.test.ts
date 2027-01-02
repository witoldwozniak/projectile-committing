// The app in a browser the size of a phone, used with touch, on a real OpenCode server with the stand-in model. It comes
// through a stand-in for the user's own server, under a path of its own.

import { afterAll, afterEach, beforeAll, expect, setDefaultTimeout, test } from "bun:test"
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import type { Locator, Page } from "playwright"
import { World, placeOf, touch, touchWords, until, words } from "./world.ts"

setDefaultTimeout(90_000)

let world: World
beforeAll(async () => {
	const questions = [{ header: "Color", question: "Which color?", options: [{ label: "Blue", description: "Like the sea" }, { label: "Red", description: "Like fire" }] }]
	const rules = [
		{ said: "Ask me", turns: [{ tools: [{ name: "question", input: { questions } }] }, { text: "Then it is painted." }] },
		{ said: "Where is it written?", turns: [{ text: "In [the notes](notes.md)." }] },
		{ said: "Note it", turns: [{ tools: [{ name: "write", input: { path: "guarded/log.md", content: "It burns.\n" } }] }, { text: "Noted." }] },
		{ said: "Note more", turns: [{ tools: [{ name: "edit", input: { path: "guarded/log.md", oldString: "It burns.", newString: "It burns all night." } }] }, { text: "Noted too." }] },
		{ said: "Zażółć", turns: [{ text: "Gęślą jaźń." }] },
	]
	world = await World.start({ rules, otherwise: "words", title: "Lamps" })
	await world.track()
})
afterAll(() => world?.stop())
afterEach(async () => {
	if (!world) return
	world.unpair()
	// What a test that failed left there would count in all the others.
	const { data } = (await (await world.opencode("GET", "/api/permission/request")).json()) as { data: { id: string; sessionID: string }[] }
	for (const { id, sessionID } of data) await world.opencode("POST", `/api/session/${sessionID}/permission/${id}/reply`, { decision: "reject" })
})

const says = (page: Parameters<typeof words>[0], text: string, patience?: number) => until(`“${text}”`, async () => (await words(page)).includes(text), patience)
const works = async () => Object.keys(((await (await world.opencode("GET", "/api/session/active")).json()) as { data: object }).data)
const requests = async (session: string) => ((await (await world.opencode("GET", `/api/session/${session}/permission`)).json()) as { data: { id: string }[] }).data

/** Does it again until it has an effect, as a person does: the app ignores a touch on what has only just come. No fixed pause
 * is long enough for that on a busy computer. */
const insists = (what: string, act: () => Promise<unknown>, effect: () => boolean | Promise<boolean>) =>
	until(what, async () => {
		if (await effect()) return true
		await act()
		for (const end = Date.now() + 2000; Date.now() < end; await Bun.sleep(50)) if (await effect()) return true
		return false
	})
/** A touch on a button, which may be gone by the time it is touched again. */
const presses = (page: Page, name: string | RegExp) => async () => {
	const button = page.locator("[data-rune-a11y]").getByRole("button", { name })
	if ((await button.count()) > 0) await touch(page, "button", name)
}
const reads = (page: Page, text: string) => async () => (await words(page)).includes(text)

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
	await page.getByText("Say on the computer that this device is yours").waitFor()
	await world.keep()
	await world.opened(page)
	await says(page, "Home, 1 needs you")
	await touch(page, "button", /made-by-agent/)
	await says(page, "wants to run")
	await insists("the answer at OpenCode", presses(page, "Allow once"), async () => (await requests(session)).length === 0)
	await says(page, "The tool answered")
	await context.close()
})

test("changes of files are allowed, once and always", async () => {
	const session = await world.say("Note it")
	const { page, context } = await world.paired()
	await open(page, session)
	const has = (text: string) => () => existsSync(join(world.project, "guarded/log.md")) && readFileSync(join(world.project, "guarded/log.md"), "utf8") === text
	await says(page, "It isn't known whether guarded/log.md is there already.")
	await insists("the change", presses(page, "Allow once"), has("It burns.\n"))
	await says(page, "Noted.")
	await world.tell(session, "Note more")
	// The first one shows what it covers.
	const covers = page.locator("[data-rune-a11y]").getByRole("button", { name: "Always allow", exact: true })
	await until("the second request", async () => (await requests(session)).length > 0)
	await insists("what it covers", presses(page, "Always allow…"), async () => (await covers.count()) > 0)
	await insists("the second change", presses(page, /^Always allow$/), has("It burns all night.\n"))
	await says(page, "Noted too.")
	await context.close()
})

/** Opens the conversation `session`, as a notification does. */
async function open(page: Page, session: string) {
	await page.evaluate((id) => (location.hash = `#session/${id}`), session)
	// What waits for an answer stands in the place of the text box.
	const mirror = page.locator("[data-rune-a11y]")
	await mirror.getByRole("textbox", { name: /Message #/ }).or(mirror.getByRole("button", { name: "Reject" })).first().waitFor({ state: "attached" })
}

/** Moves the page until the button `name` is in sight, as a finger does. */
async function scroll(page: Page, name: string) {
	const { width, height } = page.viewportSize()!
	const button = page.locator("[data-rune-a11y]").getByRole("button", { name }).first()
	const touches = await page.context().newCDPSession(page)
	const finger = (type: string, y?: number) => touches.send("Input.dispatchTouchEvent", { type: type as "touchStart", touchPoints: y === undefined ? [] : [{ x: width / 2, y }] })
	await until(`${name} in sight`, async () => {
		const { y, height: high } = await placeOf(button)
		if (y > 60 && y + high < height - 60) return true
		await finger("touchStart", height / 2)
		for (let step = 1; step <= 10; step++) await finger("touchMove", height / 2 + (y > height / 2 ? -step : step) * 15)
		// It rests before it lets go, so nothing glides on. A touch while something still moves doesn't count.
		for (let rest = 0; rest < 6; rest++) {
			await Bun.sleep(50)
			await finger("touchMove", height / 2 + (y > height / 2 ? -150 : 150))
		}
		await finger("touchEnd")
		await Bun.sleep(700)
		return false
	})
}

/** Turns to the projects. For a moment the page still names what is on Home, where there can be a "lighthouse" too. */
async function toProjects(page: Page) {
	await touch(page, "tab", /Projects/)
	await page.locator("[data-rune-a11y]").getByRole("button", { name: "lighthouse: menu" }).waitFor({ state: "attached" })
}

/** Opens one of the lists behind Home with its line there. */
async function toList(page: Page, name: "Tasks" | "Reports") {
	const back = page.locator("[data-rune-a11y]").getByRole("button", { name: "Back to Home" })
	const line = async () => (await scroll(page, name), await touch(page, "button", name))
	await insists(`the list "${name}"`, line, async () => (await back.count()) > 0)
}

/** Chooses `item` in the menu of the task `goal`, where a phone has the task's buttons. */
const picks = (page: Page, goal: string, item: string) => async () => {
	const found = page.locator("[data-rune-a11y]").getByRole("menuitem", { name: item, exact: true })
	if ((await found.count()) === 0) {
		await scroll(page, `More about ${goal}`)
		await touch(page, "button", `More about ${goal}`)
	}
	await touch(page, "menuitem", new RegExp(`^${item}$`))
}

async function write(page: Page, text: string) {
	await touch(page, "textbox", /Message #/)
	await until("the keyboard", () => page.evaluate(() => document.activeElement?.tagName === "TEXTAREA"))
	await page.keyboard.insertText(text)
}

test("a message is written with letters outside English, and a question is answered", async () => {
	const session = await world.say("Hello")
	const { page, context } = await world.paired()
	await open(page, session)
	await write(page, "Zażółć lampę")
	await touch(page, "button", /^Send/)
	await says(page, "Gęślą jaźń.")
	expect(world.model.calls.at(-1)!.messages.at(-1)!.text).toContain("Zażółć lampę")

	await world.tell(session, "Ask me")
	await says(page, "asks a question")
	const answers = async () => (await touch(page, "radio", /Blue/), await touch(page, "button", "Send answer"))
	await insists("the answer", answers, reads(page, "Then it is painted."))
	expect(world.model.calls.at(-1)!.messages.at(-1)!.text).toContain("Blue")
	await context.close()
})

test("a message gets a reaction, and a task is started and stopped", async () => {
	const session = await world.say("Hello")
	const { page, context } = await world.paired()
	await open(page, session)
	await says(page, "it works")
	await touchWords(page, /Hello from the stand-in/)
	await touch(page, "button", "Give a thumbs up")
	const kept = async (kind: string) => (await world.records(kind))[0]
	const reaction = await until("the reaction", () => kept("reaction"))
	expect([reaction.fields.emoji, reaction.fields.on.session]).toEqual(["👍", session])

	// The page has no font with emoji, so the device draws them.
	const yellow = ([red, green, blue]: Color) => red > 200 && green > 140 && blue < 110
	const thumb = page.locator("[data-rune-a11y]").getByRole("button", { name: /^👍/ }).first()
	await until("the thumb in its colors", async () => (await pixels(thumb, yellow)) > 10)
	// It is taken back with another touch, and the tracker is told which version of it the phone knew.
	await touch(page, "button", /^👍/)
	await until("the end of the reaction", async () => !(await kept("reaction")))

	await write(page, "/task Light the lamp")
	await touch(page, "option", /Add the task/)
	const task = await until("the task", () => kept("task"))
	expect([task.fields.goal, task.fields.project]).toEqual(["Light the lamp", "project_lighthouse"])
	await touch(page, "tab", /Home/)
	await toList(page, "Tasks")
	/** The title and the state of a row come after each other there. */
	const stands = (state: string) => says(page, `Light the lamp${state}`)
	await stands("not started")
	// The user wrote it here, so it can be started at once: "Start" and not "Start…".
	const offers = (item: string) => page.locator("[data-rune-a11y]").getByRole("menuitem", { name: item, exact: true }).count()
	await insists("the task's menu", () => touch(page, "button", "More about Light the lamp"), async () => (await offers("Start")) > 0)
	await insists("the details", picks(page, "Light the lamp", "Show the details"), reads(page, "Start: Light the lamp"))

	// The Coordinator gives it to a Worker.
	const worker = await world.say("slow")
	await world.record(task.id, "task", { ...task.fields, state: "working", session: worker }, task.revision)
	await stands("working")
	await insists("the end of the work", picks(page, "Light the lamp", "Stop"), async () => !(await works()).includes(worker))
	await context.close()
})

test("a task is started on a phone that opened no conversation yet", async () => {
	const { page, context } = await world.paired()
	const task = { project: "project_lighthouse", goal: "Clean the lens", check: "It is clean", place: { folder: world.project }, state: "next", position: 2 }
	const id = "task_cleanthelens000001"
	await world.record(id, "task", task)
	// The user hasn't seen this task yet, so what it gives the agent is shown first, and then it can be started.
	const started = async () => (await world.records("task")).find((record) => record.id === id)!
	await toList(page, "Tasks")
	const button = "Start: Clean the lens"
	await insists("what it gives", picks(page, "Clean the lens", "Start…"), reads(page, button))
	expect((await started()).fields.state).toBe("next")
	await insists("the start", async () => (await scroll(page, button), await touch(page, "button", button)), async () => (await started()).fields.state === "working")
	const { fields, revision, changed } = await started()
	expect([fields.goal, changed.by]).toEqual(["Clean the lens", "user"])
	await world.record(id, "task", { ...fields, state: "done" }, revision)
	await context.close()
})

test("a report is asked for on a phone that opened no conversation yet", async () => {
	await world.say("Hello", "coordinator")
	const { page, context } = await world.paired()
	const before = world.model.calls.length
	await toList(page, "Reports")
	await says(page, "Ask for a report")
	const asks = async () => (await scroll(page, "Ask for a report"), await touch(page, "button", "Ask for a report"))
	await insists("the request for a report", asks, () => world.model.calls.slice(before).some(({ messages }) => messages.some(({ text }) => text.includes("Write a report."))))
	await context.close()
})

test("a message whose answer got lost is there once, whatever the user touches then", async () => {
	const session = await world.say("Hello")
	const { page, context } = await world.paired()
	await open(page, session)
	await says(page, "it works")
	const sent = async (text: string) => {
		const { data } = (await (await world.opencode("GET", `/api/session/${session}/message?limit=80&order=desc`)).json()) as { data: { type: string }[] }
		return data.filter((message) => message.type === "user" && JSON.stringify(message).includes(text)).length
	}
	const gone = async (text: string) => {
		// Not only not there yet: the phone hears of the lost answer a moment after the computer has the message.
		const offers = async () => /Maybe sent|Send again/.test(await words(page))
		await until("the offer to go away", async () => !(await offers()) && (await Bun.sleep(1000), !(await offers())))
		await until("the text box to be empty", async () => !(await page.locator("textarea").evaluateAll((all) => all.map((one) => (one as HTMLTextAreaElement).value).join())).includes(text))
		expect([text, await sent(text)]).toEqual([text, 1])
	}
	const lose = (more = () => {}) =>
		page.route("**/prompt", async (route) => {
			await route.fetch()
			more()
			await route.abort("connectionreset")
		})

	// The computer gets the message, and the connection breaks before the phone hears of it.
	await lose()
	await write(page, "Trim the wick")
	await touch(page, "button", /^Send$/)
	await until("the message at the computer", async () => (await sent("Trim the wick")) === 1)
	await gone("Trim the wick")
	await page.unroute("**/prompt")

	// The same, and nothing gets through any more for a while. The user doesn't wait and sends it again.
	await lose(() => void world.front.stop())
	// The text box still has the keyboard.
	await page.keyboard.insertText("Polish the lens")
	await touch(page, "button", /^Send$/)
	await until("the message at the computer", async () => (await sent("Polish the lens")) === 1)
	await says(page, "Maybe sent")
	await page.unroute("**/prompt")
	await touch(page, "button", "Send again")
	await Bun.sleep(1000)
	world.front.start()
	await touch(page, "button", "Send again").catch(() => {})
	await gone("Polish the lens")
	await context.close()
})

test("a first message that the computer refuses comes back with the reason, and can be sent again", async () => {
	await world.say("Hello")
	const { page, context } = await world.paired()
	await toProjects(page)
	await touch(page, "button", /^lighthouse: \d|^lighthouse$/)
	await touch(page, "button", "lighthouse: menu")
	await touch(page, "menuitem", "New channel")
	await touch(page, "textbox", /Message #/)
	await page.keyboard.insertText("Paint the door")
	const refuse = (url: URL) => url.pathname.endsWith("/api/session")
	await page.route(refuse, (route) => (route.request().method() === "POST" ? route.fulfill({ status: 403, json: { _tag: "ForbiddenError", message: "No room for a door." } }) : route.continue()))
	await touch(page, "button", /^Send/)
	await says(page, "No room for a door.")
	// The app then asks whether the computer has the conversation after all.
	await Bun.sleep(1500)
	const now = await words(page)
	expect(now).toContain("No room for a door.")
	expect(now).toContain("Paint the door")
	expect(now).not.toContain("deleted")
	await page.unroute(refuse)
	await touch(page, "button", /^Send/)
	await until("the message", () => world.model.calls.some(({ messages }) => messages.some(({ text }) => text.includes("Paint the door"))))
	await context.close()
})

/** What stands in the text box or beside it, or what the page says. The browser has the words only while it has the keyboard. */
async function drawn(page: Page) {
	const fields = await page.locator("textarea, [role=textbox]").evaluateAll((all) => all.map((one) => (one as HTMLTextAreaElement).value ?? one.textContent))
	return [...fields, await words(page)].join("\n")
}

test("words and a picture that weren't sent are there after a new start", async () => {
	const session = await world.say("Hello")
	const { page, context } = await world.paired()
	await open(page, session)
	await says(page, "it works")
	await touch(page, "button", "Add files or a draft")
	const [files] = await Promise.all([page.waitForEvent("filechooser"), touch(page, "option", /^Files/)])
	const picture = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
	await files.setFiles({ name: "hinge.png", mimeType: "image/png", buffer: Buffer.from(picture, "base64") })
	await says(page, "hinge.png")
	// The text box has the keyboard again.
	await until("the keyboard", () => page.evaluate(() => document.activeElement?.tagName === "TEXTAREA"))
	await page.keyboard.insertText("Oil the hinges")
	// It is written down a second after the last letter.
	await Bun.sleep(1500)
	await page.reload()
	await world.opened(page)
	const has = async () => ["Oil the hinges", "hinge.png"].filter(((all) => (what) => all.includes(what))(await drawn(page)))
	await until("the words and the picture", async () => (await has()).length === 2)
	await touch(page, "button", /^Send$/)
	const sent = await until("the message", async () => {
		const { data } = (await (await world.opencode("GET", `/api/session/${session}/message?limit=80`)).json()) as { data: { type: string }[] }
		return data.filter((message) => message.type === "user").map((message) => JSON.stringify(message)).find((message) => message.includes("Oil the hinges"))
	})
	expect(sent).toContain("hinge.png")
	await context.close()
})

test("two pages keep their words apart, and those of one that was killed come to the other", async () => {
	const session = await world.say("Hello")
	const { page, context } = await world.paired()
	await open(page, session)
	await says(page, "it works")
	await write(page, "Oil the hinges")
	const other = await context.newPage()
	await other.goto(page.url())
	await world.opened(other)
	await says(other, "it works")
	await write(other, "Sweep the stairs")
	// Each looks every ten seconds whether another one is gone.
	await Bun.sleep(12_000)
	const has = async (page: Page) => ["Oil the hinges", "Sweep the stairs"].filter(((all) => (what) => all.includes(what))(await drawn(page)))
	expect([await has(page), await has(other)]).toEqual([["Oil the hinges"], ["Sweep the stairs"]])
	// As a phone ends it: the page hears nothing of it.
	const ended = page.waitForEvent("crash")
	const killer = await context.newCDPSession(page)
	killer.send("Page.crash").catch(() => {})
	await ended
	await until("the words of the other page", async () => (await has(other)).length === 2, 25_000)
	await context.close()
})

test("what nobody read and what was being written go on in a new conversation when theirs is deleted", async () => {
	const { page, context } = await world.paired()
	const session = await world.say("Hello")
	await open(page, session)
	await says(page, "it works")
	// OpenCode names it on the side, and nobody knows when. Without a name the line says "a conversation that was deleted".
	expect((await world.opencode("PATCH", `/api/session/${session}`, { title: "Lighthouse keeper" })).ok).toBe(true)
	await says(page, "Message #Lighthouse keeper", 30_000)
	await world.tell(session, "slow")
	await says(page, "One more line")
	await write(page, "Also oil the hinges")
	await touch(page, "button", /^Send$/)
	await until("the message to wait", async () => (await (await world.opencode("GET", `/api/session/${session}/inbox`)).text()).includes("Also oil the hinges"))
	await page.keyboard.insertText("Half a thought")
	await until("the words", async () => (await drawn(page)).includes("Half a thought"))
	expect((await world.opencode("DELETE", `/api/session/${session}`)).status).toBe(204)
	const all = ["Also oil the hinges", "The conversation was deleted before the agent read it.", "Half a thought", "These words were in #Lighthouse keeper, which was deleted."]
	const missing = async () => ((now) => all.filter((words) => !now.includes(words)))(await drawn(page))
	/** Says what the page has in its place, too. */
	const has = (when: string) => until(when, async () => (await missing()).length === 0).catch(async () => expect({ when, missing: await missing(), page: await drawn(page) }).toEqual({ when, missing: [], page: "all of it" }))
	await has("after the deletion")
	await Bun.sleep(1500)
	await page.reload()
	await world.opened(page)
	await has("after a new start")
	await context.close()
})

test("words of a conversation that is deleted before the server's answer to them came say where they were", async () => {
	const { page, context } = await world.paired()
	const session = await world.say("Hello")
	await open(page, session)
	await says(page, "it works")
	expect((await world.opencode("PATCH", `/api/session/${session}`, { title: "Lighthouse keeper" })).ok).toBe(true)
	await says(page, "Message #Lighthouse keeper", 30_000)
	await world.tell(session, "slow")
	await says(page, "One more line")
	// The server has the message, and its answer is still on the way when the conversation goes. On a slow computer that
	// happens by itself.
	const answer = Promise.withResolvers<void>()
	await page.route("**/prompt", async (route) => {
		const response = await route.fetch()
		await answer.promise
		await route.fulfill({ response })
	})
	await write(page, "Also oil the hinges")
	await touch(page, "button", /^Send$/)
	await until("the message to wait", async () => (await (await world.opencode("GET", `/api/session/${session}/inbox`)).text()).includes("Also oil the hinges"))
	expect((await world.opencode("DELETE", `/api/session/${session}`)).status).toBe(204)
	await until("the news of it", async () => (await drawn(page)).includes("The conversation was deleted before the agent read it."))
	answer.resolve()
	await Bun.sleep(500)
	const now = await drawn(page)
	for (const words of ["Also oil the hinges", "The conversation was deleted before the agent read it.", "These words were in #Lighthouse keeper, which was deleted."]) expect(now).toContain(words)
	await context.close()
})

for (const first of ["reason", "deletion"])
	test(`a first message that is refused isn't lost with its conversation, when the ${first} comes first`, async () => {
		await world.say("Hello")
		const { page, context } = await world.paired()
		let deleted = 0
		const gone = async (url: string) => (deleted = (await world.opencode("DELETE", /\/api\/session\/[^/?]+/.exec(url)![0])).status)
		await page.route("**/prompt", async (route) => {
			// Somebody deletes it on the computer while the message is on its way, and the phone hears of that first.
			if (first === "deletion") {
				await until("the message on its way", async () => (await drawn(page)).includes("sending"))
				await gone(route.request().url())
				await until("the news of it", async () => (await drawn(page)).includes("The conversation was deleted before the agent read it."))
			}
			await route.fulfill({ status: 400, json: { _tag: "InvalidRequestError", message: "No room for a window." } })
		})
		// The phone's server refuses to delete it, so a window on the computer does.
		await page.route(/\/api\/session\/[^/?]+$/, async (route) => {
			if (route.request().method() !== "DELETE") return route.continue()
			await route.fulfill({ status: 204 })
			if (first === "reason") await Bun.sleep(1000), await gone(route.request().url())
		})
		await toProjects(page)
		await touch(page, "button", "lighthouse: menu")
		await touch(page, "menuitem", "New channel")
		await touch(page, "textbox", /Message #/)
		await page.keyboard.insertText(`Paint the window, ${first}`)
		await touch(page, "button", /^Send$/)
		await until("the deletion", () => deleted === 204)
		const why = first === "reason" ? "No room for a window." : "The conversation was deleted before the agent read it."
		await until("why it wasn't sent", async () => (await drawn(page)).includes(why))
		// Whatever comes after that changes nothing.
		await Bun.sleep(2500)
		if (process.env.PICTURE) await page.screenshot({ path: `${process.env.PICTURE}-${first}.png` })
		expect(await drawn(page)).toContain(why)
		// For the user it never began, so nothing says where the words were.
		if (first === "reason") expect(await drawn(page)).not.toContain("which was deleted")
		await page.reload()
		await world.opened(page)
		await until("the words", async () => (await drawn(page)).includes(`Paint the window, ${first}`))
		if (process.env.PICTURE) await page.screenshot({ path: `${process.env.PICTURE}-${first}-again.png` })
		expect(await drawn(page)).toContain(why)
		await context.close()
	})

test("an answer is followed while it is written, and the agent is stopped", async () => {
	const { page, context } = await world.paired()
	const session = await world.say("Hello")
	await open(page, session)
	await says(page, "it works")
	await world.tell(session, "slow")
	const lines = async () => (await words(page)).split("One more line").length
	const first = await until("the beginning", async () => ((await lines()) > 1 ? await lines() : undefined))
	await until("more of it", async () => (await lines()) > first + 1)
	await touch(page, "button", /^Stop/)
	await until("the end of the work", async () => !(await works()).includes(session))
	await context.close()
})

test("what was answered on the computer goes away on the phone", async () => {
	const { page, context } = await world.paired()
	const session = await world.say("run")
	await says(page, "Home, 1 needs you")
	const [request] = await requests(session)
	await world.opencode("POST", `/api/session/${session}/permission/${request!.id}/reply`, { decision: "once" })
	await until("nothing to wait", async () => !(await words(page)).includes("1 needs you"))
	await context.close()
})

test("agents that write to each other a lot go on once the user says so on the phone, and the window can answer too", async () => {
	const { page, context } = await world.paired()
	const session = await world.say("Hello")
	const question = (key: string, text: string) => ({ key, kind: "question", title: "Agents write to each other a lot", text, opens: { session }, choices: [{ id: "go_on", label: "Let them continue" }, { id: "stop", label: "Stop" }] })
	const [one, two] = [question("talk between ses_a ses_b", "Harbor and Lighthouse set each other to work 20 times."), question("talk from ses_c", "Harbor started other agents 60 times.")]
	world.delivery.ask({ ...question("phone 0123", "It waits."), title: "Is this device yours?", choices: [{ id: "remove", label: "Remove it" }, { id: "keep", label: "It's mine" }] })
	world.delivery.ask(one)
	await says(page, "Home, 1 needs you", 20_000)
	await says(page, one.text)
	expect(await words(page)).not.toContain("Is this device yours?")
	expect(await page.locator("[data-rune-a11y]").getByRole("button", { name: "Let them continue" }).count()).toBe(1)
	if (process.env.PICTURE) await page.screenshot({ path: `${process.env.PICTURE}-asks.png` })
	await insists("the answer", presses(page, "Let them continue"), () => world.delivery.chose.length > 0)
	expect(world.delivery.chose).toEqual([{ key: one.key, choice: "go_on" }])
	await until("nothing to wait", async () => !(await words(page)).includes(one.text))

	world.delivery.ask(two)
	await says(page, two.text, 20_000)
	world.delivery.settle(two.key)
	await until("it gone", async () => !(await words(page)).includes(two.text), 20_000)
	expect(world.delivery.chose.length).toBe(1)
	world.delivery.settle("phone 0123")
	await context.close()
})

test("the number on Home is how much stands there, and the app's icon has the same", async () => {
	const { page, context } = await world.paired()
	await page.evaluate(() => (navigator.setAppBadge = async (number) => void document.documentElement.setAttribute("data-badge", `${number}`)))
	const counted = async (number: number) => {
		await says(page, number > 0 ? `Home, ${number} need${number === 1 ? "s" : ""} you` : "Nothing needs you.")
		await until(`${number} on the icon`, async () => (await page.locator("html").getAttribute("data-badge")) === `${number}`)
	}
	const asks = await world.say("run")
	await counted(1)
	const task = { project: "project_lighthouse", check: "It turns", place: { folder: world.project }, state: "needs_user", position: 3 }
	await world.record("task_agree", "task", { ...task, goal: "Oil the lamp" })
	await counted(2)
	const worker = await world.say("Hello")
	await until("the worker's rest", async () => !(await works()).includes(worker))
	await world.record("task_held", "task", { ...task, goal: "Turn the lens", session: worker, permissions: "accept_edits" })
	const event = { project: "project_lighthouse", task: "task_held", who: { agent: worker }, what: "asked", text: "Continue anyway? Turn the lens", why: "It gives edits without asking now.", asks: "go_on", at: Date.now() }
	await world.agentRecord(worker, "event_held", "event", event)
	await says(page, "It gives edits without asking now.")
	await counted(3)
	if (process.env.PICTURE) await page.screenshot({ path: `${process.env.PICTURE}-waits.png` })
	const [request] = await requests(asks)
	await world.opencode("POST", `/api/session/${asks}/permission/${request!.id}/reply`, { decision: "once" })
	await counted(2)
	// A held back worker goes on with a touch, and the event says that the user agreed.
	const goesOn = async () => (await scroll(page, "Continue: Turn the lens"), await touch(page, "button", "Continue: Turn the lens"))
	await insists("the worker to go on", goesOn, reads(page, "Home, 1 needs you"))
	await counted(1)
	const agreed = (await world.records("event")).filter(({ made, fields }) => made.by === "user" && fields.task === "task_held")
	expect(agreed.map(({ fields }) => fields.what)).toEqual(["started"])
	for (const id of ["task_agree", "task_held"]) {
		const { fields, revision } = (await world.records("task")).find((record) => record.id === id)!
		await world.record(id, "task", { ...fields, state: "done" }, revision)
	}
	await counted(0)
	await context.close()
})

test("a notification leads to what waits, and goes once that was answered elsewhere", async () => {
	const { page, context } = await world.paired()
	await context.grantPermissions(["notifications"], { origin: new URL(world.url).origin })
	const session = await world.say("run")
	const [request] = await until("the request", async () => ((await requests(session)).length > 0 ? requests(session) : undefined))
	// The computer sends one only after four seconds, and then an open app has heard of it.
	await says(page, "Home, 1 needs you")
	await until("the worker", () => page.evaluate(() => navigator.serviceWorker.controller !== null))
	const browser = await context.newCDPSession(page)
	const worker = new Promise<string>((found) => browser.on("ServiceWorker.workerRegistrationUpdated", ({ registrations }) => registrations[0] && found(registrations[0].registrationId)))
	await browser.send("ServiceWorker.enable")
	const about = `request/${request!.id}`
	const data = JSON.stringify({ about, title: "lighthouse: needs you", text: "Wants to run a command", opens: about })
	// Chromium forgets a notification when it is asked for the list while it shows it. The app asks when a request comes,
	// and the computer sends seconds later.
	await Bun.sleep(1000)
	await browser.send("ServiceWorker.deliverPushMessage", { origin: new URL(world.url).origin, registrationId: await worker, data })
	await Bun.sleep(1000)
	const notes = () => page.evaluate(async () => (await (await navigator.serviceWorker.ready).getNotifications()).map((note) => note.title))
	await until("the notification", async () => (await notes()).includes("lighthouse: needs you"))

	// What the worker tells the page when it is touched.
	await page.evaluate((opens) => navigator.serviceWorker.dispatchEvent(new MessageEvent("message", { data: { opens } })), about)
	await says(page, "wants to run")
	await world.opencode("POST", `/api/session/${session}/permission/${request!.id}/reply`, { decision: "once" })
	await until("the notification to go", async () => (await notes()).length === 0)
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
	await says(page, "No connection to the computer", 60_000)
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

test("a phone that waits for the user's word goes on by itself, also when the computer was away meanwhile", async () => {
	for (const wrong of [500, 502]) {
		const { page, context } = await world.phone()
		await page.goto(world.url)
		await page.getByLabel("Code from the computer").fill(world.code())
		await page.getByRole("button", { name: "Pair" }).tap()
		const waits = page.getByText("Say on the computer that this device is yours")
		await waits.waitFor()
		// The user's own server says so in its own words.
		const asked = page.waitForResponse((answer) => answer.status() === wrong)
		await page.route("**/phone/state", (route) => route.fulfill({ status: wrong, contentType: "text/html", body: "<h1>Nobody is there</h1>" }))
		await asked
		await Bun.sleep(300)
		expect(await waits.isVisible()).toBe(true)
		await page.unroute("**/phone/state")
		await world.keep()
		await world.opened(page)
		await context.close()
	}
})

test("a phone asks about one that was paired after it, and can remove it", async () => {
	const { page, context } = await world.paired()
	const other = await world.phone()
	await other.page.goto(world.url)
	await other.page.getByLabel("Code from the computer").fill(world.code())
	await other.page.getByRole("button", { name: "Pair" }).tap()
	await other.page.getByText("Say on the computer that this device is yours").waitFor()
	// As when the phone is unlocked.
	await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")))
	await page.getByText("Another phone was paired").waitFor()
	await page.getByRole("button", { name: "Remove it" }).tap()
	await page.locator("#ask").waitFor({ state: "hidden" })
	await other.page.getByLabel("Code from the computer").waitFor()
	await other.context.close()
	await context.close()
})

type Color = [red: number, green: number, blue: number]
/** How many pixels in the picture of `what` have a color like this. */
async function pixels(what: Locator, like: (color: Color) => boolean) {
	const picture = (await what.page().screenshot({ clip: await placeOf(what) })).toString("base64")
	const all = await what.page().evaluate(async (picture) => {
		const image = await createImageBitmap(await (await fetch(`data:image/png;base64,${picture}`)).blob())
		const canvas = new OffscreenCanvas(image.width, image.height).getContext("2d")!
		canvas.drawImage(image, 0, 0)
		return [...canvas.getImageData(0, 0, image.width, image.height).data]
	}, picture)
	let count = 0
	for (let at = 0; at < all.length; at += 4) if (like([all[at]!, all[at + 1]!, all[at + 2]!])) count++
	return count
}

test("code is drawn in colors", async () => {
	const session = await world.say("Hello")
	const { page, context } = await world.paired()
	const program = page.waitForResponse((answer) => answer.url().endsWith("/highlights.wasm"))
	await open(page, session)
	expect((await program).status()).toBe(200)
	// The words of the language are purple, and nothing else in the message is.
	const code = page.locator("[data-rune-a11y]").getByText(/fn main/).first()
	await code.waitFor({ state: "attached" })
	const purple = ([red, green, blue]: Color) => blue > 180 && red > 150 && green < 170
	await until("colors", async () => (await pixels(code, purple)) > 10)
	// A screen reader copies it alone, and gets to all that can be done with the message.
	const button = (name: string) => page.locator("[data-rune-a11y]").getByRole("button", { name }).first()
	await button("Copy this code").waitFor({ state: "attached" })
	await button("What can be done with this message").dispatchEvent("click")
	await page.locator("[data-rune-a11y]").getByRole("menuitem", { name: "Reply" }).or(button("Reply")).first().waitFor({ state: "attached" })
	await context.close()
})

test("a project gets the color that it has on the computer, without a new start", async () => {
	await world.say("Hello")
	const { page, context } = await world.paired()
	await toProjects(page)
	const project = page.locator("[data-rune-a11y]").getByRole("button", { name: /^lighthouse: \d|^lighthouse$/ }).first()
	const near = (wanted: Color) => (is: Color) => is.every((part, at) => Math.abs(part - wanted[at]!) < 4)
	// `tints` in `crates/look`. The window's file has them by their places from 0.
	const TINTS = [0x5b67c7, 0x4c8a5c, 0xa9557b, 0x6f62b8, 0x3d82ae, 0x96713a, 0x3f8786, 0xa85c48].map((all): Color => [all >> 16, (all >> 8) & 255, all & 255])
	const has = async () => {
		for (const [at, tint] of TINTS.entries()) if ((await pixels(project, near(tint))) > 500) return at
	}
	const own = await until("a color", async () => (await has())?.toString())
	const other = (Number(own) + 3) % TINTS.length
	const folder = join(world.home, ".config/projectile-committing")
	mkdirSync(folder, { recursive: true })
	writeFileSync(join(folder, "window.json"), JSON.stringify({ projects: { colors: { [world.project]: other } } }))
	// The phone asks when it connects again.
	await world.front.stop()
	await Bun.sleep(500)
	world.front.start()
	await until("the computer's color", async () => (await has()) === other)
	await page.reload()
	await toProjects(page)
	await until("the same color after a new start", async () => (await has()) === other)
	rmSync(join(folder, "window.json"))
	await context.close()
})

test("Polish, Japanese and emoji are drawn", async () => {
	const { page, context } = await world.paired()
	for (const [words, one, other] of [["Pchnąć w tę łódź jeża", "ż", "ł"], ["灯台を点ける", "灯", "台"], ["Świetnie 👍🎉", "👍", "🎉"]]) {
		const session = await world.say([words, one, other].join("\n\n"))
		// The answer must not move the letters while they are looked at.
		await until("the answer", async () => (await (await world.opencode("GET", `/api/session/${session}/message`)).text()).includes("it works") && !(await works()).includes(session))
		await open(page, session)
		await says(page, words!)
		await says(page, "it works")
		// A letter that no font has is drawn as a box, and every box looks the same.
		const picture = async (letter: string) => {
			const { x, y } = await placeOf(page.locator("[data-rune-a11y]").getByText(letter, { exact: true }).first())
			return (await page.screenshot({ clip: { x, y, width: 20, height: 20 } })).toString("base64")
		}
		const empty = (await page.screenshot({ clip: { x: 200, y: 60, width: 20, height: 20 } })).toString("base64")
		await until(`${one} and ${other} to be drawn`, async () => new Set([await picture(one!), await picture(other!), empty]).size === 3)
	}
	await context.close()
})

test("a file from a link and the display are looked at, and nothing is changed there", async () => {
	const { page, context } = await world.paired()
	const session = await world.say("Where is it written?")
	await open(page, session)
	await says(page, "the notes")
	const link = await placeOf(page.locator("[data-rune-a11y] a").getByText("the notes", { exact: true }).first())
	await page.touchscreen.tap(link.x + link.width / 2, link.y + link.height / 2)
	await says(page, "This link leads to")
	await touch(page, "button", "Open it")
	const file = page.locator("[data-rune-a11y]").getByRole("dialog", { name: /notes.md/ })
	await until("the file's words", async () => (await file.textContent())?.includes("The lamp burns at night."))
	if (process.env.PICTURE) await page.screenshot({ path: `${process.env.PICTURE}-over.png` })
	await touch(page, "button", "Close")
	await until("the chat", async () => (await file.count()) === 0)

	// An agent, or the user on the computer, puts something on the display.
	const place = `location%5Bdirectory%5D=${encodeURIComponent(world.project)}`
	const shown = await world.opencode("POST", `/api/rpc/command-center.canvas/show?${place}`, { input: { session, item: { kind: "file", path: "lamp.txt" }, beside: false } })
	expect(shown.status).toBe(200)
	await touch(page, "button", "Show the display")
	await says(page, "lamp.txt")
	const text = async () => (await page.locator("[data-rune-a11y] textarea, [data-rune-a11y] [role=textbox]").evaluateAll((all) => all.map((one) => (one as HTMLTextAreaElement).value ?? one.textContent).join())) + (await words(page))
	await until("its words", async () => (await text()).includes("Lit since 1870"))
	await page.touchscreen.tap(150, 152)
	await page.keyboard.insertText("typed")
	// What was typed stands in the field with the keyboard, and what can't be saved is said a moment later.
	await Bun.sleep(2500)
	expect(await page.evaluate(() => (document.activeElement as HTMLTextAreaElement | null)?.value ?? "")).not.toContain("typed")
	expect(await words(page)).not.toContain("Not saved")
	expect(readFileSync(join(world.project, "lamp.txt"), "utf8")).toBe("Lit since 1870\n")
	if (process.env.PICTURE) await page.screenshot({ path: `${process.env.PICTURE}-beside.png` })
	await touch(page, "button", "Back to the chat")
	await says(page, "Where is it written?")
	await context.close()
})

// Last, because it is about all of the above. The adapter goes on without the answer to some calls, and then a session can
// get more rights than the settings give it.
test("the app never asked for anything that is refused, nor for anything from elsewhere", () => {
	const refused = world.log("phone").split("\n").filter((line) => line.startsWith("Refused"))
	// But for this: the adapter would have a shell on the computer say whether a file is there. A phone starts none, and the
	// request then says that it isn't known.
	expect(refused.filter((line) => !line.endsWith(" asked for POST /api/shell."))).toEqual([])
	expect(world.blocked).toEqual([])
})
