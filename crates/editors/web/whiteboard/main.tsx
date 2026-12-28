import "./fonts"
import {
  CaptureUpdateAction,
  Excalidraw,
  MainMenu,
  restore,
  serializeAsJSON,
} from "@excalidraw/excalidraw"
import "@excalidraw/excalidraw/index.css"
import type { ExcalidrawImperativeAPI } from "@excalidraw/excalidraw/types"
import { createRoot } from "react-dom/client"
import { connect } from "../frame"
import "./style.css"

let changed = () => {}

async function start(api: ExcalidrawImperativeAPI) {
  // Until then it empties the board once more.
  while (api.getAppState().isLoading) await new Promise((done) => setTimeout(done, 10))
  const text = () => serializeAsJSON(api.getSceneElements(), api.getAppState(), api.getFiles(), "local")
  changed = connect({
    text,
    show(file, first) {
      const scene = restore(JSON.parse(file), null, null, { repairBindings: true })
      const { viewBackgroundColor, gridSize, gridStep, gridModeEnabled } = scene.appState
      api.addFiles(Object.values(scene.files))
      api.updateScene({
        elements: scene.elements,
        appState: { viewBackgroundColor, gridSize, gridStep, gridModeEnabled },
        // Undoing is for what the user did.
        captureUpdate: CaptureUpdateAction.NEVER,
      })
      if (first && scene.elements.length) api.scrollToContent(scene.elements, { fitToViewport: false })
    },
    busy() {
      const state = api.getAppState()
      const { newElement, resizingElement, multiElement, editingTextElement, selectionElement } = state
      const holds = state.cursorButton === "down" || state.selectedElementsAreBeingDragged || state.isResizing
      return holds || !!(newElement || resizingElement || multiElement || editingTextElement || selectionElement)
    },
  })
}

createRoot(document.getElementById("root")!).render(
  <Excalidraw
    excalidrawAPI={start}
    onChange={() => changed()}
    autoFocus
    handleKeyboardGlobally
    theme="dark"
    aiEnabled={false}
    validateEmbeddable={false}
    UIOptions={{ canvasActions: { loadScene: false, saveToActiveFile: false, export: false, toggleTheme: false } }}
  >
    <MainMenu>
      <MainMenu.DefaultItems.SaveAsImage />
      <MainMenu.DefaultItems.SearchMenu />
      <MainMenu.DefaultItems.ClearCanvas />
      <MainMenu.DefaultItems.Help />
      <MainMenu.Separator />
      <MainMenu.DefaultItems.ChangeCanvasBackground />
    </MainMenu>
  </Excalidraw>,
)
