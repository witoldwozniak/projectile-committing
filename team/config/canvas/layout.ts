// What a canvas holds and how it changes. Nothing here knows about OpenCode or files on a disk.

/** A file of the conversation's project, by its path in there, and the lines to look at. */
export interface Shown {
	file: string
	lines?: [first: number, last: number]
}

export interface Pane extends Shown {
	kind: "pane"
	id: string
	/** The revision that last showed it. The window goes to the lines again when this grows. */
	shown: number
}

/** Two parts beside each other: `row` from left to right, `column` from top to bottom. */
export interface Split {
	kind: "split"
	id: string
	along: "row" | "column"
	/** The share of the first part. */
	ratio: number
	first: Part
	second: Part
}

export type Part = Pane | Split

export interface Canvas {
	/** Grows with every change, so a reader can tell which of two it got is the later one. */
	revision: number
	/** The number of the next pane or split. None is used twice, so an old number never means something new. */
	next: number
	root: Part | null
}

export const EMPTY: Canvas = { revision: 0, next: 1, root: null }

export const PLACES = ["whole", "instead", "right", "below", "left", "above"] as const
export type Place = (typeof PLACES)[number]

/** Something that the one who asked can put right. */
export class Refusal extends Error {}

export function panes(part: Part | null): Pane[] {
	if (!part) return []
	return part.kind === "pane" ? [part] : [...panes(part.first), ...panes(part.second)]
}

/**
 * Puts a file on the canvas. A file is there once at most: showing it again moves its pane, or only changes the lines when
 * no place is asked for.
 */
export function show(canvas: Canvas, shown: Shown, place: Place | undefined, beside: string | undefined, limit: number): Canvas {
	const all = panes(canvas.root)
	const target = beside === undefined ? undefined : find(all, beside)
	const there = all.find((pane) => pane.file === shown.file)
	const pane: Pane = { kind: "pane", id: there?.id ?? String(canvas.next), shown: canvas.revision + 1, ...shown }
	const next = there ? canvas.next : canvas.next + 1
	const done = (root: Part, used = next): Canvas => ({ revision: canvas.revision + 1, next: used, root })

	if (there && (place === undefined || target?.id === there.id)) return done(swap(canvas.root!, there.id, pane)!)
	const where = place ?? (target ? "instead" : "whole")
	if (where === "whole") {
		if (target) throw new Refusal("The place `whole` takes no pane: it replaces all of them.")
		return done(pane)
	}
	if (where === "instead") {
		const old = target ?? (all.length === 1 ? all[0] : undefined)
		if (all.length === 0) return done(pane)
		if (!old) throw new Refusal(`Say which pane to replace. ${describe(canvas)}`)
		const rest = there && there.id !== old.id ? swap(canvas.root!, there.id, null)! : canvas.root!
		return done(swap(rest, old.id, pane)!)
	}
	const rest = there ? swap(canvas.root!, there.id, null) : canvas.root
	if (!rest) return done(pane)
	if (panes(rest).length >= limit)
		throw new Refusal(`The canvas holds ${limit} panes at most. Close one first, or show the file instead of another. ${describe(canvas)}`)
	const along = where === "left" || where === "right" ? "row" : "column"
	const before = where === "left" || where === "above"
	const split = (part: Part): Split => {
		// The new pane gets as much room as each of those already in line with it.
		const share = 1 / (inLine(part, along) + 1)
		return {
			kind: "split",
			id: String(next),
			along,
			ratio: before ? share : 1 - share,
			first: before ? pane : part,
			second: before ? part : pane,
		}
	}
	return done(target ? swap(rest, target.id, split(target))! : split(rest), next + 1)
}

/** Takes a pane away, or all of them. Its neighbor gets the room. */
export function close(canvas: Canvas, id: string | undefined): Canvas {
	if (id !== undefined) find(panes(canvas.root), id)
	const root = id === undefined || !canvas.root ? null : swap(canvas.root, id, null)
	return { ...canvas, revision: canvas.revision + 1, root }
}

export function resize(canvas: Canvas, id: string, ratio: number): Canvas {
	let found = false
	const walk = (part: Part): Part => {
		if (part.kind === "pane") return part
		if (part.id === id) {
			found = true
			return { ...part, ratio }
		}
		return { ...part, first: walk(part.first), second: walk(part.second) }
	}
	const root = canvas.root && walk(canvas.root)
	if (!found) throw new Refusal(`There is no split ${id} on this canvas any more.`)
	return { ...canvas, revision: canvas.revision + 1, root }
}

/** What is on the canvas, for the agent. */
export function describe(canvas: Canvas): string {
	const words = (part: Part): string => {
		if (part.kind === "pane") return `pane ${part.id} ${JSON.stringify(part.file)}`
		const parts = `${words(part.first)}, ${words(part.second)}`
		return part.along === "row" ? `from left to right (${parts})` : `from top to bottom (${parts})`
	}
	return canvas.root ? `On your canvas: ${words(canvas.root)}.` : "Your canvas is empty."
}

function find(all: Pane[], id: string): Pane {
	const pane = all.find((pane) => pane.id === id)
	if (pane) return pane
	const known = all.map((pane) => pane.id).join(", ")
	throw new Refusal(`There is no pane ${id}${known ? `, only ${known}` : ": the canvas is empty"}.`)
}

/** `part` with the pane `id` replaced. With `null` the pane goes, and so does the split it was in. */
function swap(part: Part, id: string, by: Part | null): Part | null {
	if (part.kind === "pane") return part.id === id ? by : part
	const first = swap(part.first, id, by)
	const second = swap(part.second, id, by)
	return first && second ? { ...part, first, second } : (first ?? second)
}

function inLine(part: Part, along: Split["along"]): number {
	return part.kind === "split" && part.along === along ? inLine(part.first, along) + inLine(part.second, along) : 1
}
