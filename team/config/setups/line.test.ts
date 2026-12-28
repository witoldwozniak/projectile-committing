// Nobody but the tracker gets a token.

import { afterEach, expect, test } from "bun:test"
import { createHmac } from "node:crypto"
import { readFileSync } from "node:fs"
import { createServer, type Server, type Socket } from "node:net"
import { join } from "node:path"
import { call } from "./line.ts"

const example = (name: string) => JSON.parse(readFileSync(join(import.meta.dir, "../../../format/tracker", name), "utf8"))
const { file: access } = example("access.json")
const servers: Server[] = []
afterEach(() => servers.splice(0).forEach((server) => server.close()))

/** Whoever is at the address. `answers` gets each call, and writes what it likes. Returns what was heard. */
async function at(answers: (call: string, socket: Socket, port: number) => void) {
	const heard: string[] = []
	const server = createServer((socket) => {
		socket.on("error", () => {})
		socket.on("data", (data) => {
			heard.push(data.toString())
			answers(data.toString(), socket, (server.address() as { port: number }).port)
		})
	})
	servers.push(server)
	await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready))
	return { heard, access: { ...access, url: `http://127.0.0.1:${(server.address() as { port: number }).port}` } }
}

const answer = (body: string) => `HTTP/1.1 200 OK\r\nContent-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`
const proof = (call: string, port: number, key = access.proof) => JSON.stringify({ proof: createHmac("sha256", key).update(`${port}:${/challenge=(\w+)/.exec(call)?.[1]}`).digest("hex") })

test("the proof is that of the example", () => {
	const { request, response } = example("health-proof.json")
	expect(proof(request.path, 4098)).toBe(JSON.stringify({ proof: response.body.proof }))
})

test("the tracker gets the token once it proved itself, on the same connection", async () => {
	const { heard, access } = await at((call, socket, port) => {
		if (call.startsWith("GET")) return void socket.write(answer(proof(call, port)))
		// In pieces, and with letters that are longer than one byte.
		const whole = Buffer.from(answer('{"lamp":"żółta"}'))
		socket.write(whole.subarray(0, 30))
		setTimeout(() => socket.end(whole.subarray(30)), 20)
	})
	expect(await call(access, '{"ą":1}')).toEqual({ status: 200, text: '{"lamp":"żółta"}' })
	expect(heard.length).toBe(2)
	expect(heard[0]).toMatch(/^GET \/v1\/health\?challenge=[0-9a-f]{64} HTTP/)
	expect(heard[0]).not.toContain("agents-token")
	expect(heard[1]).toContain("Bearer agents-token")
	expect(heard[1]).toEndWith('content-length: 8\r\n\r\n{"ą":1}')
	expect(heard.join("")).not.toContain(access.proof)
})

test("the answer after the proof can come in chunks, or end with the connection", async () => {
	for (const body of ["Transfer-Encoding: chunked\r\n\r\n5\r\n{\"a\":\r\n2;x=y\r\n1}\r\n0\r\n\r\n", '\r\n{"a":1}'].map((rest) => (rest.startsWith("T") ? rest : `X: y\r\n${rest}`))) {
		const { access } = await at((call, socket, port) => {
			if (call.startsWith("GET")) return void socket.write(answer(proof(call, port)))
			socket.write(`HTTP/1.1 200 OK\r\n${body.slice(0, 40)}`)
			setTimeout(() => socket.end(body.slice(40)), 20)
		})
		expect((await call(access, "{}")).text).toBe('{"a":1}')
	}
	const { access } = await at((call, socket, port) => void (call.startsWith("GET") ? socket.write(answer(proof(call, port))) : socket.end('HTTP/1.1 200 OK\r\nContent-Length: 90\r\n\r\n{"a"')))
	await expect(call(access, "{}")).rejects.toThrow("can't be understood")
})

test("a stranger gets nothing", async () => {
	const strangers: Record<string, (call: string, port: number) => string> = {
		"another key": (call, port) => answer(proof(call, port, "another-key-that-is-long-enough")),
		"another port": (call, port) => answer(proof(call, port + 1)),
		"no proof": () => answer('{"program":"projectile-committing-tracker"}'),
		"no JSON": () => answer("hello"),
		"an answer without a length": (call, port) => `HTTP/1.1 200 OK\r\n\r\n${proof(call, port)}`,
		"an answer that is too long": () => answer("x".repeat(20_000)),
		"a head without an end": () => `HTTP/1.1 200 OK\r\nx: ${"x".repeat(20_000)}`,
		"a proof with an error": (call, port) => answer(proof(call, port)).replace("200", "500"),
	}
	for (const [who, says] of Object.entries(strangers)) {
		const { heard, access } = await at((call, socket, port) => void socket.write(says(call, port)))
		const said = await call(access, "{}").then(() => "it was sent", (problem: Error) => problem.message)
		expect([who, said]).toEqual([who, expect.stringMatching(/Another program answers|can't be understood/)])
		expect([who, heard.length, heard.join("").includes("agents-token")]).toEqual([who, 1, false])
	}
	await expect(call({ ...access, proof: "short" }, "{}")).rejects.toThrow("missing or too short")
	await expect(call({ ...access, url: "http://example.com:80" }, "{}")).rejects.toThrow("isn't on this computer")
	await expect(call({ ...access, url: "http://127.0.0.1:9" }, "{}")).rejects.toThrow("can't be reached")
})

test("a stranger who says a little now and then doesn't hold it up", async () => {
	const { heard, access } = await at((_, socket) => {
		const timer = setInterval(() => socket.write("H"), 200)
		socket.on("close", () => clearInterval(timer))
	})
	const started = Date.now()
	await expect(call(access, "{}")).rejects.toThrow("takes too long")
	expect(Date.now() - started).toBeLessThan(7000)
	expect(heard.length).toBe(1)
}, 15_000)
