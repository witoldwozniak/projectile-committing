// Runs in the phone's browser beside the page: it keeps the page's own files, so the app opens without a connection, and
// shows notifications. Nothing that the computer answers is kept here.

/// <reference lib="webworker" />

/** What `crates/phone-server/src/notes.rs` sends. */
export interface Note {
	/** What it is about. A new one about the same takes the old one's place. */
	about: string
	title: string
	text: string
	/** The place in the app that a touch opens (`crates/phone/src/link.rs`). */
	opens: string
}

declare const self: ServiceWorkerGlobalScope
/** Put in by `build.ts`: the folder of this version, and the files in it that the app needs. */
declare const BUILD: string
declare const FILES: string[]

const scope = new URL(self.registration.scope)
const OURS = `projectile-committing ${scope.pathname} `
const CACHE = OURS + BUILD
const index = new URL("./", scope).href
/** How long to wait for the computer before the page that is kept is opened. */
const PATIENCE = 3000

self.addEventListener("install", (event) => {
	const all = FILES.map((file) => new Request(new URL(file, scope), { cache: "reload" }))
	event.waitUntil(
		caches
			.open(CACHE)
			.then((cache) => cache.addAll([new Request(index, { cache: "reload" }), ...all]))
			.then(() => self.skipWaiting()),
	)
})

self.addEventListener("activate", (event) => {
	const old = (name: string) => name.startsWith(OURS) && name !== CACHE
	event.waitUntil(
		caches
			.keys()
			.then((names) => Promise.all(names.filter(old).map((name) => caches.delete(name))))
			.then(() => self.clients.claim()),
	)
})

/** The page itself always comes from the computer when it answers: a server in front may want a sign-in first, and there
 * may be a new version. */
async function page(request: Request): Promise<Response> {
	const kept = () => caches.match(index)
	try {
		const answer = await Promise.race([
			fetch(request),
			new Promise<undefined>((late) => setTimeout(() => late(undefined), PATIENCE)),
		])
		if (answer && answer.status < 500) return answer
		return (await kept()) ?? answer ?? (await fetch(request))
	} catch (problem) {
		const found = await kept()
		if (!found) throw problem
		return found
	}
}

self.addEventListener("fetch", (event) => {
	const { request } = event
	if (request.method !== "GET" || !request.url.startsWith(scope.href)) return
	if (request.mode === "navigate") return event.respondWith(page(request))
	// Those that are kept belong to this version. All else is the app's own business.
	if (FILES.some((file) => request.url === new URL(file, scope).href)) {
		event.respondWith(caches.match(request.url).then((found) => found ?? fetch(request)))
	}
})

self.addEventListener("push", (event) => {
	const { about, title, text, opens } = event.data!.json() as Note
	const icon = new URL("icon-192.png", scope).href
	const tell = async () => {
		await self.registration.showNotification(title, { body: text, tag: about, icon, data: { opens } })
		// An open page asks about the other phone at once.
		if (about.startsWith("paired/")) for (const page of await self.clients.matchAll({ type: "window" })) page.postMessage({})
	}
	event.waitUntil(tell())
})

self.addEventListener("notificationclick", (event) => {
	event.notification.close()
	const { opens } = event.notification.data as Pick<Note, "opens">
	const open = async () => {
		const pages = await self.clients.matchAll({ type: "window", includeUncontrolled: true })
		const page = pages.find((page) => page.url.startsWith(scope.href))
		if (!page) return self.clients.openWindow(`${index}#${opens}`)
		page.postMessage({ opens })
		return page.focus()
	}
	event.waitUntil(open())
})
