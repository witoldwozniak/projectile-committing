import { expect, test } from "bun:test"
import { connect, createServer, type AddressInfo } from "node:net"
import { testPort } from "./test-port.ts"

test("a test's server never gets a port that a connection can have", async () => {
	const other = createServer().listen(0, "127.0.0.1")
	await new Promise((done) => other.on("listening", done))
	const connection = connect((other.address() as AddressInfo).port, "127.0.0.1")
	await new Promise((done) => connection.on("connect", done))
	expect(await testPort(() => 0.999_999)).toBeLessThan(connection.localPort!)
	connection.destroy()
	other.close()
})

test("a port that somebody has is passed over", async () => {
	const first = await testPort()
	const server = createServer().listen(first, "127.0.0.1")
	await new Promise((done) => server.on("listening", done))
	const range = Number((await Bun.file("/proc/sys/net/ipv4/ip_local_port_range").text()).split(/\s/)[0]) - 10_000
	const picks = [(first - 10_000 + 0.5) / range, 0.5]
	expect(await testPort(() => picks.shift() ?? 0.25)).not.toBe(first)
	expect(picks.length).toBeLessThan(2)
	server.close()
})
