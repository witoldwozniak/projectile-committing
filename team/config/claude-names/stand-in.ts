#!/usr/bin/env bun
// Stands in for Claude Code in tests: it says its version and its models as the real one does, updates itself to what is in its
// folder, and answers what OpenCode asks before a chat. It talks to nobody.

import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { createInterface } from "node:readline"

/** A turn that says something once the test lets it (`go` in the folder). With `away` there, no service can be reached. Then it says
 * what the real one says after ten tries of its own. */
async function answers(session_id: string, replies: string) {
	const say = (message: object) => console.log(JSON.stringify({ session_id, uuid: crypto.randomUUID(), parent_tool_use_id: null, ...message }))
	const usage = { input_tokens: 1, output_tokens: 1 }
	const text = "The lamp is lit."
	say({ type: "system", subtype: "init", claude_code_version: version, model: "lamp", tools: [], mcp_servers: [{ name: "opencode", status: "connected" }], cwd: process.cwd() })
	appendFileSync(join(folder, "ran"), `answers ${replies}\n`)
	while (!existsSync(join(folder, "go"))) await Bun.sleep(20)
	if (existsSync(join(folder, "away"))) {
		const gone = "API Error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)"
		say({ type: "assistant", error: "unknown", message: { id: "msg_1", type: "message", role: "assistant", model: "<synthetic>", content: [{ type: "text", text: gone }], usage, stop_reason: "stop_sequence" } })
		say({ type: "result", subtype: "success", is_error: true, api_error_status: null, result: gone, num_turns: 1, duration_ms: 1, duration_api_ms: 0, total_cost_usd: 0, usage, modelUsage: {} })
		return
	}
	const event = (event: object) => say({ type: "stream_event", event })
	event({ type: "message_start", message: { id: "msg_1", type: "message", role: "assistant", model: "lamp", content: [], usage } })
	event({ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } })
	event({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text } })
	event({ type: "content_block_stop", index: 0 })
	event({ type: "message_delta", delta: { stop_reason: "end_turn" }, usage })
	event({ type: "message_stop" })
	say({ type: "assistant", message: { id: "msg_1", type: "message", role: "assistant", model: "lamp", content: [{ type: "text", text }], usage } })
	say({ type: "result", subtype: "success", is_error: false, result: text, num_turns: 1, duration_ms: 1, duration_api_ms: 1, total_cost_usd: 0, usage, modelUsage: {} })
}

const folder = process.env.CLAUDE_STANDIN ?? join(import.meta.dir, "../claude")
const is = (): { version: string; models: Record<string, string>; channel?: string; update?: { to?: object; says: string; code?: number } } => JSON.parse(readFileSync(join(folder, "is.json"), "utf8"))
const args = process.argv.slice(2)
appendFileSync(join(folder, "ran"), `${args.join(" ")}\n`)
const { version, models, channel, update } = is()
if (args[0] === "--version") console.log(`${version} (Claude Code)`)
else if (args[0] === "doctor") console.log(`Claude Code doctor\n\nAuto-updates: enabled${channel ? `\nAuto-update channel: ${channel}` : ""}`)
else if (args[0] === "auth") console.log('{"loggedIn": true}')
else if (args[0] === "update" || args[0] === "install") {
	console.log(`Current version: ${version}`)
	if (update?.to) writeFileSync(join(folder, "is.json"), JSON.stringify({ ...is(), ...update.to }))
	console.log(update?.says ?? "")
	process.exit(update?.code ?? 0)
} else if (existsSync(folder)) {
	for await (const line of createInterface({ input: process.stdin })) {
		const { type, request_id, request, session_id, uuid } = JSON.parse(line)
		if (type === "user") void answers(session_id || process.pid.toString(), uuid)
		if (type !== "control_request") continue
		const listed = Object.entries(models).map(([value, resolvedModel]) => ({ value, displayName: value[0]!.toUpperCase() + value.slice(1), description: "", resolvedModel, supportedEffortLevels: ["low"] }))
		const response =
			request.subtype === "initialize"
				? { commands: [], agents: [], output_style: "default", available_output_styles: ["default"], models: listed, account: { tokenSource: "standin", apiProvider: "firstParty" }, claude_code_version: version }
				: { rawMaxTokens: 200_000 }
		console.log(JSON.stringify({ type: "control_response", response: { subtype: "success", request_id, response } }))
	}
}
