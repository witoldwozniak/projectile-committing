// One call to the tracker. After a crash another program can take its port, so whoever answers proves first that it is the
// tracker, and the token goes out only then, on the same connection (format/README.md, "Finding it and signing in").
// `fetch` can't promise the same connection, so this speaks HTTP itself, as crates/tracker/src/http.rs does.

import { createHmac, randomBytes, timingSafeEqual } from "node:crypto"
import { connect, type Socket } from "node:net"
import { Problem } from "./setup.ts"

/** What tracker.json says. */
export interface Access {
	url: string
	tokens: { agents: string }
	proof: string
}

/** The whole answer of somebody who may be a stranger comes within this time, and is no longer than this. */
const ANSWER_MS = 5000
const LONGEST_PROOF = 10_000
/** 128 random bits, as they are written. With less, a stranger could work out the answer too. */
const LEAST_PROOF = 22
/** The same for the tracker itself. It sends at most a hundred records at once. */
const CALL_MS = 10_000
const LONGEST = 32 * 1024 * 1024

export async function call(access: Access, body: string): Promise<{ status: number; text: string }> {
	const { hostname, port, protocol } = new URL(access.url)
	if (protocol !== "http:" || !["127.0.0.1", "localhost", "[::1]"].includes(hostname)) throw new Problem("tracker.json names an address that isn't on this computer.")
	if (typeof access.proof !== "string" || access.proof.length < LEAST_PROOF) throw new Problem("The proof in tracker.json is missing or too short. The tracker may be an older version, which has to be updated.")
	const token = access.tokens.agents
	if (!/^[\x21-\x7e]+$/.test(token)) throw new Problem("The token in tracker.json can't be sent.")
	const line = new Line(connect({ host: hostname.replace(/^\[|\]$/g, ""), port: Number(port) }))
	try {
		const challenge = randomBytes(32).toString("hex")
		line.send(`GET /v1/health?challenge=${challenge} HTTP/1.1\r\nhost: ${hostname}:${port}\r\n\r\n`)
		const health = await line.answer(LONGEST_PROOF, ANSWER_MS)
		if (health.status !== 200 || !proves(health.text, createHmac("sha256", access.proof).update(`${port}:${challenge}`).digest())) throw new Problem("Another program answers where the work tracker should be. It got nothing from this one.")
		line.send(
			`POST /mcp HTTP/1.1\r\nhost: ${hostname}:${port}\r\nauthorization: Bearer ${token}\r\naccept: application/json, text/event-stream\r\nconnection: close\r\n` +
				`content-type: application/json\r\ncontent-length: ${Buffer.byteLength(body)}\r\n\r\n${body}`,
		)
		return await line.answer(LONGEST, CALL_MS, true)
	} finally {
		line.end()
	}
}

function proves(text: string, wanted: Buffer) {
	try {
		const { proof } = JSON.parse(text) as { proof?: unknown }
		return typeof proof === "string" && /^[0-9a-f]{64}$/.test(proof) && timingSafeEqual(Buffer.from(proof, "hex"), wanted)
	} catch {
		return false
	}
}

const broken = () => new Problem("The work tracker's answer can't be understood.")

class Line {
	#came: Buffer = Buffer.alloc(0)
	#ended = false
	#problem: Error | undefined
	#wake: (() => void) | undefined

	constructor(readonly socket: Socket) {
		const wake = () => this.#wake?.()
		socket.on("data", (piece: Buffer) => {
			this.#came = Buffer.concat([this.#came, piece])
			// Nobody reads it faster than it is looked at.
			socket.pause()
			wake()
		})
		socket.on("end", () => ((this.#ended = true), wake()))
		socket.on("close", () => ((this.#ended = true), wake()))
		socket.on("error", (problem) => ((this.#problem = problem), wake()))
	}

	send(text: string) {
		this.socket.write(text)
	}

	end() {
		this.socket.destroy()
	}

	/** The next answer, whole. It is at most `most` bytes long with its head, and here after `limit` ms. The `last` one on
	 * the connection can also come in chunks, or end with the connection. */
	async answer(most: number, limit: number, last = false): Promise<{ status: number; text: string }> {
		const until = Date.now() + limit
		const more = async () => {
			if (this.#problem) throw new Problem(`The work tracker can't be reached: ${(this.#problem as NodeJS.ErrnoException).code ?? this.#problem.message}.`)
			if (this.#ended || this.#came.length > most) throw broken()
			const left = until - Date.now()
			if (left <= 0) throw new Problem("The work tracker takes too long to answer.")
			const woken = Promise.withResolvers<void>()
			this.#wake = woken.resolve
			const timer = setTimeout(woken.resolve, left)
			this.socket.resume()
			await woken.promise
			clearTimeout(timer)
		}
		let end: number
		while ((end = this.#came.indexOf("\r\n\r\n")) < 0) await more()
		const head = this.#came.subarray(0, end).toString("latin1")
		const status = Number(/^HTTP\/1\.1 (\d{3})( |\r|$)/.exec(head)?.[1])
		// One without a length would never leave the connection to the next call.
		const length = Number(/\r\ncontent-length: *(\d+) *(\r|$)/i.exec(head)?.[1])
		if (last && !Number.isNaN(status) && Number.isNaN(length)) {
			const chunked = /\r\ntransfer-encoding: *chunked *(\r|$)/i.test(head)
			for (;;) {
				const body = this.#came.subarray(end + 4)
				const whole = chunked ? joined(body) : this.#ended ? body : undefined
				if (whole) return { status, text: whole.toString("utf8") }
				await more()
			}
		}
		if (Number.isNaN(status) || Number.isNaN(length) || end + 4 + length > most) throw broken()
		while (this.#came.length < end + 4 + length) await more()
		const text = this.#came.subarray(end + 4, end + 4 + length).toString("utf8")
		this.#came = this.#came.subarray(end + 4 + length)
		return { status, text }
	}
}

/** The body out of its chunks, or `undefined` while some are missing. */
function joined(body: Buffer): Buffer | undefined {
	const pieces: Buffer[] = []
	for (let at = 0; ; ) {
		const end = body.indexOf("\r\n", at)
		if (end < 0) return undefined
		const size = /^([0-9a-f]+) *(;|$)/i.exec(body.subarray(at, end).toString("latin1"))?.[1]
		if (size === undefined) throw broken()
		const length = Number.parseInt(size, 16)
		if (length === 0) return Buffer.concat(pieces)
		if (body.length < end + 2 + length + 2) return undefined
		pieces.push(body.subarray(end + 2, end + 2 + length))
		at = end + 2 + length + 2
	}
}
