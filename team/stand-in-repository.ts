// For tests: a small stand-in for this repository, which the real `install.ts` builds in a moment. It has the real start
// scripts, and programs that only say their version. The tools that build are stand-ins too.

import { chmodSync, cpSync, mkdirSync, writeFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { START } from "./desktop/files.ts"
import { BLOOD } from "./needs.ts"
import type { Sources } from "./update/tools.ts"

const HERE = import.meta.dir
const BLOODS = `folder="$HOME/.blood/toolchains/v${BLOOD}"
mkdir -p "$folder"
printf '#!/bin/sh\\n[ "$1" = pkg ] || echo tracker > "$4"\\n' > "$folder/blood"
chmod +x "$folder/blood"\n`

export class StandInRepository {
	/** What a build may find, and nothing of the user's own. */
	readonly env: Record<string, string>

	/** Everything is in `home`, the clone in its folder `clone`. */
	constructor(readonly home: string, readonly folder = join(home, "clone")) {
		this.env = {
			HOME: home,
			PATH: `${join(home, "tools")}:/usr/bin:/bin`,
			GIT_CONFIG_GLOBAL: "/dev/null",
			GIT_CONFIG_NOSYSTEM: "1",
			...Object.fromEntries(["AUTHOR", "COMMITTER"].flatMap((who) => [[`GIT_${who}_NAME`, "Test"], [`GIT_${who}_EMAIL`, "test@example.com"]])),
		}
		for (const file of ["install.ts", "desktop", "config", ...START]) this.#copy(join("team", file))
		this.#copy("crates/delivery/plugin")
		// One package that is there already, because Bun takes no list without any.
		this.write("team/config/nothing/package.json", `{ "name": "nothing", "version": "1.0.0" }\n`)
		this.write("team/package.json", JSON.stringify({ name: "stand-in", private: true, dependencies: { nothing: "file:./config/nothing" } }))
		cpSync(join(HERE, "stand-in.lock"), join(this.folder, "team/bun.lock"))
		this.write("tracker/package.blood", "")
		this.write(".gitignore", "target\nnode_modules\n")
		// It fails when the version says so, and leaves its programs where Cargo does.
		this.write("rust-toolchain.toml", `[toolchain]\nchannel = "1.0.0"\n`)
		this.tool("cargo", `case "$1" in +*) echo "toolchain isn't installed" >&2; exit 1;; esac
		echo "$PWD $*" >> "${home}/cargo-ran"
		for word in "$@"; do [ "$before" != --manifest-path ] || cd "$(dirname "$word")"; before=$word; done
		[ ! -e broken ] || { echo "error: it is broken" >&2; exit 101; }
		while [ "$1" != --target-dir ]; do shift; done
		echo "    Building [===>   ] 2/4: window" >&2
		if [ -e slow ]; then echo $$ > "${home}/building"; sleep 60 & wait; fi
		mkdir -p "$2/release"
		for name in projectile-committing projectile-committing-delivery projectile-committing-voice; do
			{ echo "#!/bin/sh"; echo "echo $(cat version)"; } > "$2/release/$name"; chmod +x "$2/release/$name"
		done`)
		this.tool("cc", "")
		this.tool("ld.lld", "")
		this.tool("clang", 'echo "clang version 21.1.0"')
		Bun.spawnSync(["sh", "-c", BLOODS], { env: this.env })
	}

	/** Installers for an update, which put these tools into the home that they run in. `rustup` writes down where it ran. */
	sources(): Sources {
		const rustup = `#!/bin/sh
		mkdir -p "$HOME/.cargo/bin"
		cp "${this.home}/tools/cargo" "$HOME/.cargo/bin/cargo"
		{ echo "#!/bin/sh"; echo 'mkdir -p "$HOME/.rustup/toolchains/1.0.0-x86_64"; echo "$PWD $*" >> "${this.home}/rustup-ran"'; } > "$HOME/.cargo/bin/rustup"
		chmod +x "$HOME/.cargo/bin/rustup"\n`
		const sha256 = (text: string) => new Bun.CryptoHasher("sha256").update(text).digest("hex")
		return { get: async (address) => new Response(address.includes("rustup") ? rustup : BLOODS), rustup: sha256(rustup), blood: sha256(BLOODS) }
	}

	#copy(path: string) {
		mkdirSync(dirname(join(this.folder, path)), { recursive: true })
		cpSync(join(HERE, "..", path), join(this.folder, path), { recursive: true, filter: (from) => !from.includes("node_modules") })
	}

	tool(name: string, does: string) {
		mkdirSync(join(this.home, "tools"), { recursive: true })
		writeFileSync(join(this.home, "tools", name), `#!/bin/sh\n${does}\n`)
		chmodSync(join(this.home, "tools", name), 0o755)
	}

	write(path: string, text: string) {
		mkdirSync(dirname(join(this.folder, path)), { recursive: true })
		writeFileSync(join(this.folder, path), text)
	}

	git(...args: string[]) {
		const { exitCode, stdout, stderr } = Bun.spawnSync(["git", ...args], { cwd: this.folder, env: this.env })
		if (exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${stderr}`)
		return stdout.toString().trim()
	}

	/** Commits a version whose programs say its name, and returns the commit. `more` are other files. */
	version(name: string, more: Record<string, string> = {}) {
		if (this.#fresh) this.git("init", "--quiet", "--initial-branch=main")
		this.#fresh = false
		this.write("version", name)
		for (const [path, text] of Object.entries(more)) this.write(path, text)
		this.git("add", "--all")
		this.git("commit", "--quiet", "--message", name)
		return this.git("rev-parse", "HEAD")
	}
	#fresh = true

	/** Runs the installer as the user does. */
	async install(...args: string[]) {
		const child = Bun.spawn([process.execPath, join(this.folder, "team/install.ts"), ...args], { cwd: join(this.folder, "team"), env: this.env, stdio: ["ignore", "pipe", "pipe"] })
		const [out, errors, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited])
		return { out, errors, code }
	}
}
