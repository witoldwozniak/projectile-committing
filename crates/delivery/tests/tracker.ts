// Stands in for the tracker (format/README.md), as far as the tests need it. It is started like the real one, with the data
// folder, and keeps every change in a file there before it says that it has it.

import { createHmac } from "node:crypto"
import { appendFileSync, existsSync, fsyncSync, openSync, readFileSync, writeSync } from "node:fs"
import { join } from "node:path"

const folder = process.argv[2]!
const { url, tokens, proof } = JSON.parse(readFileSync(join(folder, "tracker.json"), "utf8"))
const file = join(folder, "stand-in-tracker.jsonl")

interface Change {
	revision: number
	id: string
	record: any
}

const changes: Change[] = existsSync(file)
	? readFileSync(file, "utf8")
			.split("\n")
			.filter((line) => line.endsWith("}"))
			.map((line) => JSON.parse(line))
	: []
appendFileSync(file, "")
const disk = openSync(file, "a")
const readers = new Set<(change: Change) => void>()

function add(id: string, make: (revision: number) => any) {
	const revision = (changes.at(-1)?.revision ?? 0) + 1
	const change = { revision, id, record: make(revision) }
	writeSync(disk, `${JSON.stringify(change)}\n`)
	fsyncSync(disk)
	changes.push(change)
	for (const reader of readers) reader(change)
	return change.record
}

const records = () => [...new Map(changes.map((change) => [change.id, change.record])).values()].filter(Boolean)

function save(id: string, by: unknown, { revision, kind, fields }: any) {
	const known = records().find((record) => record.id === id)
	if ((known?.revision ?? 0) !== revision) return Response.json({ error: "conflict", message: "changed", record: known ?? null }, { status: 409 })
	const mark = { by, at: Date.now() }
	return Response.json(add(id, (revision) => ({ id, revision, made: known?.made ?? mark, changed: mark, kind, fields })))
}

const random = () => crypto.randomUUID().replaceAll("-", "")

Bun.serve({
	hostname: "127.0.0.1",
	port: Number(new URL(url).port),
	idleTimeout: 60,
	async fetch(request) {
		const { pathname, searchParams } = new URL(request.url)
		const token = request.headers.get("authorization")?.replace("Bearer ", "")
		if (pathname === "/v1/health") {
			const challenge = searchParams.get("challenge")
			const answer = { program: "projectile-committing-tracker", format: 1, history: "history_1" }
			if (challenge === null) return Response.json(answer)
			const proven = createHmac("sha256", proof).update(`${new URL(url).port}:${challenge}`).digest("hex")
			return Response.json({ ...answer, proof: proven })
		}
		if (pathname === "/mcp") {
			if (token !== tokens.agents) return new Response("no", { status: 401 })
			const call: any = await request.json()
			// OpenCode's own connection begins with these. The rest is a call of a tool.
			const answer = (result: object) => Response.json({ jsonrpc: "2.0", id: call.id, result })
			if (call.method === "initialize")
				return answer({ protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "stand-in", version: "1" } })
			if (call.method === "tools/list") return answer({ tools: [{ name: "save", description: "Saves", inputSchema: { type: "object" } }] })
			if (call.method.startsWith("notifications/")) return new Response(null, { status: 202 })
			if (call.method !== "tools/call") return Response.json({ jsonrpc: "2.0", id: call.id ?? null, error: { code: -32601, message: "no" } })
			const session = call.params._meta?.["ai.opencode/sessionID"]
			const { kind, fields } = call.params.arguments
			const saved = await save(`${kind}_${random()}`, { agent: session }, { revision: 0, kind, fields }).text()
			return Response.json({ jsonrpc: "2.0", id: call.id, result: { content: [{ type: "text", text: saved }] } })
		}
		const by = token === tokens.window ? "user" : token === tokens.delivery ? { program: "delivery" } : undefined
		if (!by) return Response.json({ error: "signed_out", message: "no" }, { status: 401 })
		if (pathname === "/v1/records") return Response.json({ history: "history_1", revision: changes.at(-1)?.revision ?? 0, records: records() })
		if (pathname === "/v1/changes") {
			const after = Number(searchParams.get("after"))
			let reader: (change: Change) => void
			const stream = new ReadableStream({
				start(controller) {
					reader = (change) => controller.enqueue(`id: ${change.revision}\nevent: change\ndata: ${JSON.stringify(change)}\n\n`)
					for (const change of changes) if (change.revision > after) reader(change)
					readers.add(reader)
				},
				cancel: () => void readers.delete(reader),
			})
			return new Response(stream.pipeThrough(new TextEncoderStream() as any), { headers: { "content-type": "text/event-stream" } })
		}
		const id = pathname.slice("/v1/records/".length)
		if (request.method === "PUT") return save(id, by, await request.json())
		const known = records().find((record) => record.id === id)
		if (known && known.revision !== Number(searchParams.get("revision"))) return Response.json({ error: "conflict", message: "changed", record: known }, { status: 409 })
		if (known) add(id, () => null)
		return new Response(null, { status: 204 })
	},
})
