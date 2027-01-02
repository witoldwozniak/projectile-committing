// Asks the program that delivers (crates/delivery) for the limits. It reads them for the whole app already, through the same code
// as the window, keeps an answer for a few minutes, and lets all who ask meanwhile wait for one. So nothing is asked of Claude's or
// ChatGPT's program from here.

import { closeSync, openSync } from "node:fs"
import { connect } from "node:net"
import { basename, dirname } from "node:path"

/** `Limit`, `Plan` and `Looked` in the crates `types` and `delivery`. All times are in milliseconds. */
export interface Limit {
	name: string
	/** From 0 to 100. */
	percent?: number
	renews?: number
	used_up: boolean
}
export interface Plan {
	name: string
	limits: Limit[]
}
export interface Looked {
	/** Missing when they were never read. */
	plans?: Plan[]
	/** How long ago they were read. */
	age?: number
	/** Why some plans aren't among them, a line for each reason. */
	missing?: string
	/** Why nothing could be read since. */
	refused?: string
}

/** It couldn't be asked. The message holds only our own words, so an agent may read it. */
export class Unasked extends Error {}

/** That program asks two others, each of which has half a minute. */
const PATIENCE_MS = 75_000
/** No answer is as long. */
const LONGEST = 4 * 1024 * 1024
/** The system takes no longer path for a socket, in bytes. With a long home folder it is reached through its folder, opened, as in
 * crates/sockets. */
const LONGEST_PATH = 107

export function ask(path: string, signal: AbortSignal, patience = PATIENCE_MS): Promise<Looked> {
	return new Promise((resolve, reject) => {
		const gone = () => new Unasked("The part of the app that reads the limits isn't running, so nothing is known of them now. Tell the user when it stays like that.")
		const end = (settle: () => void) => {
			if (over) return
			over = true
			clearTimeout(late)
			signal.removeEventListener("abort", stop)
			socket?.destroy()
			if (folder !== undefined) closeSync(folder)
			settle()
		}
		const fail = (problem: Error) => end(() => reject(problem))
		const stop = () => fail(new Unasked("The look at the limits was stopped."))
		let over = false
		let folder: number | undefined
		let socket: ReturnType<typeof connect> | undefined
		const late = setTimeout(() => fail(new Unasked("The part of the app that reads the limits didn't answer in time, so nothing is known of them now.")), patience)
		if (signal.aborted) return stop()
		signal.addEventListener("abort", stop)
		try {
			if (Buffer.byteLength(path) > LONGEST_PATH) folder = openSync(dirname(path), "r")
		} catch {
			return fail(gone())
		}
		socket = connect(folder === undefined ? path : `/proc/self/fd/${folder}/${basename(path)}`)
		socket.on("connect", () => socket!.write('"limits"\n'))
		socket.on("error", () => fail(gone()))
		for (const name of ["end", "close"]) socket.on(name, () => fail(gone()))
		let came = Buffer.alloc(0)
		socket.on("data", (piece: Buffer) => {
			came = Buffer.concat([came, piece])
			for (let at: number; !over && (at = came.indexOf("\n")) >= 0; came = came.subarray(at + 1)) {
				try {
					// It says much else, which is for windows.
					const { looked } = JSON.parse(came.subarray(0, at).toString("utf8"))
					if (looked) end(() => resolve(looked))
				} catch {
					fail(new Unasked("The answer about the limits can't be understood, so nothing is known of them now. Parts of the app may be of different versions."))
				}
			}
			if (came.length > LONGEST) fail(new Unasked("The answer about the limits is too long, so nothing is known of them now."))
		})
	})
}
