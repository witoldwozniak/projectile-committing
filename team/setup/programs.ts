// The programs that the app starts and that come as packages of the system. Only packages that are named here are ever
// installed.

import { noDownload } from "../needs.ts"
import { Problem } from "../problem.ts"
import type { At, Row, State } from "./rows.ts"

export interface Program {
	/** What the app starts. */
	program: string
	/** In words for the user. */
	is: string
	/** Its package on Fedora, and on Debian and Ubuntu. */
	packages: { fedora: string; debian: string }
}

const GIT: Program = { program: "git", is: "Git", packages: { fedora: "git", debian: "git" } }
const GH: Program = { program: "gh", is: "GitHub's `gh`", packages: { fedora: "gh", debian: "gh" } }
const NOTIFY: Program = { program: "notify-send", is: "`notify-send`", packages: { fedora: "libnotify", debian: "libnotify-bin" } }
const SETPRIV: Program = { program: "setpriv", is: "`setpriv`", packages: { fedora: "util-linux", debian: "util-linux" } }
const PIPEWIRE = { fedora: "pipewire-utils", debian: "pipewire-bin" }
const PLAY: Program = { program: "pw-play", is: "`pw-play`", packages: PIPEWIRE }
const CAT: Program = { program: "pw-cat", is: "`pw-cat`", packages: PIPEWIRE }

/** By their full paths: whatever has the same name in a folder of the user, where an agent can write, never gets to ask for
 * the password. */
export const PKEXEC = "/usr/bin/pkexec"
export const DNF = "/usr/bin/dnf"
/** A Fedora whose system is one picture, such as Kinoite. `dnf` changes nothing there. */
const IMAGE = "/run/ostree-booted"

/** Systems with all of Fedora's packages. */
const FEDORAS = ["fedora", "nobara", "ultramarine"]

/** Which packages this system has. */
function system(at: At) {
	const release = at.read("/etc/os-release") ?? ""
	const names = (key: string) => (new RegExp(`^${key}="?([^"\\n]*)"?$`, "m").exec(release)?.[1] ?? "").split(" ")
	// Red Hat's and its like call themselves like Fedora, but have no `gh`.
	if (FEDORAS.includes(names("ID")[0]!)) return "fedora"
	const ids = [...names("ID"), ...names("ID_LIKE")]
	return ids.includes("debian") || ids.includes("ubuntu") ? "debian" : undefined
}

function missing(at: At, programs: Program[]) {
	const gone = programs.filter(({ program }) => !at.computer.which(program))
	const packages = (of: "fedora" | "debian") => [...new Set(gone.map(({ packages }) => packages[of]))]
	return { gone, packages }
}

export function check(at: At, programs: Program[]): State {
	const { gone, packages } = missing(at, programs)
	if (gone.length === 0) return { state: "there" }
	const lacks: State = { state: "missing", says: `Missing: ${gone.map(({ is }) => is).join(", ")}.` }
	switch (system(at)) {
		case "fedora": {
			const names = packages("fedora")
			if (at.computer.exists(IMAGE)) return { ...lacks, says: `${lacks.says} Restart the computer after this command.`, copy: `sudo rpm-ostree install ${names.join(" ")}` }
			if (!at.computer.exists(PKEXEC) || !at.computer.exists(DNF)) return { ...lacks, copy: `sudo dnf install ${names.join(" ")}` }
			return { ...lacks, button: "Install", shows: `Your desktop asks for your password and runs: dnf install -y ${names.join(" ")}. With -y, what they need in turn comes too, without another question.` }
		}
		case "debian":
			return { ...lacks, copy: `sudo apt install ${packages("debian").join(" ")}` }
		default:
			return { ...lacks, says: `${lacks.says} Install them with your system's packages. On Fedora these are called ${packages("fedora").join(", ")}.` }
	}
}

export async function install(at: At, programs: Program[], say: (line: string) => void) {
	// What is missing now, and not what was when the row was drawn.
	if (check(at, programs).button === undefined) return
	// Only the desktop asks, in its own dialog, and never a terminal that the app may have been started from.
	const { code, errors } = await at.run([PKEXEC, "--disable-internal-agent", DNF, "install", "-y", ...missing(at, programs).packages("fedora")], say, { whole: true })
	// pkexec's own: the dialog was closed. Or the password was wrong, nobody may do this, or nobody can be asked, and only its words tell the
	// last one apart.
	if (code === 126) throw new Problem("Nothing was installed, because the password wasn't given.")
	if (code === 127 && /authentication agent/i.test(errors)) throw new Problem(`Nothing was installed, because your desktop couldn't ask for your password. It said: ${errors.trim()}`)
	if (code === 127) throw new Problem(`Nothing was installed. The password may have been wrong, or your user may not install programs.${errors.trim() && ` The system said: ${errors.trim()}`}`)
	if (code !== 0) throw new Problem(noDownload(errors) ? "A download failed, so nothing was installed. Try again when the connection is back." : "`dnf` couldn't install them. What it said is below.")
	const { gone } = missing(at, programs)
	if (gone.length > 0) throw new Problem(`\`dnf\` ended well, but ${gone.map(({ is }) => is).join(", ")} still can't be found.`)
}

function row(programs: Program[], words: Pick<Row, "id" | "group" | "title" | "why">): Row {
	return { ...words, check: async (at) => check(at, programs), do: (at, _, say) => install(at, programs, say) }
}

export const uses = row([GIT, GH, NOTIFY, SETPRIV], {
	id: "programs",
	group: "start",
	title: "Programs that the team uses",
	why: "Git keeps every version of your files, `gh` talks to GitHub, `notify-send` tells you when an agent needs you, and `setpriv` ends the team's programs with the app.",
})

export const sound = row([PLAY, CAT], {
	id: "sound",
	group: "extra",
	title: "Sound",
	why: "The app's sounds and talking with agents need two programs of PipeWire.",
})
