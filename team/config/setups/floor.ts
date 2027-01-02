// What holds while the rules in this folder don't. The start (../../start.ts) gives the server one more rule from outside this folder,
// which denies to every agent what its own rules don't allow. As long as the plugin runs that judges what agents do, it takes that rule
// away again. When the folder goes away or the plugin doesn't load, the rule stays, also in a project that is opened only then.

import type { Plugin } from "@opencode/plugin"
import type { Rule } from "./denied.ts"

/** Nobody else writes it so: `**` fits the same as `*`. */
const FLOOR: Rule = { action: "*", resource: "**", effect: "deny" }
/** OpenCode adds its settings to the agents after all plugins have begun, so the rule isn't there before. As long as that usually
 * takes, it is looked at without a pause. */
const SOON_MS = 1000
const PAUSE_MS = 5
/** After that, only the next call of an agent looks again. */
const LATE_MS = 60_000

const STAYS = "the rule that holds until the agents' own are loaded didn't go"

export const isFloor = ({ action, resource, effect }: Rule) => action === FLOOR.action && resource === FLOOR.resource && effect === FLOOR.effect

/** The settings that OpenCode gets by its variable OPENCODE_CONFIG_CONTENT, with the rule behind all others. */
export function withFloor(content = "{}"): string {
	const settings = JSON.parse(content) as { permissions?: Rule[] }
	return JSON.stringify({ ...settings, permissions: [...(settings.permissions ?? []), FLOOR] })
}

const hasFloor = (content = "{}") => ((JSON.parse(content) as { permissions?: Rule[] }).permissions ?? []).some(isFloor)

/** Takes the rule away from all agents in one folder. */
export class Floor {
	#lifted: boolean
	#lifting: Promise<string | undefined> | undefined

	constructor(
		readonly ctx: Plugin.Context,
		content = process.env.OPENCODE_CONFIG_CONTENT,
		readonly late = LATE_MS,
	) {
		this.#lifted = !hasFloor(content)
	}

	/** Waits for the rule and takes it away. OpenCode applies such changes in the order in which they were registered, so this one has to
	 * come after OpenCode's own. That works while OpenCode is still loading the last of its plugins, and whoever asks for an agent
	 * waits until all are loaded. So nobody sees the rule in between. */
	async lift() {
		const began = Date.now()
		while (!this.#lifted) {
			if (await this.#there()) {
				await this.#take()
				if (await this.#there()) throw new Error(STAYS)
				this.#lifted = true
				return
			}
			if (Date.now() - began > this.late) throw new Error("the rule that holds until the agents' own are loaded didn't come yet")
			await (Date.now() - began < SOON_MS ? new Promise((done) => setImmediate(done)) : Bun.sleep(PAUSE_MS))
		}
	}

	/** Why the rule still holds, if it does. When it does, this tries once more to take it away. */
	holds(): Promise<string | undefined> {
		if (this.#lifted) return Promise.resolve(undefined)
		return (this.#lifting ??= (async () => {
			try {
				if (!(await this.#there())) return undefined
				await this.#take()
				this.#lifted = !(await this.#there())
				return this.#lifted ? undefined : STAYS
			} catch (problem) {
				return `the rule that holds until the agents' own are loaded can't be taken away (${problem instanceof Error ? problem.message : problem})`
			} finally {
				this.#lifting = undefined
			}
		})())
	}

	async #there() {
		const { data } = (await this.ctx.agent.list()) as unknown as { data: { permissions: Rule[] }[] }
		return data.some(({ permissions }) => permissions.some(isFloor))
	}

	async #take() {
		await this.ctx.agent.transform((editor) => {
			for (const { id } of editor.list()) {
				editor.update(id, ({ permissions }) => {
					for (let at = permissions.length - 1; at >= 0; at--) if (isFloor(permissions[at]!)) permissions.splice(at, 1)
				})
			}
		})
	}
}
