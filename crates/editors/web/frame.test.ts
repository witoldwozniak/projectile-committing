import { afterAll, expect, test } from "bun:test"
import { connect } from "./frame"
import { until } from "./test"

const real = { fetch: globalThis.fetch, document: globalThis.document }
afterAll(() => void Object.assign(globalThis, real))

test("a change right behind a report of nothing new is sent, and others are still heard", async () => {
  const sent: string[] = []
  const turns = [
    { turn: 0, text: "one", mixed: false },
    { turn: 1, text: "theirs", mixed: false },
  ]
  let over = false
  const window = async (path: string, options?: RequestInit): Promise<Response> => {
    // The page asks on for as long as it lives, and would go on during the next tests.
    if (over) return new Promise(() => {})
    if (path === "open") return Response.json({ viewer: 1 })
    if (path.startsWith("change")) sent.push(JSON.parse(String(options!.body)).after)
    else {
      const next = turns[Number(new URLSearchParams(path.split("?")[1]).get("after")) + 1]
      // The second turn comes once the change is there.
      if (next && (next.turn === 0 || sent.length)) return Response.json(next)
    }
    await Bun.sleep(5)
    return new Response(null, { status: 204 })
  }
  const page = { documentElement: { dataset: {} }, getElementById: () => null }
  Object.assign(globalThis, { fetch: window, document: page })

  let text = ""
  const changed = connect({ show: (file) => void (text = file), text: () => text, busy: () => false })
  await until(() => text === "one", "the file is shown")
  await Bun.sleep(20)
  // As Univer does, in one step.
  changed()
  text = "two"
  changed()
  await until(() => sent.includes("two"), "the change is sent", 1000)
  await until(() => text === "theirs", "the next turn is shown", 1000)
  over = true
  await Bun.sleep(100)
  expect(sent).toEqual(["two"])
})
