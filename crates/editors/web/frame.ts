// What every editor in a browser has in common: how it gets its file and hands back what the user changed. The other side
// is ../src/server.rs, which says what is asked and answered.

export interface Editor {
  /** Shows the text of the file, in place of what is shown. `first` is the first time. Whatever the editor makes of the
   * text at once is no change by the user. Throws when it can't. */
  show(text: string, first: boolean): void
  /** The whole file as the editor writes it now. */
  text(): string
  /** Whether the user is in the middle of something, such as a line that is being drawn. Nothing new is shown then. */
  busy(): boolean
  /** What counts in `text`, when the editor also changes it by itself later, such as by calculating. As long as that stays
   * the same after a turn was shown, nothing is sent. */
  counts?(text: string): string
}

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms))

// The number that the window gave this page, once it did.
let opened = (_: number) => {}
let refused = (_: Error) => {}
const viewing = new Promise<number>((done, fail) => ([opened, refused] = [done, fail]))
viewing.catch(() => {})
const closed = "This file was closed, or it is open in another place."

/** Has the window do something: see `Told` in ../src/lib.rs. */
export async function tell(what: object) {
  const answer = await fetch(`tell?viewer=${await viewing}`, { method: "POST", body: JSON.stringify(what) }).catch(() => {})
  if (answer?.status !== 204) say("The window didn't take this. Please try again.")
}

/** Asks the `Answers` of a file that isn't read whole. Throws what they say went wrong. */
export async function ask(what: object) {
  const answer = await fetch(`ask?viewer=${await viewing}`, { method: "POST", body: JSON.stringify(what) }).catch(() => {
    throw new Error("The window doesn't answer.")
  })
  if (answer.status === 410) throw new Error(closed)
  if (answer.status === 400) throw new Error("This is too long.")
  if (!answer.ok) throw new Error(`The window said ${answer.status}.`)
  const { ok, error } = await answer.json()
  if (error !== undefined) throw new Error(error)
  return ok
}

/** What this page last had the window keep for this file, or `null`. */
export async function kept(): Promise<any> {
  const answer = await fetch("kept").catch(() => {})
  return answer?.ok ? answer.json() : null
}

/** Runs `editor`. Call what it returns whenever something may have changed. */
export function connect(editor: Editor): () => void {
  // 0 until the window knows this page.
  let viewer = 0
  let turn = -1
  // What the editor made of the text of this turn by itself, and what was last sent.
  let before = ""
  let sent = ""
  // The user has changed something since this turn was shown.
  let worked = false
  let touched = false
  let shows = false
  let sending: Promise<void> | undefined
  let over = false

  const post = (path: string, body: string) => fetch(path, { method: "POST", body })

  /** Sends what the user changed since the last time, until there is nothing more. */
  async function send() {
    while (touched && !over && turn >= 0) {
      // An editor reports several changes in one step. Those behind the first would find this at its end already.
      await wait(0)
      touched = false
      const after = editor.text()
      if (after === sent) continue
      if (!worked && editor.counts && editor.counts(after) === editor.counts(before)) continue
      worked = true
      try {
        await answered(post(`change?viewer=${viewer}`, JSON.stringify({ turn, before, after })))
        // The file is gone, and that has just been said.
        if (over) return
        sent = after
        say("")
      } catch (why) {
        // It is sent again, so it isn't lost as long as the page is there.
        touched = true
        say(`Your changes haven't been saved: ${reason(why)}. Trying again…`)
        await wait(1000)
      }
      await wait(50)
    }
  }

  function changed() {
    if (shows) return
    touched = true
    sending ??= send().finally(() => {
      sending = undefined
      if (touched && !over && turn >= 0) changed()
    })
  }

  function end() {
    over = true
    refused(new Error(closed))
    say(closed, { "Use it here": () => location.reload() })
  }

  async function listen() {
    if (!viewer) viewer = (await answered(post("open", ""))).viewer
    opened(viewer)
    while (!over) {
      const next: { turn: number; text: string; mixed: boolean } | undefined = await answered(
        fetch(`next?viewer=${viewer}&after=${turn}`),
      )
      if (!next) continue
      // What the user did meanwhile goes out first. The window brings it together with this, which makes another turn.
      if (editor.busy() || touched || sending) {
        while (editor.busy() || touched || sending) await wait(50)
        continue
      }
      shows = true
      try {
        editor.show(next.text, turn < 0)
      } finally {
        shows = false
      }
      turn = next.turn
      before = sent = editor.text()
      worked = next.mixed
      touched = false
      document.documentElement.dataset.turn = String(turn)
      say("")
    }
  }

  /** `undefined` when there is nothing to say. */
  async function answered(asked: Promise<Response>) {
    const answer = await asked
    if (answer.status === 410) end()
    else if (answer.status === 200) return answer.json()
    else if (answer.status !== 204) throw new Error(`The window said ${answer.status}`)
  }

  async function run() {
    while (!over) {
      await listen().catch(async (why) => {
        say(`${reason(why)}. Trying again…`)
        await wait(1000)
      })
    }
  }
  run()
  return changed
}

const reason = (why: unknown) => (why instanceof TypeError ? "The window doesn't answer" : String((why as Error).message ?? why))

/** Says something above the editor, or nothing. */
function say(words: string, buttons: Record<string, () => void> = {}) {
  document.getElementById("says")?.remove()
  if (!words) return
  const bar = document.createElement("div")
  bar.id = "says"
  bar.setAttribute("role", "alert")
  bar.style.cssText =
    "position:fixed;inset:0 0 auto;z-index:9999;display:flex;gap:12px;align-items:center;padding:8px 16px;" +
    "background:#222327;color:#dfe0e3;border-bottom:1px solid #28282d;font:14px/20px system-ui,sans-serif"
  const text = document.createElement("span")
  text.textContent = words
  text.style.flex = "1"
  bar.append(text)
  for (const [label, act] of Object.entries(buttons)) {
    const button = document.createElement("button")
    button.textContent = label
    button.style.cssText = "background:#2c2c30;color:inherit;border:0;border-radius:4px;padding:5px 12px;font:inherit"
    button.onclick = act
    bar.append(button)
  }
  document.body.append(bar)
}
