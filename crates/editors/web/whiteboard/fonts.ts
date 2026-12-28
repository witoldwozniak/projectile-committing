// Where Excalidraw finds its fonts: beside this page. It looks once, when it is imported, so this comes before it.
declare global {
  interface Window {
    EXCALIDRAW_ASSET_PATH: string
  }
}
window.EXCALIDRAW_ASSET_PATH = new URL(".", location.href).href
export {}
