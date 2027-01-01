import { expect, test } from "@playwright/test"
import { open, stop, turned } from "../test"

test.afterAll(stop)

// Whole numbers, as an agent writes them. Centred in a window of 960 by 700, the board lies on half a pixel both ways.
const elements = [
  { id: "box", type: "rectangle", x: 0, y: 0, width: 201, height: 101 },
  { id: "words", type: "text", x: 12, y: 30, width: 170, height: 25, text: "Żółw i zając", fontSize: 20, fontFamily: 5 },
  { id: "turned", type: "rectangle", x: 20, y: 70, width: 60, height: 21, angle: Math.PI / 2 },
]
const board = JSON.stringify({ type: "excalidraw", version: 2, elements, appState: {}, files: {} })

declare global {
  interface Window {
    /** How far from a whole pixel each picture of an element was copied onto the board, across and down. */
    copied: number[]
  }
}

// The fault itself shows only where a graphics card draws, so this looks at where the pictures go.
for (const scale of [1, 1.25, 1.5, 1.75]) {
  test(`at a scale of ${scale * 100} percent, the picture of each element is copied to whole pixels`, async () => {
    const it = await open("board.excalidraw", board)
    // Before the page's own scripts, so it sees what reaches the browser in the end.
    await it.page.addInitScript(() => {
      window.copied = []
      const draw = CanvasRenderingContext2D.prototype.drawImage as (...all: unknown[]) => void
      CanvasRenderingContext2D.prototype.drawImage = function (this: CanvasRenderingContext2D, ...all: unknown[]) {
        if (all[0] instanceof HTMLCanvasElement && !this.imageSmoothingEnabled && this.canvas.classList.contains("static")) {
          const lies = this.getTransform().transformPoint({ x: all[1] as number, y: all[2] as number })
          window.copied.push(Math.abs(lies.x - Math.round(lies.x)), Math.abs(lies.y - Math.round(lies.y)))
        }
        draw.apply(this, all)
      }
    })
    const browser = await it.page.context().newCDPSession(it.page)
    await browser.send("Emulation.setDeviceMetricsOverride", { width: 960, height: 700, deviceScaleFactor: scale, mobile: false })
    await it.page.reload()
    await turned(it.page, 1)
    await it.page.waitForFunction((all) => window.copied.length >= all * 2, elements.length)
    expect(await it.page.evaluate(() => devicePixelRatio)).toBe(scale)
    expect(await it.page.evaluate(() => Math.max(...window.copied))).toBeLessThan(0.01)
    // Moved by less than a pixel, as a touchpad does.
    await it.page.mouse.move(480, 350)
    await it.page.evaluate(() => (window.copied = []))
    await it.page.mouse.wheel(0.3, 0.7)
    await it.page.waitForFunction((all) => window.copied.length >= all * 2, elements.length)
    expect(await it.page.evaluate(() => Math.max(...window.copied))).toBeLessThan(0.01)
    expect(it.problems).toEqual([])
    await it.close()
  })
}
