import { expect, test } from "bun:test"
import { connect, createServer, type AddressInfo } from "node:net"
import { mustRun, onFreePort, testPort } from "./test-port.ts"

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

/** What OpenCode does: it says that the port is taken and ends, or it runs. */
const server = (port: number, taken: boolean) => ({ exitCode: taken ? 1 : null, signalCode: null, log: () => (taken ? `ServeError: Error: Failed to start server. Is port ${port} in use?` : "") })

test("a port that somebody took meanwhile is stepped around, a few times", async () => {
	const ports = [20_001, 20_002, 20_003]
	const tried: number[] = []
	const start = (takenBelow: number) => async (port: number) => {
		tried.push(port)
		const { log, ...process } = server(port, port < takenBelow)
		mustRun(process, port, log)
		return port
	}
	expect(await onFreePort(start(20_003), async () => ports[tried.length]!)).toBe(20_003)
	expect(tried).toEqual(ports)
	tried.length = 0
	expect(onFreePort(start(99_999), async () => 20_001)).rejects.toThrow("Is port 20001 in use")
	await Bun.sleep(5)
	expect(tried.length).toBe(5)
})

test("a server that ended for another reason isn't started again, and that is said at once", async () => {
	let starts = 0
	const start = async (port: number) => {
		starts++
		mustRun({ exitCode: 3, signalCode: null }, port, () => `Is port ${port + 1} in use? The settings are wrong.`)
	}
	expect(onFreePort(start)).rejects.toThrow(/ended by itself, with 3[^]*The settings are wrong/)
	await Bun.sleep(300)
	expect(starts).toBe(1)
	expect(() => mustRun({ exitCode: null, signalCode: "SIGKILL" }, 1, () => "")).toThrow("SIGKILL")
	expect(mustRun({ exitCode: null, signalCode: null }, 1, () => "Is port 1 in use?")).toBeUndefined()
})
