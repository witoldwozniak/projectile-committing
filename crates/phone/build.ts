// Builds the page for the phone into target/phone, for `projectile-committing-phone serve`.
//
//   bun crates/phone/build.ts [--quick]
//
// It needs the wasm-bindgen program in the version that Cargo.lock names, in target/tools/bin or in the PATH.
// `--quick` leaves out what only makes the page smaller, for trying a change.

import { $, Glob } from "bun"
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { brotliCompressSync, constants, gzipSync } from "node:zlib"

const quick = process.argv.includes("--quick")
const root = join(import.meta.dir, "../..")
const page = join(import.meta.dir, "page")
const out = join(root, "target/phone")

const version = /name = "wasm-bindgen"\nversion = "(.+)"/.exec(readFileSync(join(root, "Cargo.lock"), "utf8"))![1]!
const own = join(root, "target/tools/bin/wasm-bindgen")
const bindgen = existsSync(own) ? own : "wasm-bindgen"
const found = await $`${bindgen} --version`.nothrow().quiet().text().catch(() => "")
if (found.trim() !== `wasm-bindgen ${version}`) {
	console.error(`wasm-bindgen ${version} is needed, and ${found.trim() || "none"} is there. Install it with:`)
	console.error(`  cargo install wasm-bindgen-cli --version ${version} --locked --root target/tools`)
	process.exit(1)
}

// A profile of its own would have to stand in the workspace's Cargo.toml. For the desktop these settings would be wrong.
const small = quick
	? {}
	: { CARGO_PROFILE_RELEASE_OPT_LEVEL: "s", CARGO_PROFILE_RELEASE_LTO: "fat", CARGO_PROFILE_RELEASE_CODEGEN_UNITS: "1", CARGO_PROFILE_RELEASE_PANIC: "abort" }
// With other settings Cargo would build everything anew each time, so they get a folder of their own.
const target = join(root, "target", quick ? "." : "phone-small")
await $`cargo build --release --locked --target wasm32-unknown-unknown -p phone --bin phone-page --target-dir ${target}`
	.cwd(root)
	.env({ ...process.env, ...small })

mkdirSync(join(root, "target"), { recursive: true })
const fresh = mkdtempSync(join(root, "target/phone-new-"))
const files = join(fresh, "files")
const program = join(target, "wasm32-unknown-unknown/release/phone-page.wasm")
await $`${bindgen} --target web --no-typescript --remove-name-section --remove-producers-section --out-dir ${files} --out-name app ${program}`

async function script(name: string, define: Record<string, string> = {}) {
	const built = await Bun.build({ entrypoints: [join(page, name)], target: "browser", minify: true, define })
	if (!built.success) throw new AggregateError(built.logs, `${name} doesn't build`)
	return await built.outputs[0]!.text()
}
writeFileSync(join(files, "start.js"), await script("start.ts"))

// The files of a version stand in a folder that is named after what is in them, so they can be kept forever.
const names = [...new Glob("**/*").scanSync({ cwd: files })].sort()
const hash = new Bun.CryptoHasher("sha256")
for (const name of names) hash.update(name).update(readFileSync(join(files, name)))
const build = `v-${hash.digest("hex").slice(0, 16)}`
renameSync(files, join(fresh, build))

// Rune colors code with a program of its own, which it looks for beside the page.
const metadata = await $`cargo metadata --locked --format-version 1`.cwd(root).quiet().json()
const highlights = metadata.packages.find((one: { name: string }) => one.name === "rune-highlights")
const vendor = join(highlights.manifest_path, "../vendor")
for (const name of new Glob("*").scanSync({ cwd: vendor })) {
	// With its license, for whoever passes the page on.
	const to = name.endsWith(".wasm") ? name : `highlights-${name}`
	copyFileSync(join(vendor, name), join(fresh, to))
}

const kept = [...names.map((name) => `${build}/${name}`), "highlights.wasm"]
writeFileSync(join(fresh, "worker.js"), await script("worker.ts", { BUILD: JSON.stringify(build), FILES: JSON.stringify(kept) }))
writeFileSync(join(fresh, "index.html"), readFileSync(join(page, "index.html"), "utf8").replace("BUILD/start.js", `${build}/start.js`))
for (const name of ["app.webmanifest", "icon-180.png", "icon-192.png", "icon-512.png"]) copyFileSync(join(page, name), join(fresh, name))

let first = 0
for (const name of new Glob("**/*").scanSync({ cwd: fresh })) {
	if (!/\.(html|js|wasm|webmanifest)$/.test(name)) continue
	const plain = readFileSync(join(fresh, name))
	const quality = quick ? 4 : 11
	const params = { [constants.BROTLI_PARAM_QUALITY]: quality, [constants.BROTLI_PARAM_LGWIN]: 24, [constants.BROTLI_PARAM_SIZE_HINT]: plain.length }
	const packed = brotliCompressSync(plain, { params })
	writeFileSync(join(fresh, `${name}.br`), packed)
	writeFileSync(join(fresh, `${name}.gz`), gzipSync(plain, { level: quick ? 4 : 9 }))
	first += packed.length
	if (name.endsWith("app_bg.wasm")) console.log(`The program is ${mb(plain.length)}, and ${mb(packed.length)} on its way to the phone.`)
}
rmSync(out, { recursive: true, force: true })
renameSync(fresh, out)
console.log(`The first load is ${mb(first)}. The page is in ${out}`)

function mb(bytes: number) {
	return `${(bytes / 1e6).toFixed(1)} MB`
}
