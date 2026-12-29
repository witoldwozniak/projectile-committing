import { expect, test } from "@playwright/test"
import { connect } from "./frame"
import { sleep, until } from "./test"

const real = { fetch: globalThis.fetch, document: globalThis.document }
test.afterAll(() => void Object.assign(globalThis, real))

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
    await sleep(5)
    return new Response(null, { status: 204 })
  }
  const page = { documentElement: { dataset: {} }, getElementById: () => null }
  Object.assign(globalThis, { fetch: window, document: page })

  let text = ""
  const changed = connect({ show: (file) => void (text = file), text: () => text, busy: () => false })
  await until(() => text === "one", "the file is shown")
  await sleep(20)
  // As Univer does, in one step.
  changed()
  text = "two"
  changed()
  await until(() => sent.includes("two"), "the change is sent", 1000)
  await until(() => text === "theirs", "the next turn is shown", 1000)
  over = true
  await sleep(100)
  expect(sent).toEqual(["two"])
})

/** A page with the text "7", in a window that answers a change when the test does. */
async function answering() {
  const sent: string[] = []
  const heard = new Map<string, () => void>()
  const it = { sent, text: "", answer: (_: Response) => {}, left: () => heard.get("pagehide")!(), over: false }
  const window = async (path: string, options?: RequestInit): Promise<Response> => {
    if (it.over) return new Promise(() => {})
    if (path === "open") return Response.json({ viewer: 1 })
    if (path.startsWith("change")) {
      sent.push(JSON.parse(String(options!.body)).after)
      return new Promise((done) => (it.answer = done))
    }
    if (path.endsWith("after=-1")) return Response.json({ turn: 0, text: "7", mixed: false })
    await sleep(5)
    return new Response(null, { status: 204 })
  }
  const bar = () => ({ style: {}, setAttribute() {}, append() {} })
  const document = { documentElement: { dataset: {} }, getElementById: () => null, createElement: bar, body: bar() }
  const frame = { addEventListener: (what: string, does: () => void) => heard.set(what, does) }
  Object.assign(globalThis, { fetch: window, document, window: frame })
  const changed = connect({ show: (file) => void (it.text = file), text: () => it.text, busy: () => false })
  Object.assign(globalThis, { window: undefined })
  await until(() => it.text === "7", "the file is shown")
  await sleep(20)
  const types = (text: string) => {
    it.text = text
    changed()
  }
  types("998")
  await until(() => sent.length === 1, "the change is sent")
  types("7")
  return it
}

test("what is taken back while it is sent is sent as well when the answer is lost", async () => {
  const it = await answering()
  it.answer(new Response(null, { status: 500 }))
  await until(() => it.sent.length === 2, "it is sent again", 3000)
  expect(it.sent).toEqual(["998", "7"])
  it.over = true
  // What it still waits for comes to an end first.
  await sleep(100)
})

test("what is taken back while it is sent is sent as well when the page is left", async () => {
  const it = await answering()
  it.left()
  expect(it.sent).toEqual(["998", "7"])
  it.over = true
  // What it still waits for comes to an end first.
  await sleep(100)
})
