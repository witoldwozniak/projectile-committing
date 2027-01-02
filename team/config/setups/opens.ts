// What the agents' sign-in at Proton Pass was made to open. The page "Set up" writes it down when it makes one
// (../../setup/agents.ts), because only the user's own sign-in could ask Proton Pass for it. It holds names and no secret.

import { createHash } from "node:crypto"
import { lstatSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs"
import { join } from "node:path"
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

const TRIAL = "proton-pass-try-"
/** No trial takes that long. */
const OLD_MS = 60 * 60 * 1000

/** A new folder in the app's data folder to try a sign-in in. Whoever makes it deletes it. */
export const trialFolder = (data: string) => mkdtempSync(join(data, TRIAL))

/** Deletes the folders of trials that were cut off, such as by a loss of power: each holds a session with its key. One that is
 * newer may belong to a trial that goes on, and stays for the next time. */
export function clearTrials(data: string) {
	for (const name of readdirSync(data)) {
		if (!name.startsWith(TRIAL) || !/^[A-Za-z0-9]{6}$/.test(name.slice(TRIAL.length))) continue
		const folder = join(data, name)
		try {
			const found = lstatSync(folder)
			if (found.isDirectory() && Date.now() - found.mtimeMs > OLD_MS) rmSync(folder, { recursive: true, force: true })
		} catch (problem) {
			// Another one may have deleted it just now. What can't be deleted mustn't keep anybody from signing in.
			if ((problem as NodeJS.ErrnoException).code !== "ENOENT") console.error(`setups: ${folder}, where a sign-in for Proton Pass was tried, can't be deleted: ${(problem as Error).message}`)
		}
	}
}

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
