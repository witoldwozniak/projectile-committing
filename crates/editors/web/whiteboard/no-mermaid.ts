// In place of the package that turns Mermaid diagrams into shapes. Nothing on the page offers that.
export async function parseMermaidToExcalidraw(): Promise<never> {
  throw new Error("Mermaid diagrams can't be turned into shapes here.")
}
