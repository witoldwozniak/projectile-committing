// The port for a server that a test starts, and what to do when somebody else gets it first.

import { readFileSync } from "node:fs"
import { createServer } from "node:net"

const LOWEST = 10_000

/** A port that nobody has. It is below those that Linux gives to outgoing connections: any connection may get one of them
 * at any moment and keeps it for a minute after it ends, and a server can't start on it meanwhile. */
export async function testPort(pick = Math.random): Promise<number> {
	const taken = Number(readFileSync("/proc/sys/net/ipv4/ip_local_port_range", "utf8").split(/\s/)[0])
	if (!(taken > LOWEST)) throw new Error(`Linux gives out ports from ${taken}, so none is left for the tests.`)
	for (let tries = 0; tries < 100; tries++) {
		const port = LOWEST + Math.floor(pick() * (taken - LOWEST))
		if (await isFree(port)) return port
	}
	throw new Error("No free port was found.")
}

function isFree(port: number): Promise<boolean> {
	return new Promise((resolve, reject) => {
		const server = createServer()
		server.on("error", (problem: NodeJS.ErrnoException) => (problem.code === "EADDRINUSE" ? resolve(false) : reject(problem)))
		server.listen(port, "127.0.0.1", () => server.close(() => resolve(true)))
	})
}

class Taken extends Error {}

/** Throws when a server that a test waits for has ended, so that nobody waits for it in vain. `log` is what it wrote. */
export function mustRun({ exitCode, signalCode }: Pick<Bun.Subprocess, "exitCode" | "signalCode">, port: number, log: () => string) {
	if (exitCode === null && signalCode === null) return
	const said = log()
	throw new (said.includes(`Is port ${port} in use?`) ? Taken : Error)(`The server ended by itself, with ${exitCode ?? signalCode}:\n${said.slice(-3000)}`)
}

const TRIES = 5

/** Starts a server on a port that nobody has, and on another one when somebody took it before the server did. `start` waits for
 * the server with `mustRun`. */
export async function onFreePort<T>(start: (port: number) => Promise<T>, pick: () => Promise<number> = testPort): Promise<T> {
	for (let tries = 1; ; tries++)
		try {
			return await start(await pick())
		} catch (problem) {
			if (!(problem instanceof Taken) || tries === TRIES) throw problem
		}
}
