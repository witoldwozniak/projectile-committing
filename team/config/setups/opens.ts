// What the agents' sign-in at Proton Pass was made to open. The page "Set up" writes it down when it makes one
// (../../setup/agents.ts), because only the user's own sign-in could ask Proton Pass for it. It holds names and no secret.

import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import type { Setups } from "./setup.ts"

/** The file, beside the other data of the app. */
export const OPENS = "proton-pass-opens"

export interface Opens {
	/** Which token it is about ({@link markOf}). `none`: agents have no sign-in on purpose. */
	mark: string
	/** Each as `pass://vault/item`. */
	items: string[]
	/** This agent was made at Proton Pass, and it isn't sure that its token was saved. */
	unsaved?: string
	/** One from before couldn't be deleted, and may open more. */
	old?: boolean
}

/** For a folder in which a new sign-in is only tried: `pass-cli` keeps the key of that session in the folder, and it goes with it.
 * Usually it makes one in the kernel's keyring for each folder, which stays there for days when the sign-in is refused or the
 * sign-out fails (https://protonpass.github.io/pass-cli/get-started/configuration/#secure-key-storage). */
export const KEY_IN_FOLDER = { PROTON_PASS_KEY_PROVIDER: "fs" }

export const markOf = (token: string) => createHash("sha256").update(token).digest("hex")

export function opensIn(text: string | undefined): Opens | undefined {
	if (text === undefined) return undefined
	const { mark, items, unsaved, old } = JSON.parse(text) as Opens
	if (typeof mark !== "string" || !Array.isArray(items) || !items.every((item) => typeof item === "string")) throw new Error(`${OPENS} can't be read`)
	return { mark, items, ...(typeof unsaved === "string" && { unsaved }), ...(old === true && { old }) }
}

export function readOpens(path: string) {
	try {
		return opensIn(readFileSync(path, "utf8"))
	} catch (problem) {
		if ((problem as NodeJS.ErrnoException).code === "ENOENT") return undefined
		throw problem
	}
}

export const itemOf = (reference: string) => reference.split("/").slice(0, 4).join("/")

/** Where all secrets are that any project names. */
export function references({ general, projects }: Setups) {
	return [...new Set([general, ...Object.values(projects)].flatMap(({ secrets }) => Object.values(secrets)))].sort()
}
