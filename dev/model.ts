// Stand-in for a model: an OpenAI-compatible chat endpoint. What the last message says decides what it does:
//   "show FILE [right|left|above|below|instead|whole [of PANE]] [line A-B]", "close [PANE]"   changes the canvas
//   "run"      asks for the shell tool          "ask"       asks the person a question
//   "subagent" starts a subagent that runs a shell command
//   "slow"     a long reply, to stop            anything else: a fixed reply
const reply = "Hello from the stand-in model.\n\nThis reply came **live** through OpenCode server:\n\n- streamed in small pieces\n- drawn by our own Rune app\n\n```rust\nfn main() { println!(\"it works\"); }\n```\n\nMore at [the Rune repository](https://github.com/anomalyco/rune).\n"
const text = (m: any) => typeof m.content === "string" ? m.content : (m.content ?? []).map((c: any) => c.text ?? "").join("\n")
const questions = { questions: [
  { header: "Color", question: "Which color should the button have?", options: [{ label: "Blue", description: "Like the rest" }, { label: "Red", description: "It stands out" }] },
  { header: "Places", question: "Where should it go?", multiple: true, options: [{ label: "Top", description: "In the header" }, { label: "Bottom", description: "Above the footer" }] },
] }
let calls = 0
Bun.serve({ hostname: "127.0.0.1", port: 4555, idleTimeout: 60, async fetch(req) {
  const url = new URL(req.url)
  if (!url.pathname.endsWith("/chat/completions")) return Response.json({ object: "list", data: [{ id: "standin", object: "model" }] })
  const body = await req.json()
  const tools = (body.tools ?? []).map((t: any) => t.function.name)
  const last = body.messages.at(-1), said = text(last).toLowerCase()
  console.log("model called", body.model, "effort", body.reasoning_effort, "| last:", last.role, JSON.stringify(text(last).slice(-300)), "| tools:", tools.join(","))
  const base = { id: "c1", object: "chat.completion.chunk", created: 1, model: body.model }
  if (!body.stream) return Response.json({ ...base, object: "chat.completion", choices: [{ index: 0, message: { role: "assistant", content: "Stand-in chat" }, finish_reason: "stop" }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } })
  let call: [string, unknown] | undefined
  if (last.role === "user" && tools.length) {
    const shown = text(last).match(/show (\S+)(?: (right|left|above|below|instead|whole)(?: of (\d+))?)?(?: line (\d+)-(\d+))?/)
    if (shown && tools.includes("canvas_show")) call = ["canvas_show", { file: shown[1], ...(shown[2] && { place: shown[2] }), ...(shown[3] && { pane: shown[3] }), ...(shown[4] && { line: +shown[4], end_line: +shown[5] }) }]
    else if (said.startsWith("close")) call = ["canvas_close", said.split(" ")[1] ? { pane: said.split(" ")[1] } : {}]
    else if (said.includes("subagent") && !said.includes("please run it")) call = ["subagent", { agent: "general", description: "Run a command", prompt: "please run it" }]
    else if (said.includes("run")) call = ["shell", { command: "echo hello > made-by-agent.txt && cat made-by-agent.txt", description: "Write a file" }]
    else if (said.includes("ask")) call = ["question", questions]
  }
  const words = last.role === "tool" ? `The tool answered:\n\n> ${text(last).slice(0, 300).replaceAll("\n", "\n> ")}\n` : said.includes("slow") ? "One more line of a long reply.\n\n".repeat(60) : reply
  const enc = new TextEncoder()
  return new Response(new ReadableStream({ async start(c) {
    const send = (o: unknown) => c.enqueue(enc.encode(`data: ${JSON.stringify(o)}\n\n`))
    const finish = (why: string) => { send({ ...base, choices: [{ index: 0, delta: {}, finish_reason: why }], usage: { prompt_tokens: 10, completion_tokens: 40, total_tokens: 50 } }); c.enqueue(enc.encode("data: [DONE]\n\n")); c.close() }
    try {
      send({ ...base, choices: [{ index: 0, delta: { role: "assistant", content: "" }, finish_reason: null }] })
      if (call) {
        send({ ...base, choices: [{ index: 0, delta: { tool_calls: [{ index: 0, id: `call_${++calls}`, type: "function", function: { name: call[0], arguments: JSON.stringify(call[1]) } }] }, finish_reason: null }] })
        return finish("tool_calls")
      }
      for (const piece of words.match(/[\s\S]{1,12}/g)!) { send({ ...base, choices: [{ index: 0, delta: { content: piece }, finish_reason: null }] }); await Bun.sleep(60) }
      finish("stop")
    } catch (e) { console.log("the reader left:", String(e)) }
  } }), { headers: { "content-type": "text/event-stream" } })
} })
console.log("stand-in model on 4555")
