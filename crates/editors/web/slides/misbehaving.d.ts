import type { Server } from "node:http"

export function lure(): Promise<{ bait: Server; hits: string[]; at: string; file: string }>
