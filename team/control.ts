// One team runs at a time. Starting it again asks the running one, through a socket that only this user can open.

import { chmodSync, closeSync, openSync, rmSync } from "node:fs"
import { createServer, Socket, type Server } from "node:net"
import { basename, dirname } from "node:path"
import { Problem } from "./problem.ts"

export type Request =
	/** `token` lets the desktop bring the new window to the front. */
	{ kind: "open"; fresh: boolean; token?: string }
	/** `asks`: not before the user says yes, when something is at work. */
	| { kind: "stop"; asks?: boolean; token?: string }
	/** The team has given up on OpenCode's server: try again, or show `why`. The program that delivers asks it for the user. */
	| { kind: "again" | "why" }
	/** Proton Pass is asked again for what the agents sign in with (`tokens.ts`). Nothing else can be said with it, and nothing comes back. */
	| { kind: "tokens" }
	/** The team stops and asked its windows to close, and the user keeps the one with this process open (`crates/app/src/team.rs`). */
	| { kind: "stays"; window: number }
	/** The app starts anew once all its windows have closed. The one with this process asked the user already about what runs. When
	 * another one stays open, it reads `goes on` where it is asked to close. */
	| { kind: "restart"; window: number }

/** Asks for the {@link Work}. */
const WORKS = { kind: "works" } as const

/** The window with this process asks whether the team, and all that runs in terminals, ends once it is closed
 * (`crates/app/src/team.rs`). */
type Ends = { kind: "ends"; window: number }
/** Asks whether the team is stopping, which can take long: its windows may ask the user something first. */
const STOPS = { kind: "stops" } as const
type Question = typeof WORKS | typeof STOPS | Ends

/** Whether agents, or the commands that they left running, are at work. */
export type Work = "works" | "rests" | "unknown"

/** How long a start waits for a team that is just stopping. */
const PATIENCE_MS = 30_000

/** How long the running team may take for an answer. For whether agents work, it asks the server first, which may take long. */
const ANSWERS_MS = 5000
const WORKS_MS = 25_000
/** For whether it is stopping, which it knows at once. */
const STOPS_MS = 1000
/** What each question may take. The others are {@link ANSWERS_MS}. */
const LIMITS: Partial<Record<string, number>> = { works: WORKS_MS, stops: STOPS_MS }

/** The system takes no longer path for a socket, in bytes. */
const LONGEST = 107

/** Where the socket at `path` is reached. With a long home folder, that is through its folder, opened (`crates/sockets`). `close` it
 * once the socket isn't needed any more. */
export function place(path: string) {
	if (Buffer.byteLength(path) <= LONGEST) return { near: path, close() {} }
	const folder = openSync(dirname(path), "r")
	return { near: `/proc/self/fd/${folder}/${basename(path)}`, close: () => closeSync(folder) }
}

/** Hands the request to the running team. False when none is running. */
export async function send(path: string, request: Request): Promise<boolean> {
	const says = await ask(path, request)
	if (says !== undefined && says !== "ok\n") throw new Error("The running team didn't take the request.")
	return says !== undefined
}

/** What the running team is at. Nothing when none is running. A team from before this question refuses it, or takes it for
 * another one. */
export async function works(path: string): Promise<Work | undefined> {
	const says = await ask(path, WORKS)
	if (says === undefined) return undefined
	return says === "works\n" || says === "rests\n" ? (says.trim() as Work) : "unknown"
}

/** What the running team says to the request. Nothing when none is running. */
function ask(path: string, request: Request | Question): Promise<string | undefined> {
	return new Promise((resolve, reject) => {
		const { near, close } = place(path)
		const socket = new Socket()
		let answer = ""
		let over = false
		/** Once, because the number of the folder that `close` closes can mean another file after that. */
		const finish = (settle: () => void) => {
			if (over) return
			over = true
			clearTimeout(late)
			socket.destroy()
			close()
			settle()
		}
		// Not the socket's own limit, nor only its end: when the team hangs up before it is written to, Bun 1.3 says neither.
		const late = setTimeout(
			() => finish(() => reject(new Problem("The app is open already, but it doesn't answer. Wait a moment, then try again. If that doesn't help, sign out of your desktop and in again, which ends it. What is saved stays."))),
			LIMITS[request.kind] ?? ANSWERS_MS,
		)
		socket.on("connect", () => socket.write(`${JSON.stringify(request)}\n`))
		socket.on("data", (data) => (answer += data))
		socket.on("error", (problem: NodeJS.ErrnoException) => {
			// No socket, or one that a crash left behind.
			const nobody = problem.code === "ENOENT" || problem.code === "ECONNREFUSED"
			finish(() => (nobody ? resolve(undefined) : reject(problem)))
		})
		for (const end of ["end", "close"]) socket.on(end, () => finish(() => resolve(answer)))
		// Last, because Bun 1.3 can report a missing socket at once.
		socket.connect(near)
	})
}

export interface Claim {
	/** Takes no more requests. Later starts wait. */
	close(): void
	/** Lets the next team run. The end of the process does that too, however it ends. */
	release(): void
}

/** Makes this the running team, which takes the requests of later starts. When another team is running, that one gets
 * `request` and this returns nothing. */
export async function claim(path: string, request: Request, take: (request: Request) => void, works: () => Promise<Work> = async () => "unknown", ends: (window: number) => boolean = () => true, stops: () => boolean = () => true): Promise<Claim | undefined> {
	const end = Date.now() + PATIENCE_MS
	while (Date.now() < end) {
		if (await send(path, request)) return undefined
		const held = await hold(teamName(path))
		if (held) {
			const { near, close } = place(path)
			try {
				// Whatever is there belongs to a team that has ended.
				rmSync(path, { force: true })
				const server = await listen(createServer((socket) => answer(socket, take, works, ends, stops)), near)
				chmodSync(path, 0o600)
				// The end removes the socket by the name that it was opened with.
				server.on("close", close)
				return { close: () => void server.close(), release: () => void held.close() }
			} catch (problem) {
				// The user may try it again, and this process would be in its own way.
				close()
				held.close()
				throw problem
			}
		}
		// The other team is about to listen, or it's stopping.
		await Bun.sleep(50)
	}
	throw new Problem("The last team is still stopping. Try again in a moment. If that doesn't help, signing out of the desktop ends it.")
}

/** Whether the team that took a stop still waits for its windows. Nothing when it doesn't say: once it takes no more requests, it can
 * still be reached until it has ended, and that is no fault. */
async function stopping(path: string) {
	const says = await ask(path, STOPS).catch(() => undefined)
	return says === "yes\n" ? true : says === "no\n" ? false : undefined
}

/** Whether the team that was asked to stop still waits for its windows after this long. */
export async function asksFor(path: string, ms: number) {
	for (const end = Date.now() + ms; Date.now() < end; await Bun.sleep(50)) if (!(await stopping(path))) return false
	return true
}

/** Waits until the team that was asked to stop has ended. As long as a window asks the user something, that is up to them. */
export async function ended(path: string) {
	let end = Date.now() + PATIENCE_MS
	let said = Date.now() + 1500
	while (await busy(path)) {
		const stops = await stopping(path)
		if (stops === false) throw new Problem("The app stays open, because you kept one of its windows. Close them, then try again.")
		if (stops) end = Date.now() + PATIENCE_MS
		if (stops && Date.now() >= said) {
			console.log("A window of the app asks before it closes. Answer there.")
			said = Infinity
		}
		if (Date.now() >= end) throw new Problem("The team is still stopping. Try again in a moment. If that doesn't help, signing out of the desktop ends it.")
		await Bun.sleep(50)
	}
}

/** Whether a team runs that takes no requests, because it's just starting or stopping. */
export async function busy(path: string) {
	const held = await hold(teamName(path))
	held?.close()
	return held === undefined
}

/** The name that the team with the socket `path` holds as long as it runs. */
export const teamName = (path: string) => `projectile-committing-${Bun.hash(path).toString(36)}`

/** Holds `name`, unless another process does. Linux drops such a name with its process, while a file would stay after a
 * crash. */
export async function hold(name: string): Promise<Server | undefined> {
	try {
		return await listen(createServer(), `\0${name}`)
	} catch (problem) {
		if ((problem as NodeJS.ErrnoException).code === "EADDRINUSE") return undefined
		throw problem
	}
}

function listen(server: Server, name: string): Promise<Server> {
	return new Promise((resolve, reject) => {
		server.on("error", reject)
		server.listen(name, () => resolve(server))
	})
}

/** Throws when it is something else. */
function read(text: string): Request | Question {
	const given = JSON.parse(text) as Partial<Record<"kind" | "fresh" | "token" | "window" | "asks", unknown>> | null
	if (given?.kind === "works") return WORKS
	const { kind, fresh, token, window, asks } = given ?? {}
	const isToken = token === undefined || typeof token === "string"
	if (kind === "stop" && isToken && (asks === undefined || typeof asks === "boolean")) return { kind, asks, token }
	if (kind === "again" || kind === "why" || kind === "tokens") return { kind }
	if (kind === "stops") return STOPS
	if ((kind === "stays" || kind === "restart") && typeof window === "number") return { kind, window }
	if (kind === "ends" && typeof window === "number") return { kind, window }
	if (kind === "open" && typeof fresh === "boolean" && isToken) return { kind, fresh, token }
	throw new Error("it asks neither for a window, nor for a stop, nor for whether there is work, nor for whether it ends, nor for the server, nor for the tokens")
}

function answer(socket: Socket, take: (request: Request) => void, works: () => Promise<Work>, ends: (window: number) => boolean, stops: () => boolean) {
	let text = ""
	socket.on("error", (problem) => console.error(problem))
	socket.on("data", (data) => {
		text += data
		if (!text.endsWith("\n")) return
		let request: Request | Question
		try {
			request = read(text)
		} catch (problem) {
			// Whoever asked hears that it wasn't taken, and the team goes on.
			console.error(`A request that can't be read: ${problem}`)
			socket.destroy()
			return
		}
		if (request.kind === "works") {
			// Without an answer it isn't known, too.
			works().then((says) => socket.end(`${says}\n`), () => socket.destroy())
			return
		}
		if (request.kind === "ends") {
			socket.end(ends(request.window) ? "yes\n" : "no\n")
			return
		}
		if (request.kind === "stops") {
			socket.end(stops() ? "yes\n" : "no\n")
			return
		}
		take(request)
		socket.end("ok\n")
	})
}
