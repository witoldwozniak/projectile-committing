// Who gave a task more than the user had said it gives. That starts nothing by itself (`#mayRun` in manager.ts), but the user can
// read afterwards who it was.

import { type Mode, MODES } from "./modes.ts"
import { type Author, isUser, type Kept, type Task } from "./tracker.ts"

export type Rights = Pick<Task, "agent" | "permissions" | "place">
export const RIGHTS = ["agent", "permissions", "place"] as const

/** How much a mode allows. Without one the settings hold, which may allow more than "ask first" and less than the others. */
export const rank = (mode: Mode | undefined) => (mode === undefined ? 0.5 : MODES.indexOf(mode))

/** Whether two values say the same, whatever the order of their parts. */
export const same = (a: unknown, b: unknown): boolean =>
	a === b || (typeof a === "object" && typeof b === "object" && a !== null && b !== null && [...new Set([...Object.keys(a), ...Object.keys(b)])].every((key) => same((a as any)[key], (b as any)[key])))

export interface Raise {
	revision: number
	by: Author
	/** What the user had said, and what the task gave from then on, of the parts that this changed. */
	was: Partial<Rights>
	now: Partial<Rights>
	/** Whether another change came just before, which nobody saw. Then it may have been that one, and that may have been the user's. */
	missed: boolean
}

export interface Given {
	revision: number
	history: string
	session?: string
	last: Rights
	/** What the user said themselves. What is missing here they left to others, or it isn't known. */
	own: Partial<Rights>
	/** What isn't in the timeline yet. */
	raises: Raise[]
}

const rightsOf = ({ agent, permissions, place }: Rights): Rights => ({ agent, permissions, place })
const said = (rights: Rights): Partial<Rights> => Object.fromEntries(RIGHTS.flatMap((what) => (rights[what] === undefined ? [] : [[what, rights[what]]])))

/** A role or a place has no more or less, so any other one counts. */
const isMore = (what: keyof Rights, own: Partial<Rights>, now: Rights) => (what === "permissions" ? rank(now.permissions) > rank(own.permissions) : !same(own[what], now[what]))

/** What is known of a task after `record` of it arrived. The same as before when that is nothing new. `begins`: the Worker that the
 * program is about to name in it. That save also fills in the place, and any other session is only what somebody wrote there. */
export function given(known: Given | undefined, { revision, changed_from, made, changed, fields }: Kept<Task>, history: string, begins?: string): Given {
	const last = rightsOf(fields)
	const { session } = fields
	if (!known || known.history !== history) {
		const theirs = isUser(made.by) && isUser(changed.by) && made.at === changed.at
		return { revision, history, session, last, own: theirs ? said(last) : {}, raises: known?.raises ?? [] }
	}
	if (known.revision >= revision) return known
	const missed = changed_from !== known.revision
	const own = { ...known.own }
	const more: (keyof Rights)[] = []
	const ours = begins !== undefined && session === begins && session !== known.session
	for (const what of RIGHTS) {
		if (same(known.last[what], last[what])) continue
		if (isUser(changed.by)) {
			// After a change that nobody saw it may be an agent's, which the user only saved along.
			if (missed || last[what] === undefined) delete own[what]
			else Object.assign(own, { [what]: last[what] })
		} else if (own[what] !== undefined && !(what === "place" && ours) && isMore(what, own, last)) more.push(what)
	}
	const pick = (rights: Partial<Rights>) => Object.fromEntries(more.map((what) => [what, rights[what]]))
	const raise: Raise = { revision, by: changed.by, was: pick(own), now: pick(last), missed }
	// What the user said since the last one that was seen isn't known.
	if (missed) for (const what of RIGHTS) if (!same(known.last[what], last[what])) delete own[what]
	return { revision, history, session, last, own, raises: more.length > 0 ? [...known.raises, raise] : known.raises }
}

/** The user agreed to all that the task gives, such as when they started it after they were shown that. */
export const agreed = (known: Given, { revision, fields }: Kept<Task>): Given => (known.revision === revision ? { ...known, own: said(rightsOf(fields)) } : known)
