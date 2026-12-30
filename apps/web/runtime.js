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
