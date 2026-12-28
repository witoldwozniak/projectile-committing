// What `bun run install-app` needs to build everything, all looked for before anything is built.

import { existsSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"

/** The version that tracker/package.blood names. Blood changes between versions, so no other one counts. */
export const BLOOD = "0.0.25"
/** The oldest Clang that Blood takes. The tracker was built with 18, 21 and 22 too: Fedora 43 has 21, and Fedora 44 has 22. */
const CLANG = 16
/** Blood's installer at that version, and what it has to be, because it runs as the user. It checks what it downloads itself. */
export const INSTALLER = `https://raw.githubusercontent.com/anomalyco/blood/v${BLOOD}/tools/install/install.sh`
const INSTALLER_SHA256 = "274a4dcb8b763c0f565110f77aa764f26b1d46dd071cbed569ecf195ede8adb3"

/** How to ask the computer. The tests have one of their own. */
export interface Computer {
	home: string
	which(program: string): string | null
	exists(path: string): boolean
	/** What `program --version` says, or nothing when it fails. */
	version(program: string): string
}

export const computer: Computer = {
	home: homedir(),
	which: (program) => Bun.which(program),
	exists: existsSync,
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

/** What is missing besides Blood, in words for the person. Empty when nothing is. */
export function missing(computer: Computer) {
	const needs: { what: string; packages: string[] }[] = []
	if (!computer.which("cargo")) needs.push({ what: "Rust's `cargo`", packages: ["rustup"] })
	if (!computer.which("cc")) needs.push({ what: "a C compiler, `cc`", packages: ["gcc"] })
	const clang = computer.which("clang")
	const version = clang && Number(/clang version (\d+)/.exec(computer.version(clang))?.[1])
	if (!version || version < CLANG) needs.push({ what: `Clang ${CLANG} or newer, \`clang\``, packages: ["clang"] })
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

/** Downloads Blood's installer into `folder` and returns the command that runs it. Another Blood stays the one that `blood`
 * starts. */
export async function installer(computer: Computer, folder: string, get: (url: string) => Promise<Response> = fetch) {
	const response = await get(INSTALLER)
	if (!response.ok) throw new Error(`${INSTALLER} answered ${response.status}.`)
	const script = await response.text()
	if (new Bun.CryptoHasher("sha256").update(script).digest("hex") !== INSTALLER_SHA256)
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
