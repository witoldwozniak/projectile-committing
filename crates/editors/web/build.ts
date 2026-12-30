// Builds the page of each editor into <editor>/dist, which is in Git: whoever builds the app needs neither bun nor the
// network. `--check` only says whether dist is what the sources make. dist/licenses.txt has the license of every package
// that went in, and a package without one that this app can take stops the build.
import { existsSync } from "node:fs"
import { mkdir, readdir, rm } from "node:fs/promises"
import { dirname, extname, join } from "node:path"
import { gunzipSync, gzipSync } from "node:zlib"
import { build, type Plugin } from "esbuild"

const here = import.meta.dir

/** What an editor takes over beside its page: files by the path they are served at, and packages that it does without. */
export interface Setup {
  files?: Record<string, string>
  without?: Record<string, string>
  /** Text in the built page to put something else in place of, such as an address in the network. */
  instead?: Record<string, string>
  /** What is changed in a file of a package, by the end of its path: each text, which has to be there once, and what comes in
   * its place. */
  changes?: Record<string, [text: string, instead: string][]>
}

/** What the plan allows: MIT, Apache 2.0 and the like. */
const allowed = new Set(["MIT", "Apache-2.0", "ISC", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "Zlib", "Unlicense", "CC0-1.0"])

/** The file in licenses/ for a package that comes without one. The texts there are from its repository. */
const elsewhere = (name: string) =>
  name.startsWith("@radix-ui/") ? "radix-ui" : name.startsWith("@univerjs/") ? "univer" : name.replace(/^@.*\//, "")

/** The licenses of the packages that `inputs` are from. */
async function licenses(inputs: string[]) {
  const folders = new Set(inputs.flatMap((path) => path.match(/^.*node_modules\/(@[^/]+\/)?[^/]+/)?.[0] ?? []))
  const all = [...folders].sort().map(async (folder) => {
    const about = await Bun.file(join(here, folder, "package.json")).json()
    const { name, version } = about
    // Old packages have a list.
    const license = about.license ?? about.licenses?.map((one: { type: string }) => one.type).join(" OR ")
    // "(MPL-2.0 OR Apache-2.0)" lets us pick.
    const names = String(license).replace(/[()]/g, "").split(" OR ")
    if (!names.some((name) => name.split(" AND ").every((one) => allowed.has(one))))
      throw new Error(`${name} ${version} has the license ${license}`)
    const file = (await readdir(join(here, folder))).find((file) => /^(licen[cs]e|copying)/i.test(file))
    const kept = file ? join(here, folder, file) : join(here, "licenses", `${elsewhere(name)}.txt`)
    let text = existsSync(kept) ? await Bun.file(kept).text() : ""
    if (!text) {
      // Some have it at the end of what they say about themselves.
      const readme = (await readdir(join(here, folder))).find((file) => /^readme/i.test(file))
      const about = readme ? await Bun.file(join(here, folder, readme)).text() : ""
      text = about.match(/^#+ *licen[cs]e\b[\s\S]*/im)?.[0] ?? ""
    }
    if (!/permission|redistribution and use|apache license|zero|public domain|creative commons/i.test(text))
      throw new Error(`${name} ${version} comes without the text of its license: put it into licenses/`)
    return `${name} ${version}: ${license}\n\n${text.trim()}\n`
  })
  return (await Promise.all(all)).join(`\n${"-".repeat(80)}\n\n`)
}

const mimes: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".woff2": "font/woff2",
  ".svg": "image/svg+xml",
  ".png": "image/png",
}

/** Every file of the page of `editor`, by its path. */
async function page(editor: string) {
  const setup: Setup = (await import(join(here, editor, "setup.ts"))).default
  const without: Plugin = {
    name: "without",
    setup({ onResolve, onLoad }) {
      for (const [end, changes] of Object.entries(setup.changes ?? {}))
        onLoad({ filter: new RegExp(`/${end.replaceAll(".", "\\.")}$`) }, async ({ path }) => {
          let contents = await Bun.file(path).text()
          for (const [text, instead] of changes) {
            if (contents.split(text).length !== 2) throw new Error(`${editor}: ${end} doesn't have this once any more: ${text}`)
            contents = contents.replace(text, () => instead)
          }
          return { contents, loader: "js" }
        })
      for (const [name, instead] of Object.entries(setup.without ?? {}))
        onResolve({ filter: new RegExp(`^${name}$`) }, () => ({ path: join(here, editor, instead) }))
    },
  }
  const { outputFiles, metafile } = await build({
    entryPoints: [join(here, editor, "main.tsx")],
    entryNames: "[name]",
    bundle: true,
    minify: true,
    write: false,
    metafile: true,
    outdir: "/",
    format: "esm",
    target: "chrome120",
    legalComments: "eof",
    conditions: ["production"],
    define: { "process.env.NODE_ENV": '"production"', "process.env.IS_PREACT": '"false"' },
    // The page has its fonts beside it (`Setup.files`).
    external: ["*.woff2"],
    plugins: [without],
    absWorkingDir: here,
  })
  const files = new Map<string, Uint8Array>()
  files.set("index.html", await Bun.file(join(here, editor, "index.html")).bytes())
  for (const file of outputFiles) files.set(file.path.slice(1), file.contents)
  let script = new TextDecoder().decode(files.get("main.js"))
  for (const [text, instead] of Object.entries(setup.instead ?? {})) {
    if (!script.includes(text)) throw new Error(`${editor}: ${text} isn't in the page any more`)
    script = script.replaceAll(text, instead)
  }
  files.set("main.js", new TextEncoder().encode(script))
  for (const [path, from] of Object.entries(setup.files ?? {})) files.set(path, await Bun.file(join(here, from)).bytes())
  const sorted = new Map([...files].sort(([a], [b]) => (a < b ? -1 : 1)))
  return { files: sorted, licenses: await licenses(Object.keys(metafile.inputs)) }
}

/** The list that Rust takes in, as rustfmt likes it. */
function list(paths: Iterable<string>) {
  const entries = [...paths].map((path) => {
    const mime = mimes[extname(path)]
    if (!mime) throw new Error(`no type for ${path}`)
    return `    Asset { path: "${path}", mime: "${mime}", gzip: include_bytes!("${path}.gz") },\n`
  })
  return `[\n${entries.join("")}]\n`
}

const check = process.argv.includes("--check")
const folders = await readdir(here, { withFileTypes: true })
const editors = folders.filter((one) => one.isDirectory() && existsSync(join(here, one.name, "setup.ts")))
let stale = false
for (const { name } of editors) {
  const dist = join(here, name, "dist")
  const { files, licenses } = await page(name)
  const assets = `&${list(files.keys())}`
  if (check) {
    const same = async (path: string, wanted: Uint8Array) => {
      const file = Bun.file(join(dist, `${path}.gz`))
      return (await file.exists()) && Buffer.from(wanted).equals(gunzipSync(await file.bytes()))
    }
    const all = await Promise.all([...files].map(([path, wanted]) => same(path, wanted)))
    const read = (path: string) => Bun.file(join(dist, path)).text().catch(() => "")
    if ((await read("assets.rs")) !== assets || (await read("licenses.txt")) !== licenses || all.includes(false)) {
      console.error(`${name}/dist isn't what its sources make: run bun build.ts`)
      stale = true
    }
    continue
  }
  await rm(dist, { recursive: true, force: true })
  let size = 0
  for (const [path, contents] of files) {
    const zipped = gzipSync(contents, { level: 9 })
    size += zipped.length
    await mkdir(dirname(join(dist, path)), { recursive: true })
    await Bun.write(join(dist, `${path}.gz`), zipped)
  }
  await Bun.write(join(dist, "assets.rs"), assets)
  await Bun.write(join(dist, "licenses.txt"), licenses)
  console.log(`${name}: ${files.size} files, ${Math.round(size / 1024)} KB`)
}
if (stale) process.exit(1)
