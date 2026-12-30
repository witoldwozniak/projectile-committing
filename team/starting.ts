// What a start from the app menu says while it takes long: nobody sees anything else of it. The window is
// `crates/app/src/starting.rs`.

/** So soon there is a window, either the app's or this one. */
const SHOWS_MS = 1200
/** The app's own window takes a moment to draw, and this one stays until then. */
const LEAVES_MS = 700
/** How the program ends when this side ended it. Another end than 0 or this means that it couldn't say anything. */
const OVER = 14

export class Starting {
	#says = "Projectile Committing starts."
	#label: string | undefined
	#without = new AbortController()
	#window: Bun.Subprocess<"pipe", "pipe", "ignore"> | undefined
	#over = false
	readonly #later: Timer

	/** `closed` is called when the user closes the window, and `mute` when it can't be opened, with what it would have said. */
	constructor(
		readonly closed: () => void,
		readonly mute: (says: string) => void,
	) {
		this.#later = setTimeout(() => void this.#show(), SHOWS_MS)
	}

	/** Says what is waited for now. With `label`, a button of that name goes on without it, which the signal tells. */
	step(says: string, label?: string): AbortSignal {
		;[this.#says, this.#label, this.#without] = [says, label, new AbortController()]
		this.#say()
		return this.#without.signal
	}

	/** The user clicked on the icon again. */
	front() {
		this.#write('"front"')
	}

	/** Something of the app is on the screen by now, or the start failed. */
	end() {
		if (this.#over) return
		this.#over = true
		clearTimeout(this.#later)
		setTimeout(() => this.#window?.stdin.end(), LEAVES_MS).unref()
	}

	#say() {
		this.#write(JSON.stringify({ step: { says: this.#says, without: this.#label } }))
	}

	#write(line: string) {
		const input = this.#window?.stdin
		if (!input) return
		try {
			input.write(`${line}\n`)
			// It may just be closing.
			void Promise.resolve(input.flush()).catch(() => {})
		} catch {}
	}

	async #show() {
		try {
			this.#window = Bun.spawn(["projectile-committing", "--starting"], { stdio: ["pipe", "pipe", "ignore"] })
			this.#say()
			const window = this.#window
			for await (const part of window.stdout.pipeThrough(new TextDecoderStream())) if (part.includes("without")) this.#without.abort()
			const code = await window.exited
			this.#window = undefined
			if (this.#over || code === OVER) return
			if (code === 0) this.closed()
			else this.mute(this.#says)
		} catch {
			this.#window = undefined
			if (!this.#over) this.mute(this.#says)
		}
	}
}
