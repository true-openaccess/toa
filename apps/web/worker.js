import { inlineFormat3, project } from "./runtime.js"
const modules = new Map()
async function load(name) {
  if (!modules.has(name))
    modules.set(name, WebAssembly.compile(await (await fetch("./" + name + ".wasm")).arrayBuffer()))
  return modules.get(name)
}
let files, paths, objects
async function run(q) {
  if (q.action === "snapshot" || q.action === "example" || q.action === "folder") {
    const next = new Map()
    if (q.files) {
      const single = q.files.some(([p]) => p.split("/").length === 2 && p.endsWith("/toa.yaml"))
      const roots = new Set(q.files.map(([p]) => p.split("/")[0]))
      for (const [name, file] of q.files) {
        if (name.split("/").includes(".git")) continue
        const rel = name.slice(name.indexOf("/") + 1)
        next.set(!single && roots.size === 1 ? rel : name, new Uint8Array(await file.arrayBuffer()))
      }
    } else {
      const names = await (await fetch("./example.json")).json()
      await Promise.all(
        names.map(async (name) =>
          next.set(name, new Uint8Array(await (await fetch("./example/" + name)).arrayBuffer())),
        ),
      )
    }
    const result = await project(await load("core"), next)
    files = next
    paths = result.paths
    objects = new Map(result.snapshot.objects.map((o) => [o.id, o]))
    return result.snapshot
  }
  const path = paths[q.id]
  if (!path) throw Error("Unknown object")
  if (q.action === "file") {
    if (!Object.hasOwn(objects.get(q.id).files, q.file)) throw Error("Unknown file")
    const src = files.get(path + "/" + q.file),
      truncated = src.length > 131072
    const bytes = src.subarray(0, 131072)
    let text = null
    if (!bytes.includes(0))
      try {
        text = new TextDecoder("utf-8", { fatal: true }).decode(bytes, { stream: truncated })
      } catch {}
    return { text, truncated }
  }
  const library = files,
    directories = paths
  const data = await project(await load("export"), library, { path, mode: q.mode, entry: q.entry })
  if (q.action === "inlineRnl") return inlineFormat3(data, library, directories)
  return { data, name: q.mode === "rnl" ? "library.rnl.json" : "workspace-envelope.json" }
}
self.onmessage = async ({ data: { id, q } }) => {
  try {
    self.postMessage({ id, result: await run(q) })
  } catch (e) {
    self.postMessage({ id, error: String(e) })
  }
}
