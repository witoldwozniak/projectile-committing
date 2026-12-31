// What a display holds and how it changes. Nothing here knows about OpenCode or files on a disk.

/** Something to show, with the names that the window has in crates/types/src/item.rs. */
export type Item =
	| { kind: "file"; path: string; lines?: [first: number, last: number] }
	| { kind: "folder"; path: string }
	| { kind: "changes"; since: "last_commit" | "main_branch" }
	/** With `user`, the address is only a name for it, `page-…`: which page it is, the window alone knows. */
	| { kind: "web"; address: string; profile?: "user" }
	/** Agents name it, and the window knows its `id`, which no other terminal can take. */
	| { kind: "terminal"; name: string; id?: string }
	| { kind: "chat"; session: string }
	/** Only the user opens it. */
	| { kind: "duel"; duel: string }
	/** What a request that waits for the user would change in a file. Only the user opens it. */
	| { kind: "asked"; request: string; path: string }
	/** The file number `at` of a message, or of a step in it, which is a picture. Only the user opens it. */
	| { kind: "attached" | "picture"; session: string; message: string; step?: string; at: number }

export type Who = "agent" | "user"

export interface Tab {
	id: string
	item: Item
	/** Who opened it. */
	by: Who
	/** The revision that last showed it. The window goes to the lines again when this grows. */
	shown: number
	/** An agent closed it while the user was in it, so it stays until they close it, and the window says so. */
	closed?: true
}

export interface Side {
	/** The tab in front. */
	open: string
	/** At least one. */
	tabs: Tab[]
}

export interface Canvas {
	/** Grows with every change, so a reader can tell which of two it got is the later one. */
	revision: number
	/** The number of the next tab. None is used twice, so an old number never means something new. */
	next: number
	/** None, one, or two beside each other, from left to right. */
	sides: Side[]
	/** Where something was opened last. A window without room for both shows the open tab of this one. */
	front: number
	/** The share of the first side. */
	ratio: number
}

export const EMPTY: Canvas = { revision: 0, next: 1, sides: [], front: 0, ratio: 0.5 }

/** Something that the one who asked can put right. */
export class Refusal extends Error {}

/** Who changes the display. An agent leaves in front what is there, which the user may look at, unless they asked for the new
 * thing (`front`). Even then it leaves alone the tabs that they are in (`typed`). */
export type Change = { by: "user" } | { by: "agent"; typed: ReadonlySet<string>; limit: number; front?: boolean }

export function tabs(canvas: Canvas): Tab[] {
	return canvas.sides.flatMap((side) => side.tabs)
}

/** Whether two items are the same thing, at other lines maybe. */
function same(a: Item, b: Item): boolean {
	if (a.kind === "terminal" && b.kind === "terminal") return a.name === b.name && (a.id === undefined || b.id === undefined || a.id === b.id)
	const name = (item: Item) => JSON.stringify(item.kind === "file" ? [item.kind, item.path] : [item.kind, Object.entries(item).sort()])
	return name(a) === name(b)
}

/**
 * Puts an item in front, as a tab. It's there once at most, so one that is already open comes forward. `beside` puts it on
 * the other side of what is in front. What an agent shows waits behind what is in front there.
 */
export function show(canvas: Canvas, item: Item, beside: boolean, change: Change): Canvas {
	const there = tabs(canvas).find((tab) => same(tab.item, item))
	if (!there && change.by === "agent" && tabs(canvas).filter((tab) => tab.by === "agent" && !tab.closed).length >= change.limit)
		throw new Refusal(`You have ${change.limit} tabs open, and that is the most. Close one first. ${describe(canvas)}`)
	const revision = canvas.revision + 1
	// An agent means the one that is there. The user starts a new one under a name that is free again.
	const known = change.by === "agent" && item.kind === "terminal" && there ? there.item : item
	const tab: Tab = { id: there?.id ?? String(canvas.next), item: known, by: there?.by ?? change.by, shown: revision }
	const from = canvas.sides.findIndex((side) => side.tabs.some(({ id }) => id === tab.id))
	const stands = (side: Side | undefined) => side !== undefined && change.by === "agent" && (!change.front || change.typed.has(side.open))
	// An agent doesn't move the tab in front either.
	const stays = from >= 0 && (!beside || (stands(canvas.sides[from]) && canvas.sides[from]!.open === tab.id))
	const to = stays ? from : beside && canvas.sides.length > 0 ? 1 - (from >= 0 ? from : canvas.front) : canvas.front
	// Also in a narrow window, which shows only the side in front.
	const keeps = stands(canvas.sides[canvas.front])

	const sides = canvas.sides.map((side) => ({ ...side, tabs: [...side.tabs] }))
	if (from === to) {
		const side = sides[from]!
		side.tabs = side.tabs.map((old) => (old.id === tab.id ? tab : old))
		if (!stands(side)) side.open = tab.id
	} else {
		if (from >= 0) remove(sides[from]!, tab.id)
		const side = sides[to]
		if (!side) sides[to] = { open: tab.id, tabs: [tab] }
		else {
			side.tabs.push(tab)
			if (!stands(canvas.sides[to])) side.open = tab.id
		}
	}
	const next = there ? canvas.next : canvas.next + 1
	return tidy({ ...canvas, revision, next, sides, front: keeps ? canvas.front : to })
}

/** Brings a tab forward. */
export function open(canvas: Canvas, id: string): Canvas {
	const front = sideOf(canvas, id)
	const sides = canvas.sides.map((side, at) => (at === front ? { ...side, open: id } : side))
	return { ...canvas, revision: canvas.revision + 1, sides, front }
}

/** The user drags the tab `id` to the side `side`, before the tab `before` or to the end. A second side comes with the first tab
 * that is dragged there. */
export function move(canvas: Canvas, id: string, side: number, before?: string): Canvas {
	const from = sideOf(canvas, id)
	const tab = canvas.sides[from]!.tabs.find((one) => one.id === id)!
	const alone = canvas.sides[from]!.tabs.length === 1
	if (side > 1 || side > canvas.sides.length || (side === canvas.sides.length && alone)) throw new Refusal(`There is no side ${side} for tab ${id}.`)
	const sides = canvas.sides.map((side) => ({ ...side, tabs: [...side.tabs] }))
	if (before !== id) {
		remove(sides[from]!, id)
		const to = (sides[side] ??= { open: id, tabs: [] })
		const at = to.tabs.findIndex((one) => one.id === before)
		to.tabs.splice(at < 0 ? to.tabs.length : at, 0, tab)
	}
	sides[before === id ? from : side]!.open = id
	const moved = tidy({ ...canvas, revision: canvas.revision + 1, sides })
	return { ...moved, front: sideOf(moved, id) }
}

/** Takes a tab away, or all of them. One that the user is in stays, and the agent is done with it. */
export function close(canvas: Canvas, id: string | undefined, change: Change): Canvas {
	const typed = change.by === "agent" ? change.typed : new Set<string>()
	if (id !== undefined) sideOf(canvas, id)
	const named = tabs(canvas).filter((tab) => id === undefined || tab.id === id)
	const goes = named.filter((tab) => !typed.has(tab.id))
	const stays = (tab: Tab): Tab => (named.includes(tab) && typed.has(tab.id) ? { ...tab, closed: true } : tab)
	const sides = canvas.sides.map((side) => ({ ...side, tabs: side.tabs.map(stays) }))
	for (const tab of goes) for (const side of sides) remove(side, tab.id)
	return tidy({ ...canvas, revision: canvas.revision + 1, sides })
}

export function resize(canvas: Canvas, ratio: number): Canvas {
	if (canvas.sides.length < 2) throw new Refusal("Nothing stands side by side on this display any more.")
	return { ...canvas, revision: canvas.revision + 1, ratio }
}

/** The window found out which terminal the tab `id` means, which had only its name. It keeps that one. */
export function found(canvas: Canvas, id: string, terminal: string): Canvas {
	sideOf(canvas, id)
	const find = (tab: Tab): Tab => (tab.id === id && tab.item.kind === "terminal" && tab.item.id === undefined ? { ...tab, item: { ...tab.item, id: terminal } } : tab)
	return { ...canvas, revision: canvas.revision + 1, sides: canvas.sides.map((side) => ({ ...side, tabs: side.tabs.map(find) })) }
}

/** Whether `item` is the file or folder `path`, or in it. */
export const isAt = (item: Item, path: string) => (item.kind === "file" || item.kind === "folder") && (item.path === path || item.path.startsWith(`${path}/`))

/** The file or folder `from` has another name now. Its tab stays where it is, and those of what is in it do too. */
export function renamed(canvas: Canvas, from: string, to: string): Canvas {
	const revision = canvas.revision + 1
	const rename = (tab: Tab): Tab => (isAt(tab.item, from) ? { ...tab, item: { ...tab.item, path: to + (tab.item as { path: string }).path.slice(from.length) } as Item } : tab)
	return { ...canvas, revision, sides: canvas.sides.map((side) => ({ ...side, tabs: side.tabs.map(rename) })) }
}

/** What is on the display, for the agent. `shared` are the terminals that the user shares with it. */
export function describe(canvas: Canvas, shared: readonly { terminal: string }[] = []): string {
	const reads = ({ item }: Tab) => (item.kind === "terminal" && shared.some(({ terminal }) => terminal === item.id) ? " (the user shares it with you: `canvas_read`)" : "")
	const words = (side: Side) =>
		side.tabs.map((tab) => `tab ${tab.id} ${name(tab.item)}${reads(tab)}${tab.closed ? " (closed, but the user was in it, so it stays until they close it)" : ""}${tab.id === side.open ? " (in front)" : ""}`).join(", ")
	if (canvas.sides.length === 0) return "Your canvas is empty."
	return `On your canvas: ${canvas.sides.map(words).join("; beside it ")}.`
}

function name(item: Item): string {
	switch (item.kind) {
		case "file":
			return JSON.stringify(item.path)
		case "folder":
			return item.path ? `the folder ${JSON.stringify(item.path)}` : "the files of the project"
		case "changes":
			return item.since === "last_commit" ? "the changes since the last commit" : "the changes since the main branch"
		case "web":
			return item.profile === "user" ? "a page of the user's" : item.address
		case "terminal":
			return `the terminal ${JSON.stringify(item.name)}`
		case "chat":
			return `the chat of ${item.session}`
		case "duel":
			return "a duel that the user judges"
		case "asked":
			return `a change to ${JSON.stringify(item.path)} that was asked for`
		// The first windows that had it called it a picture.
		case "picture":
		case "attached":
			return "a file out of a message"
	}
}

export function tabOf(canvas: Canvas, id: string): Tab {
	return canvas.sides[sideOf(canvas, id)]!.tabs.find((tab) => tab.id === id)!
}

function sideOf(canvas: Canvas, id: string): number {
	const at = canvas.sides.findIndex((side) => side.tabs.some((tab) => tab.id === id))
	if (at >= 0) return at
	const known = tabs(canvas).map((tab) => tab.id).join(", ")
	throw new Refusal(`There is no tab ${id}${known ? `, only ${known}` : ": the canvas is empty"}.`)
}

/** Its neighbor comes forward when it was in front. */
function remove(side: Side, id: string) {
	const at = side.tabs.findIndex((tab) => tab.id === id)
	if (at < 0) return
	side.tabs.splice(at, 1)
	if (side.open === id) side.open = (side.tabs[at] ?? side.tabs[at - 1])?.id ?? ""
}

/** Takes away a side without tabs. */
function tidy(canvas: Canvas): Canvas {
	const sides = canvas.sides.filter((side) => side.tabs.length > 0)
	return { ...canvas, sides, front: sides.length === canvas.sides.length ? canvas.front : 0 }
}

/** What was stored before the display had tabs: files side by side, in a tree of splits. */
interface Old {
	revision: number
	next: number
	root: OldPart | null
}
type OldPart = { kind: "pane"; id: string; shown: number; file: string; lines?: [number, number] } | { kind: "split"; first: OldPart; second: OldPart }

/** A stored display as it is now. Each pane of an old one becomes a tab. */
export function current(stored: Canvas | Old): Canvas {
	if (!("root" in stored)) return stored
	const panes = (part: OldPart | null): Tab[] => {
		if (!part) return []
		if (part.kind === "split") return [...panes(part.first), ...panes(part.second)]
		const { id, shown, file: path, lines } = part
		return [{ id, shown, by: "agent", item: { kind: "file", path, ...(lines && { lines }) } }]
	}
	const all = panes(stored.root)
	const last = all.toSorted((a, b) => b.shown - a.shown)[0]
	return { ...EMPTY, revision: stored.revision, next: stored.next, sides: last ? [{ open: last.id, tabs: all }] : [] }
}
