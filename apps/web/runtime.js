import { sandbox } from "./wasi.js"
const encoder = new TextEncoder()
export async function project(module, files, query) {
  const host = query ? sandbox(files) : null
  const { exports: w } = await WebAssembly.instantiate(module, host?.imports || {})
  host?.attach(w.memory)
  function input(a, b = new Uint8Array()) {
    const p = w.reserve(a.length + b.length)
    const dest = new Uint8Array(w.memory.buffer, p, a.length + b.length)
    dest.set(a)
    dest.set(b, a.length)
  }
  if (query) input(encoder.encode(JSON.stringify(query)))
  else
    for (const [path, bytes] of files) {
      const name = encoder.encode(path)
      input(name, bytes)
      w.add(name.length)
    }
  const n = w.execute()
  const value = JSON.parse(new TextDecoder().decode(new Uint8Array(w.memory.buffer, w.output(), n)))
  if (value.error) throw Error(value.error)
  return value
}

// TOA's Rust exporter owns the graph and logical names. Resolve its physical
// paths only against the selected virtual library, never against a URL.
export function inlineFormat3(manifest, files, paths = {}) {
  const result = Object.create(null)
  const decoder = new TextDecoder("utf-8", { fatal: true })
  const clean = (path) => path.replace(/^\.\//, "").replace(/\/$/, "")
  function source(logical) {
    const [id, ...parts] = logical.split("/")
    return Object.hasOwn(paths, id) ? [paths[id], ...parts].join("/") : logical
  }
  function add(logical, path, unit = {}) {
    if (Object.hasOwn(result, logical)) return
    const bytes = files.get(clean(path))
    if (!bytes) throw Error("Missing RNL source: " + path)
    if (bytes.includes(0)) throw Error("Binary RNL source: " + path)
    const { src, member, ...metadata } = unit
    if (!metadata.format && /\.rnl$/i.test(logical)) metadata.format = "rnl"
    result[logical] = { ...metadata, text: decoder.decode(bytes) }
  }
  for (const [logical, unit] of Object.entries(manifest.files)) {
    add(logical, unit.src ?? source(logical), unit)
  }
  for (const unit of Object.values(manifest.files)) {
    const refs = [unit.symbol, ...Object.values(unit.redirects?.include ?? {})]
    for (const pkg of Object.values(unit.redirects?.package ?? {}))
      refs.push(...Object.values(pkg.versions ?? {}))
    for (const ref of refs) {
      if (typeof ref === "string") add(ref, source(ref))
    }
  }
  // Include search targets without forwarding unrelated library files such
  // as source lists, test scripts, reports or layout data.
  for (const rule of manifest.paths ?? []) {
    const dir = clean(rule.path)
    const prefix = dir === "." || !dir ? "" : dir + "/"
    for (const path of files.keys()) {
      if (!path.startsWith(prefix)) continue
      const include = /\.(inc|lib|sp|spi|spice|cir|ckt|scs|sc|mdl|mod|va|vams)$/i.test(path)
      if (/\.rnl$/i.test(path) || (rule.for.includes("include") && include)) add(path, path)
    }
  }
  return { ...manifest, files: result }
}
