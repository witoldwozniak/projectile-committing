// One team runs at a time. Starting it again asks the running one, through a socket that only this user can open.

import { chmodSync, rmSync } from "node:fs"
import { createServer, Socket, type Server } from "node:net"
import { Problem } from "./problem.ts"

export type Request =
	/** `token` lets the desktop bring the new window to the front. */
	{ kind: "open"; fresh: boolean; token?: string } | { kind: "stop" }

/** Asks whether agents, or the commands that they left running, are at work. */
const WORKS = { kind: "works" }
type Says = "ok" | "works" | "rests"

/** How long a start waits for a team that is just stopping. */
const PATIENCE_MS = 30_000

/** Hands the request to the running team. False when none is running. */
export async function send(path: string, request: Request): Promise<boolean> {
	return (await ask(path, request)) !== undefined
}

/** Whether the running team is at work. Nothing when none is running. */
export async function works(path: string) {
	const says = await ask(path, WORKS)
	return says && says !== "rests"
}

/** What the running team says to the request. Nothing when none is running. */
function ask(path: string, request: Request | typeof WORKS): Promise<Says | undefined> {
	return new Promise((resolve, reject) => {
		const socket = new Socket()
		let answer = ""
		socket.on("connect", () => socket.write(`${JSON.stringify(request)}\n`))
		socket.on("data", (data) => (answer += data))
		socket.on("error", (problem: NodeJS.ErrnoException) => {
			// No socket, or one that a crash left behind.
			if (problem.code === "ENOENT" || problem.code === "ECONNREFUSED") resolve(undefined)
			else reject(problem)
		})
		socket.on("close", () => {
			const says = (["ok", "works", "rests"] as const).find((says) => answer === `${says}\n`)
			if (says) resolve(says)
			else reject(new Error("The running team didn't take the request."))
		})
		// Last, because Bun 1.3 can report a missing socket at once.
		socket.connect(path)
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
export async function claim(path: string, request: Request, take: (request: Request) => void, works = async () => false): Promise<Claim | undefined> {
	const end = Date.now() + PATIENCE_MS
	while (Date.now() < end) {
		if (await send(path, request)) return undefined
		const held = await hold(nameOf(path))
		if (held) {
			// Whatever is there belongs to a team that has ended.
			rmSync(path, { force: true })
			const server = await listen(createServer((socket) => answer(socket, take, works)), path)
			chmodSync(path, 0o600)
			return { close: () => void server.close(), release: () => void held.close() }
		}
		// The other team is about to listen, or it's stopping.
		await Bun.sleep(50)
	}
	throw new Problem("The last team is still stopping. Try again in a moment. If that doesn't help, signing out of the desktop ends it.")
}

/** Waits until the team that was asked to stop has ended. */
export async function ended(path: string) {
	const end = Date.now() + PATIENCE_MS
	while (await busy(path)) {
		if (Date.now() >= end) throw new Problem("The team is still stopping. Try again in a moment. If that doesn't help, signing out of the desktop ends it.")
		await Bun.sleep(50)
	}
}

/** Whether a team runs that takes no requests, because it's just starting or stopping. */
export async function busy(path: string) {
	const held = await hold(nameOf(path))
	held?.close()
	return held === undefined
}

const nameOf = (path: string) => `projectile-committing-${Bun.hash(path).toString(36)}`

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

function answer(socket: Socket, take: (request: Request) => void, works: () => Promise<boolean>) {
	let text = ""
	socket.on("error", (problem) => console.error(problem))
	socket.on("data", (data) => {
		text += data
		if (!text.endsWith("\n")) return
		let request: Request | typeof WORKS
		try {
			request = JSON.parse(text)
		} catch (problem) {
			// Whoever asked hears that it wasn't taken, and the team goes on.
			console.error(`A request that can't be read: ${problem}`)
			socket.destroy()
			return
		}
		if (request.kind === "works") return void works().then((works) => socket.end(works ? "works\n" : "rests\n"))
		take(request as Request)
		socket.end("ok\n")
	})
}
