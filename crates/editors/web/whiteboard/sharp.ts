// Excalidraw keeps a small picture of each element and copies it onto the board without smoothing, wherever the element
// lies. Between two pixels of the screen a graphics card then takes some columns of the picture twice and leaves others
// out, so letters and edges come out doubled or broken, in bands. Exactly half a pixel is the worst place and a common one:
// a board that was just opened is centred, and at a scale of 150 percent every second point is there. So each such copy
// goes to the nearest whole pixel. It only happens where the graphics card draws: Chromium's own drawing shifts cleanly.
const draw = CanvasRenderingContext2D.prototype.drawImage as (this: CanvasRenderingContext2D, ...all: unknown[]) => void

CanvasRenderingContext2D.prototype.drawImage = function (picture: CanvasImageSource, ...at: number[]) {
  // With eight numbers it is a part of a picture, which Excalidraw copies only smoothed.
  if (!this.imageSmoothingEnabled && picture instanceof HTMLCanvasElement && at.length < 8) {
    const onto = this.getTransform()
    const lies = onto.transformPoint({ x: at[0], y: at[1] })
    const whole = onto.inverse().transformPoint({ x: Math.round(lies.x), y: Math.round(lies.y) })
    if (Number.isFinite(whole.x) && Number.isFinite(whole.y)) [at[0], at[1]] = [whole.x, whole.y]
  }
  draw.call(this, picture, ...at)
}
