// What `bun run install-app` needs to build everything, all looked for before anything is built.

import { existsSync, statfsSync } from "node:fs"
import { homedir } from "node:os"
import { dirname, join } from "node:path"

/** The version that tracker/package.blood names. Blood changes between versions, so no other one counts. */
export const BLOOD = "0.0.25"
/** The oldest Clang that Blood takes. The tracker was built with 18, 21 and 22 too: Fedora 43 has 21, and Fedora 44 has 22. */
const CLANG = 16
/** Blood's installer at that version, and what it has to be, because it runs as the user. It checks what it downloads itself. */
export const INSTALLER = `https://raw.githubusercontent.com/anomalyco/blood/v${BLOOD}/tools/install/install.sh`
export const INSTALLER_SHA256 = "274a4dcb8b763c0f565110f77aa764f26b1d46dd071cbed569ecf195ede8adb3"

/** How to ask the computer. The tests have one of their own. */
export interface Computer {
	home: string
	/** `path`: where to look, in place of the PATH that this process has. */
	which(program: string, path?: string): string | null
	exists(path: string): boolean
	/** What it writes to its error output when it is run with this. */
	complains(program: string, arg: string): string
	/** How many bytes are free where `path` is, or will be. */
	free(path: string): number
	/** What `program --version` says, or nothing when it fails. */
	version(program: string): string
}

export const computer: Computer = {
	home: homedir(),
	which: (program, path) => Bun.which(program, path === undefined ? undefined : { PATH: path }),
	exists: existsSync,
	complains: (program, arg) => Bun.spawnSync([program, arg], { stdio: ["ignore", "ignore", "pipe"], env: { ...process.env, LC_ALL: "C" } }).stderr.toString(),
	free(path) {
		while (!existsSync(path)) path = dirname(path)
		const { bavail, bsize } = statfsSync(path)
		return bavail * bsize
	},
	version(program) {
		const { exitCode, stdout } = Bun.spawnSync([program, "--version"], { stdio: ["ignore", "pipe", "ignore"] })
		return exitCode === 0 ? stdout.toString() : ""
	},
}

/** Where Blood is, in the version that counts. */
export function blood(computer: Computer) {
	const own = join(computer.home, ".blood/toolchains", `v${BLOOD}`, "blood")
	if (computer.exists(own)) return own
	const found = computer.which("blood")
	return found && computer.version(found).startsWith(`blood ${BLOOD} `) ? found : undefined
}

/** Where the system has its programs. An administrator put them there, so no agent did. */
export const SYSTEM = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

/** `at`, with only the system's own programs. An update is built with no others (`update/tools.ts`). */
export const forBuilding = (at: Computer): Computer => ({ ...at, which: (program) => at.which(program, SYSTEM) })

/** The `cargo` that is there, and whether it is one of rustup. Only that one takes the version that rust-toolchain.toml names. Any
 * other takes `+` for a command of its own. */
export function rust(computer: Computer) {
	const cargo = computer.which("cargo")
	return { cargo, ours: cargo !== null && !/no such (sub)?command/.test(computer.complains(cargo, "+projectile-committing-asks")) }
}

/** Whether there is a Clang that Blood takes. */
export function hasClang(computer: Computer) {
	const clang = computer.which("clang")
	const version = clang && Number(/clang version (\d+)/.exec(computer.version(clang))?.[1])
	return Boolean(version) && Number(version) >= CLANG
}

/** What is missing besides Blood, in words for the person. Empty when nothing is. An update brings its own Rust, so there
 * `rusts` is false. */
export function missing(computer: Computer, rusts = true) {
	const needs: { what: string; packages: string[] }[] = []
	const { cargo, ours } = rusts ? rust(computer) : { cargo: null, ours: false }
	const other = cargo && !ours ? `. The one at ${cargo} always uses its own version of Rust` : ""
	if (rusts && (!cargo || other)) needs.push({ what: `Rust's \`cargo\`, as rustup installs it${other}`, packages: ["rustup"] })
	if (!computer.which("cc")) needs.push({ what: "a C compiler, `cc`", packages: ["gcc"] })
	if (!hasClang(computer)) needs.push({ what: `Clang ${CLANG} or newer, \`clang\``, packages: ["clang"] })
	if (!computer.which("ld.lld")) needs.push({ what: "LLVM's linker, `ld.lld`", packages: ["lld"] })
	if (needs.length === 0) return ""
	const packages = needs.flatMap((need) => need.packages)
	const rustup = packages.includes("rustup")
	return [
		"This is missing:",
		...needs.map((need) => `- ${need.what}`),
		"",
		`On Fedora: \`sudo dnf install ${packages.join(" ")}\`${rustup ? ", then `rustup-init` and a new terminal" : ""}`,
		`Elsewhere, your system's packages have mostly the same names.${rustup ? " Rust is at https://rustup.rs" : ""}`,
	].join("\n")
}

const GIGABYTE = 1e9
/** What everything takes the first time: Cargo's downloads and Zig's, what is built, Blood and the app. Measured, and a bit. */
const FIRST = 6 * GIGABYTE
/** What an update takes besides the first time, because it has its own Rust and Blood. Measured: 6.8 GB with all the rest. */
const OWN_TOOLS = 2 * GIGABYTE
/** What it takes when `built` is there. */
const AGAIN = 2 * GIGABYTE
/** The same for the phone's part, which comes on top. */
const PHONE_FIRST = 4 * GIGABYTE
const PHONE_AGAIN = GIGABYTE

/** What the person should know before it begins, and whether there is too little space for it. */
export function plan(computer: Computer, built: string, phone = false, ownTools = false) {
	// It comes last, so a first build that was stopped is still a first one.
	const again = computer.exists(join(built, "release/projectile-committing"))
	const [time, most] = again ? ["a few minutes, and up to 20 after a bigger update", AGAIN] : ["about 15 minutes, and longer with a slow connection", FIRST]
	const phoneAgain = computer.exists(join(built, "phone-small/wasm32-unknown-unknown/release/phone-page.wasm"))
	const space = most + (ownTools && !again ? OWN_TOOLS : 0) + (phone ? (phoneAgain ? PHONE_AGAIN : PHONE_FIRST) : 0)
	const least = Math.min(computer.free(built), computer.free(computer.home))
	const gigabytes = (bytes: number) => `${(bytes / GIGABYTE).toFixed(1).replace(".0", "")} GB`
	const more = phone ? ` The phone's part takes ${phoneAgain ? "up to" : "about"} 10 minutes more.` : ""
	const voice =
		'To talk with agents, voice also needs `pw-cat` of PipeWire (`pipewire-utils` on Fedora, `pipewire-bin` on Debian and Ubuntu) and Hex (https://anoma.ly/hex/). You can add both later: everything else works without them.'
	const said = `This takes ${time}.${more} It needs up to ${gigabytes(space)} of space. Ctrl+C stops it at any time, and the next start goes on from there.\n${voice}`
	return { said, tooLittle: least < space ? `Only ${gigabytes(least)} are free.` : undefined }
}

/** Downloads Blood's installer into `folder` and returns the command that runs it. Another Blood stays the one that `blood`
 * starts. */
export async function installer(computer: Computer, folder: string, get: (url: string) => Promise<Response> = fetch, sha256 = INSTALLER_SHA256) {
	const response = await get(INSTALLER)
	if (!response.ok) throw new Error(`${INSTALLER} answered ${response.status}.`)
	const script = await response.text()
	if (new Bun.CryptoHasher("sha256").update(script).digest("hex") !== sha256)
		throw new Error(`${INSTALLER} isn't the installer that this app knows, so it wasn't run.`)
	const file = join(folder, "install-blood.sh")
	await Bun.write(file, script)
	return ["sh", file, "--version", BLOOD, ...(computer.which("blood") ? ["--no-default"] : [])]
}

/** What Cargo, Zig, Blood and Bun say when a download failed, as far as it is known. */
const FAILED_DOWNLOAD =
	/unable to discover remote git server|could not resolve host|couldn't resolve host|NameServerFailure|UnknownHostName|ConnectionRefused|ConnectionResetByPeer|ConnectionTimedOut|failed to download|download of .* failed|failed to fetch|network failure|spurious network|could not download|bad HTTP response code|HTTP (429|5\d\d)|ENOTFOUND|ECONNREFUSED|ECONNRESET|ETIMEDOUT/i

/** One sentence when a program ended because it couldn't download something, from what it wrote last. */
export function noDownload(output: string) {
	const lines = Bun.stripANSI(output).split("\n")
	const at = lines.findLastIndex((line) => FAILED_DOWNLOAD.test(line))
	if (at < 0) return
	// The address is in that line, or near it.
	const near = [lines[at]!, ...lines.slice(at + 1, at + 4), ...lines.slice(Math.max(0, at - 3), at).reverse()]
	const host = near.map((line) => /https?:\/\/([\w.-]+)/.exec(line)?.[1]).find(Boolean)
	return `A download${host ? ` from ${host}` : ""} failed. Try again later: what is built already is kept, so it goes on from there.`
}
