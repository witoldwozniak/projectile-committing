// What the page does before the app runs, and what only a page can do: it pairs the phone, asks for notifications, and
// loads the app. All of it is plain HTML, so it works before the app has loaded and with the phone's own keyboard.

import type { Note } from "./worker.ts"

declare global {
	interface Window {
		/** OpenCode's client calls it when a request was refused because the phone isn't paired. */
		opencodeAuthRejected?: () => void
		/** From now on the app keeps nothing (`crates/phone/src/web.rs`). */
		phoneRemoved?: boolean
		/** What this page is called, and whether another one is open. The app asks for it (`src/web.rs`). */
		phonePage: { name: string; isOpen: (name: string) => boolean }
	}
	interface Navigator {
		/** Only Safari has it: whether the page was opened from the home screen. */
		standalone?: boolean
	}
}

interface State {
	/** The phone's name. `null`: it isn't paired. */
	phone: string | null
	/** The computer's key for notifications. */
	push: string
	/** The user hasn't said on the computer yet that this phone is theirs. Until then it gets nothing. */
	waits: boolean
	/** What was paired after this phone, until its user has seen it. */
	newer: { id: string; name: string; paired: number }[]
}

/** What `wasm-bindgen` makes of `crates/phone/src/web.rs`. */
interface App {
	default(options: { module_or_path: URL }): Promise<unknown>
	start(settings: string, scale: number): void
	open(address: string): void
}

const base = new URL(".", location.href)
const ask = document.getElementById("ask")!
const kept = (key: string) => `projectile-committing/${key}`
const SETTINGS = kept("settings")
/** That the user doesn't want to be asked for notifications again. */
const NOT_NOW = kept("not-now")

/** The secret that this phone shows beside its cookie (`crates/phone-server/src/server.rs`). A browser sends the cookie to
 * every port of the computer, and keeps what is in here for this one. */
const SECRET = kept("secret")
const plainFetch = window.fetch.bind(window)
// All that asks the computer goes through here, the app's own calls too.
window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
	const request = input instanceof Request && !init ? input : new Request(input, init)
	const secret = localStorage.getItem(SECRET)
	if (secret && request.url.startsWith(base.href)) request.headers.set("x-projectile-phone", secret)
	return plainFetch(request)
}) as typeof window.fetch

class Refused extends Error {}
class Unreachable extends Error {}

async function call(method: string, path: string, body?: unknown): Promise<any> {
	const headers = body === undefined ? undefined : { "content-type": "application/json" }
	const init: RequestInit = { method, headers, body: JSON.stringify(body), redirect: "manual", cache: "no-store" }
	const answer = await fetch(new URL(path, base), init).catch((problem) => {
		throw new Unreachable(String(problem))
	})
	// The user's own server wants them to sign in first. Only opening the page anew gets there.
	if (answer.type === "opaqueredirect" || !answer.headers.get("content-type")?.startsWith("application/json")) {
		if (answer.status >= 500) throw new Unreachable(`${answer.status}`)
		signInAgain()
		throw new Unreachable("the server in front answered")
	}
	const said = await answer.json()
	if (!answer.ok) throw new Refused(said.message)
	return said
}

function signInAgain() {
	const tried = kept("signs-in")
	// Not again and again, when that doesn't help.
	if (Date.now() - Number(sessionStorage.getItem(tried)) < 60_000) return
	sessionStorage.setItem(tried, String(Date.now()))
	location.reload()
}

function element<K extends keyof HTMLElementTagNameMap>(tag: K, text = "", properties: Partial<HTMLElementTagNameMap[K]> = {}) {
	const made: HTMLElementTagNameMap[K] = document.createElement(tag)
	made.textContent = text
	Object.assign(made, properties)
	return made
}

function show(...content: HTMLElement[]) {
	ask.replaceChildren(...content)
	ask.hidden = false
}

/** Shows `content` until one of the buttons is pressed. Returns which. */
function choose(buttons: string[], ...content: HTMLElement[]): Promise<number> {
	return new Promise((chosen) => {
		const all = buttons.map((words, at) =>
			element("button", words, { type: "button", className: at > 0 ? "quiet" : "", onclick: () => chosen(at) }),
		)
		show(...content, ...all)
	})
}

const isApple = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1)

function device() {
	const found = /iPhone|iPad|Android/.exec(navigator.userAgent)?.[0]
	return found === "Android" ? "Android phone" : (found ?? (isApple ? "iPad" : "Browser"))
}

async function pair() {
	// On an iPhone the app on the home screen keeps its own cookies: pairing in Safari would only pair Safari.
	if (isApple && !navigator.standalone) {
		const share = "In Safari, touch Share, then “Add to Home Screen”. Open the app there and enter the code in it."
		const chosen = await choose(
			["Pair this browser instead"],
			element("h1", "Add it to your home screen first"),
			element("p", share),
			element("p", "Only the app on the home screen can get notifications.", { className: "small" }),
		)
		console.assert(chosen === 0)
	}
	await new Promise<void>((paired) => {
		const code = element("input", "", { id: "code", autocomplete: "one-time-code", autocapitalize: "characters", spellcheck: false, maxLength: 12, required: true })
		code.setAttribute("autocorrect", "off")
		code.setAttribute("enterkeyhint", "go")
		const wrong = element("p", "", { className: "wrong" })
		wrong.setAttribute("role", "alert")
		const send = element("button", "Pair", { type: "submit" })
		const form = element("form")
		// The policy of the page lets no form leave it, so nothing is sent but by the call below.
		form.onsubmit = async (event) => {
			event.preventDefault()
			send.disabled = true
			wrong.textContent = ""
			try {
				const { secret } = await call("POST", "phone/pair", { code: code.value, name: device() })
				localStorage.setItem(SECRET, secret)
				paired()
			} catch (problem) {
				wrong.textContent = problem instanceof Refused ? problem.message : "The computer doesn't answer. Is it on, with the app open?"
				code.select()
			} finally {
				send.disabled = false
			}
		}
		send.style.width = "100%"
		send.style.marginTop = "16px"
		form.append(element("label", "Code from the computer", { htmlFor: "code" }), code, send)
		const how = "Run this on the computer. It shows a code that counts for a few minutes:"
		const command = element("p", "projectile-committing-phone pair")
		command.style.fontFamily = "ui-monospace, monospace"
		show(element("h1", "Pair this phone"), element("p", how, { className: "small" }), command, form, wrong)
		code.focus()
	})
	localStorage.removeItem(NOT_NOW)
}

/** The phone was removed on the computer: nothing of the user's stays here. */
async function forget() {
	window.phoneRemoved = true
	for (const key of Object.keys(localStorage)) if (key.startsWith(kept(""))) localStorage.removeItem(key)
	const worker = await navigator.serviceWorker?.getRegistration(base)
	const push = await worker?.pushManager?.getSubscription()
	await push?.unsubscribe()
	for (const note of (await worker?.getNotifications()) ?? []) note.close()
}

let asking = false
/** Asks about each phone that was paired after this one: it may be a stranger's. */
async function askAbout(newer: State["newer"]) {
	if (asking) return
	asking = true
	try {
		for (const { id, name, paired } of newer) {
			const when = new Date(paired).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })
			const about = `“${name}” was paired on ${when}. It would answer approvals and write to your agents. If it's yours, say so on the computer.`
			const answered = choose(["Remove it", "Leave it"], element("h1", "Another phone was paired"), element("p", about))
			// It can come while the user touches something else.
			const buttons = [...ask.querySelectorAll("button")]
			for (const button of buttons) button.disabled = true
			setTimeout(() => buttons.forEach((button) => (button.disabled = false)), 500)
			await call("POST", "phone/newer", { id, stays: (await answered) === 1 })
		}
		const notes = (await (await navigator.serviceWorker?.getRegistration(base))?.getNotifications()) ?? []
		for (const note of notes) if (note.tag.startsWith("paired/")) note.close()
	} finally {
		asking = false
	}
}

/** Looks whether another phone was paired while the app is open. */
async function lookForNewer() {
	if (document.hidden || asking) return
	try {
		const { newer } = (await call("GET", "phone/state")) as State
		if (!newer.length) return
		await askAbout(newer)
	} catch (problem) {
		// The app itself says that the computer doesn't answer. It is asked again.
		console.warn("Other phones weren't looked for:", problem)
	}
	ask.hidden = true
}

function bytes(base64: string) {
	const plain = atob(base64.replaceAll("-", "+").replaceAll("_", "/"))
	return Uint8Array.from(plain, (letter) => letter.charCodeAt(0))
}

/** Makes sure that the computer can send notifications here, if the user allowed them. */
async function subscribe(key: string) {
	if (!("PushManager" in window) || Notification.permission !== "granted") return
	const { pushManager } = await navigator.serviceWorker.ready
	const wanted = bytes(key)
	let push = await pushManager.getSubscription()
	const known = push?.options.applicationServerKey
	if (push && known && String(new Uint8Array(known)) !== String(wanted)) {
		await push.unsubscribe()
		push = null
	}
	push ??= await pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: wanted })
	const { endpoint, keys } = push.toJSON()
	await call("PUT", "phone/push", { endpoint, p256dh: keys?.p256dh, auth: keys?.auth })
}

async function offerNotifications(key: string) {
	const can = "Notification" in window && "PushManager" in window && "serviceWorker" in navigator
	if (!can || Notification.permission !== "default" || localStorage.getItem(NOT_NOW)) return
	// A browser lets a page ask only while the user touches something, so the button asks itself.
	await new Promise<void>((done) => {
		const yes = element("button", "Turn on notifications", { type: "button" })
		const no = element("button", "Not now", { type: "button", className: "quiet" })
		yes.onclick = async () => {
			if ((await Notification.requestPermission()) === "granted") {
				await subscribe(key).catch((problem) => console.warn("Notifications aren't on:", problem))
			}
			done()
		}
		no.onclick = () => {
			localStorage.setItem(NOT_NOW, "1")
			done()
		}
		const about = "The phone tells you when an agent waits for you or failed, also when it is locked. What you chose on the computer counts here too."
		show(element("h1", "Know when an agent needs you"), element("p", about), yes, no)
	})
}

/** How much larger than usual the user wants text: the phone's own setting on an iPhone, the browser's elsewhere. */
function scale() {
	const probe = element("span", "", {})
	const own = CSS.supports("font", "-apple-system-body")
	if (own) probe.style.font = "-apple-system-body"
	else probe.style.fontSize = "1rem"
	document.body.append(probe)
	const size = parseFloat(getComputedStyle(probe).fontSize)
	probe.remove()
	return size / (own ? 17 : 16)
}

/** What the computer knows of this phone. `undefined`: it doesn't answer, and the app can show what it last knew. */
async function look(waits = false): Promise<State | undefined> {
	for (;;) {
		try {
			return (await call("GET", "phone/state")) as State
		} catch (problem) {
			if (!(problem instanceof Unreachable)) throw problem
			if (waits) {
				// The user may just be saying the word there.
				await new Promise((later) => setTimeout(later, 1500))
				continue
			}
			if (localStorage.getItem(SETTINGS)) return undefined
			// The server in front answers, but nobody behind it.
			const runs = problem.message.startsWith("5") ? "The app isn't running on your computer" : "The computer doesn't answer"
			await choose(["Try again"], element("h1", runs), element("p", "The phone works only while the app runs there. Is the computer on, and Projectile Committing open?"))
		}
	}
}

/** Gives this page a name of its own, and finds out which others are open: a page takes the unsent words over that one left
 * behind that is closed, and leaves those of an open one alone. The browser lets go of a lock when its page ends. */
async function nameThisPage() {
	const lock = (name: string) => `projectile-committing/page/${name}`
	const name = Array.from(crypto.getRandomValues(new Uint8Array(12)), (byte) => byte.toString(16).padStart(2, "0")).join("")
	let open = new Set<string | undefined>()
	window.phonePage = { name, isOpen: (other) => open.has(lock(other)) }
	// Without locks every other page counts as closed. Then the words of an open one can be there twice, but never get lost.
	if (!navigator.locks) return
	const look = async () => void (open = new Set((await navigator.locks.query()).held?.map((held) => held.name)))
	navigator.locks.request(lock(name), () => new Promise(() => {}))
	await look()
	setInterval(() => look().catch(() => {}), 5000)
}

async function run() {
	const worker = "serviceWorker" in navigator ? navigator.serviceWorker : undefined
	worker?.register(new URL("worker.js", base)).catch((problem) => console.warn("No worker:", problem))

	let state = await look()
	while (state && (!state.phone || state.waits)) {
		if (state.phone) {
			show(element("h1", "Say on the computer that this device is yours"), element("p", "The app there asks whether it is. Then this goes on by itself."), element("p", `It is called “${state.phone}” there.`, { className: "small" }))
			await new Promise((later) => setTimeout(later, 1500))
		} else {
			if (localStorage.getItem(SETTINGS) !== null) await forget()
			await pair()
			window.phoneRemoved = false
		}
		state = await look(state.waits)
	}
	if (state) {
		await askAbout(state.newer)
		const { push } = state
		await offerNotifications(push)
		subscribe(push).catch((problem) => console.warn("Notifications aren't on:", problem))
		localStorage.setItem(SETTINGS, JSON.stringify(await call("GET", "phone/settings")))
	}

	show(element("p", "Loading…", { className: "small" }))
	const app = (await import(new URL("app.js", import.meta.url).href)) as App
	await nameThisPage().catch((problem) => console.warn("Other pages aren't known:", problem))
	await app.default({ module_or_path: new URL("app_bg.wasm", import.meta.url) })
	let rejected = false
	window.opencodeAuthRejected = () => {
		if (rejected) return
		rejected = true
		forget().finally(() => location.reload())
	}
	window.addEventListener("hashchange", () => app.open(location.hash))
	worker?.addEventListener("message", ({ data }) => {
		const { opens } = data as Partial<Note>
		if (opens) app.open(`#${opens}`)
		lookForNewer()
	})
	document.addEventListener("visibilitychange", lookForNewer)
	setInterval(lookForNewer, 60_000)
	window.addEventListener("waits", async (event) => {
		const { known, waits, all } = (event as CustomEvent<{ known: string[]; waits: string[]; all: number }>).detail
		navigator.setAppBadge?.(all).catch(() => {})
		const notes = (await (await worker?.getRegistration(base))?.getNotifications()) ?? []
		for (const note of notes) if (known.some((kind) => note.tag.startsWith(kind)) && !waits.includes(note.tag)) note.close()
	})
	window.addEventListener("runepanic", () => {
		show(element("h1", "The app stopped"), element("p", "Something went wrong in it. Nothing on the computer is lost."), element("button", "Open it again", { onclick: () => location.reload() }))
	})
	app.start(localStorage.getItem(SETTINGS)!, scale())
	ask.hidden = true
}

run().catch((problem) => {
	console.error(problem)
	show(element("h1", "The app didn't start"), element("p", String(problem)), element("button", "Try again", { onclick: () => location.reload() }))
})
