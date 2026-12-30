// The window starts this beside itself for the block "Versions" of its settings, and talks with it over its input and output,
// one line of JSON each way (../../format/README.md, "Updating"). It listens nowhere, so no agent has a tool or an address for
// it. When its input ends, it ends a build that goes on: what was built is kept.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"
import { createInterface } from "node:readline"
import { hold, teamName } from "../control.ts"
import { HOME } from "../home.ts"
import { buildPath, computer, forBuilding, missing, blood, plan } from "../needs.ts"
import { Problem } from "../problem.ts"
import { built, isInstalled, places, type Built, type Returned } from "../versions.ts"
import { Build, folders, hasPhone, takes, type Step, type World } from "./build.ts"
import { gitHub, look, type Found, type Newer } from "./github.ts"
import { battery } from "./power.ts"

export type Ask =
	/** What is known, without asking anybody. */
	| { ask: "stands" }
	| { ask: "look" }
	/** The commit is the one that the user saw. */
	| { ask: "build"; commit: string }
	| { ask: "stop" }

export type Tell =
	| ({ tell: "stands" } & Stands)
	| ({ tell: "step" } & Step)
	/** `problem`: why there is no new version now. */
	| { tell: "ended"; problem?: string }

export interface Stands {
	/** The version in use. Nothing when the app doesn't run from where the installer puts it, so nothing can be updated. */
	installed?: Built
	newer?: Newer
	/** This version is built, and takes the place of the one in use at the next start. */
	waits?: string
	/** The version that didn't start last time. */
	failed?: { commit?: string; why: string }
	/** When GitHub was asked last, in milliseconds. */
	looked?: number
	/** Why the last look didn't work. */
	problem?: string
	/** Why no other version is offered: for somebody who wonders. */
	why: string[]
	/** What to know before the click. */
	notes: string[]
	/** Programs that a build needs aren't there. The page "Set up" gets them. */
	lacks?: true
	/** How long a build takes. */
	takes: string
}

interface Kept extends Found {
	at: number
	/** The version that was in use then. */
	installed?: string
}

const known = (home: string) => join(home, "update/found.json")

/** What the last look found, unless another version is in use by now. */
function kept(home: string, installed: Built): Kept | undefined {
	if (!existsSync(known(home))) return
	const found = JSON.parse(readFileSync(known(home), "utf8")) as Kept
	return found.installed === installed.commit ? found : undefined
}

export class Updates {
	#build: Build | undefined

	constructor(
		readonly world: World,
		readonly tell: (tell: Tell) => void,
		/** Whether the app runs from where the installer puts it. */
		readonly installed = isInstalled(join(import.meta.dir, ".."), world.home),
	) {}

	async take(ask: Ask) {
		if (ask.ask === "stop") return this.stop()
		if (ask.ask === "build") return this.#builds(ask.commit)
		this.tell({ tell: "stands", ...(await this.stands(ask.ask === "look")) })
	}

	async stop() {
		await this.#build?.stop()
	}

	async stands(looks = false): Promise<Stands> {
		const { home, computer, github } = this.world
		const place = places(home)
		const installed = this.installed ? (built(place.app) ?? { changed: false, from: "" }) : undefined
		if (!installed) return { why: ["This app runs from a folder with its code. `git pull` there gets what is new."], notes: [], takes: "" }
		let problem: string | undefined
		if (looks) {
			try {
				const found = await look(installed.commit, github)
				mkdirSync(join(home, "update"), { recursive: true, mode: 0o700 })
				// It ends up in the log of the window: whoever wonders why there is no update finds the reasons there.
				console.error(`Looked for updates: ${found.newer ? `${found.newer.commit} is newer.` : "nothing newer."} ${found.why.join(" ")}`.trim())
				writeFileSync(known(home), JSON.stringify({ ...found, at: Date.now(), installed: installed.commit } satisfies Kept), { mode: 0o600 })
			} catch (error) {
				if (!(error instanceof Problem)) throw error
				problem = error.message
			}
		}
		const found = kept(home, installed)
		const waits = existsSync(place.next) ? built(place.next)?.commit : undefined
		const failed = existsSync(place.returned) ? (JSON.parse(readFileSync(place.returned, "utf8")) as Returned) : undefined
		const { tooLittle } = plan(computer, join(folders(home).source, "target"), hasPhone(home))
		return {
			installed,
			newer: found?.newer?.commit === waits ? undefined : found?.newer,
			waits,
			failed: failed && { commit: failed.commit, why: failed.why },
			looked: found?.at,
			problem,
			why: found?.why ?? [],
			notes: [tooLittle && `The disk is too full for a build. ${tooLittle}`, battery()].filter((note) => note !== undefined),
			lacks: missing(computer) !== "" || !blood(computer) ? true : undefined,
			takes: takes(this.world),
		}
	}

	async #builds(commit: string) {
		if (!this.installed) return this.tell({ tell: "ended", problem: "This app runs from a folder with its code, so it isn't updated here." })
		// One at a time, whatever window it is in.
		const held = await hold(`${teamName(join(this.world.home, "control.sock"))}-update`)
		if (!held) return this.tell({ tell: "ended", problem: "Another window builds the new version already." })
		const build = (this.#build = new Build(this.world))
		let problem: string | undefined
		try {
			await build.run(commit, (step) => this.tell({ tell: "step", ...step }))
		} catch (error) {
			problem = error instanceof Problem ? error.message : `Something went wrong that this app didn't expect: ${(error as Error).message}`
		} finally {
			this.#build = undefined
			held.close()
		}
		this.tell({ tell: "stands", ...(await this.stands()) })
		this.tell({ tell: "ended", problem })
	}
}

if (import.meta.main) {
	// A window that crashed reads nothing any more. The end of the input says so.
	process.stdout.on("error", () => {})
	const updates = new Updates({ home: HOME, computer: forBuilding(computer), env: { ...process.env, PATH: buildPath(homedir(), process.env.PATH) }, github: gitHub }, (tell) => void process.stdout.write(`${JSON.stringify(tell)}\n`))
	const goes = new Set<Promise<void>>()
	for await (const line of createInterface({ input: process.stdin })) {
		// Not one after the other: "stop" comes while a build goes on.
		const taken: Promise<void> = updates.take(JSON.parse(line) as Ask).finally(() => goes.delete(taken))
		goes.add(taken)
	}
	await updates.stop()
	await Promise.all(goes)
}
