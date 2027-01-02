// What a start from the app menu says while it takes long: nobody sees anything else of it. The window is
// `crates/app/src/starting.rs`.

/** So long after the click the window comes when the start waits for something outside, such as the network. The
 * window itself takes a moment, and then something is on the screen within two seconds. */
const WAITS_MS = 1200
/** Such a wait has to last this long, or the window would only flash up. */
const LASTS_MS = 600
/** Otherwise it comes this late: in a normal start nobody sees it. */
const SLOW_MS = 3000
/** The app's own window takes a moment to draw, and this one stays until then. */
const LEAVES_MS = 700
/** How the program ends when this side ended it. Another end than 0 or this means that it couldn't say anything. */
const OVER = 14

export class Starting {
	#says = "Projectile Committing starts."
	#window: Bun.Subprocess<"pipe", "ignore", "ignore"> | undefined
	#over = false
	readonly #since = Date.now()
	#later: Timer
	#shows = false

	/** `closed` is called when the user closes the window, and `mute` when it can't be opened, with what it would have said. */
	constructor(
		readonly closed: () => void,
		readonly mute: (says: string) => void,
		readonly command = ["projectile-committing", "--starting"],
	) {
		this.#later = setTimeout(() => void this.#show(), SLOW_MS)
	}

	/** Says what is waited for now. `outside`: it isn't the app's own work. */
	step(says: string, outside: boolean) {
		if (!this.#over && !this.#shows) {
			clearTimeout(this.#later)
			const passed = Date.now() - this.#since
			this.#later = setTimeout(() => void this.#show(), outside ? Math.max(WAITS_MS - passed, LASTS_MS) : Math.max(SLOW_MS - passed, 0))
		}
		this.#says = says
		this.#say()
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
		this.#write(JSON.stringify({ step: { says: this.#says } }))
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
		this.#shows = true
		try {
			this.#window = Bun.spawn(this.command, { stdio: ["pipe", "ignore", "ignore"] })
			this.#say()
			const window = this.#window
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
