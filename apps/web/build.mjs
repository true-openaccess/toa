import { execFileSync } from "node:child_process"
import { readFileSync, cpSync, copyFileSync, readdirSync, writeFileSync } from "node:fs"
import { homedir } from "node:os"
import { resolve } from "node:path"
import { fileURLToPath } from "node:url"
process.chdir(fileURLToPath(new URL(".", import.meta.url)))
const root = resolve("../..")
const targetDir = resolve(process.env.CARGO_TARGET_DIR || root + "/target")
const home = homedir()
const prefixes = [
  [home, "/user"],
  [resolve(process.env.CARGO_HOME || home + "/.cargo"), "/cargo"],
  [root, "/src"],
  [targetDir, "/build"],
]
if (process.env.CARGO_BUILD_BUILD_DIR) prefixes.push([resolve(process.env.CARGO_BUILD_BUILD_DIR), "/build"])
// rustc applies the last matching prefix. Put nested paths last.
prefixes.sort(([a], [b]) => a.length - b.length)
const flags = prefixes.map(([from, to]) => "--remap-path-prefix=" + from + "=" + to)
const targets = { "unknown-unknown": "core", wasip1: "export" }
if (!process.argv.includes("--skip-build"))
  execFileSync(
    "cargo",
    [
      "build",
      "--locked",
      "--release",
      "-p",
      "toa-viewer-wasm",
      ...Object.keys(targets).flatMap((t) => ["--target", "wasm32-" + t]),
    ],
    {
      stdio: "inherit",
      env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") },
    },
  )
// Include the complete shared module graph, including symbol.js and symbol-model.js.
cpSync("../viewer-ui", "dist", { recursive: true })
for (const file of ["runtime.js", "wasi.js", "worker.js"]) copyFileSync(file, "dist/" + file)
for (const [target, name] of Object.entries(targets)) {
  const bytes = readFileSync(resolve(targetDir, "wasm32-" + target + "/release/toa_viewer_wasm.wasm"))
  const text = bytes.toString("latin1").replaceAll("\\", "/").toLowerCase()
  if (
    prefixes.some(([path]) => text.includes(Buffer.from(path).toString("latin1").replaceAll("\\", "/").toLowerCase())) ||
    /(?:[a-z]:\/users|\/home|\/users)\/[^/\0]+\/|\/home\/runner\/work\//.test(text)
  )
    throw Error(name + ".wasm contains an absolute build or user path")
  writeFileSync("dist/" + name + ".wasm", bytes)
}
const example = "../../examples/official"
cpSync(example, "dist/example", { recursive: true })
writeFileSync(
  "dist/example.json",
  JSON.stringify(
    readdirSync(example, { recursive: true, withFileTypes: true })
      .filter((e) => e.isFile())
      .map((e) => (e.parentPath + "/" + e.name).replaceAll("\\", "/").split("official/").at(-1)),
  ),
)
writeFileSync(
  "dist/index.html",
  readFileSync("dist/index.html", "utf8").replace("<head>", '<head><meta name="toa-web">'),
)
