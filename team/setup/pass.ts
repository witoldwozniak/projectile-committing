// Proton Pass' own program. It is no package of any system, so it comes from Proton. What Proton's own script does is done
// here: that one also needs `jq`, and takes whatever version is the newest at the moment.

import { chmodSync, linkSync, mkdirSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { Problem } from "../problem.ts"
import type { At, Row } from "./rows.ts"

/** The version that this app was tried with, and the checksum that Proton gives for it in
 * https://proton.me/download/pass-cli/versions.json. It updates itself with `pass-cli update`. */
export const PASS = {
	version: "2.8.2",
	url: "https://proton.me/download/pass-cli/2.8.2/pass-cli-linux-x86_64",
	sha256: "c23dd5acb5acbc66a6a19741c2e3f36080e949c2e753e23ecf4ced95b8cbe555",
}
/** For the whole download. */
const PATIENCE_MS = 600_000

export function passCli(pass = PASS): Row {
	return {
		id: "pass-cli",
		group: "extra",
		title: "Proton Pass' program",
		why: "The app keeps GitHub's token and the secrets of your projects in Proton Pass, and reads them with `pass-cli`.",
		async check(at) {
			if (at.computer.which("pass-cli")) return { state: "there" }
			const other = unseen(at)
			if (other) return { state: "missing", says: `${other} is there already, but the app doesn't find it, because its folder isn't in PATH. Add the folder there, then sign out of the desktop and in again.` }
			return {
				state: "missing",
				says: "Missing: `pass-cli`.",
				button: "Install",
				shows: `Downloads version ${pass.version} from ${new URL(pass.url).host} (about 60 MB) to ~/.local/bin. It needs no password.`,
			}
		},
		async do(at, _, say) {
			if (at.computer.which("pass-cli")) return
			const taken = (path: string) => new Problem(`${path} is there already, so nothing was changed.`)
			const other = unseen(at)
			if (other) throw taken(other)
			say(`Downloading ${pass.url}`)
			const program = await at.fetch(pass.url, { signal: AbortSignal.timeout(PATIENCE_MS) })
				.then(async (response) => (response.ok ? response.bytes() : Promise.reject(new Error(`it answered ${response.status}`))))
				.catch((problem: Error) => {
					throw new Problem(`The download from ${new URL(pass.url).host} failed: ${problem.message}. Nothing was installed. Try again when the connection is back.`)
				})
			if (new Bun.CryptoHasher("sha256").update(program).digest("hex") !== pass.sha256)
				throw new Problem("What was downloaded isn't the program that this app knows, so it wasn't installed.")
			mkdirSync(folder(at), { recursive: true })
			// In place only once it is complete.
			const partial = join(folder(at), `.pass-cli-${process.pid}`)
			try {
				writeFileSync(partial, program)
				chmodSync(partial, 0o755)
				// Unlike a move, it never takes the place of a file.
				linkSync(partial, join(folder(at), "pass-cli"))
			} catch (problem) {
				throw (problem as NodeJS.ErrnoException).code === "EEXIST" ? taken(join(folder(at), "pass-cli")) : problem
			} finally {
				rmSync(partial, { force: true })
			}
			say(`Saved ${join(folder(at), "pass-cli")}`)
			if (!at.computer.which("pass-cli")) throw new Problem(`It is in ${folder(at)}, but isn't found there. Close the app and open it again.`)
		},
	}
}

/** One that is on this computer, but where programs aren't looked for. */
function unseen(at: At) {
	const home = at.computer.home
	const folders = [folder(at), join(home, "bin"), join(home, ".cargo/bin"), "/usr/local/bin", "/usr/bin", "/snap/bin", "/home/linuxbrew/.linuxbrew/bin", join(home, ".nix-profile/bin"), "/nix/var/nix/profiles/default/bin"]
	return folders.map((folder) => join(folder, "pass-cli")).find((path) => at.computer.exists(path))
}

/** Where Proton's own script puts it too. The app looks for programs there (`desktop/files.ts`). */
const folder = (at: At) => join(at.computer.home, ".local/bin")
