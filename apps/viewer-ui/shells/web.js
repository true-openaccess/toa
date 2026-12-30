import { rnlChannel } from "./online.js"
export { mountLayout, layoutViewer } from "./online.js"
export const openRnl = rnlChannel(window)
const worker = new Worker(new URL("../worker.js", import.meta.url), { type: "module" })
let seq = 0
const pending = new Map()
worker.onmessage = ({ data: { id, result, error } }) => {
  const job = pending.get(id)
  pending.delete(id)
  if (error) job.reject(Error(error))
  else job.resolve(result)
}
worker.onerror = (e) => {
  for (const job of pending.values()) job.reject(Error(e.message))
  pending.clear()
}
export function request(q) {
  return new Promise((resolve, reject) => {
    const id = ++seq
    pending.set(id, { resolve, reject })
    worker.postMessage({ id, q })
  })
}
async function walk(entry, prefix, files) {
  const path = prefix + entry.name
  if (entry.isFile) {
    files.push([path, await new Promise((ok, no) => entry.file(ok, no))])
    return
  }
  const reader = entry.createReader()
  for (;;) {
    const next = await new Promise((ok, no) => reader.readEntries(ok, no))
    if (!next.length) break
    for (const child of next) await walk(child, path + "/", files)
  }
}
export function init(reload) {
  const input = document.createElement("input")
  input.type = "file"
  input.webkitdirectory = true
  input.multiple = true
  input.onchange = () => {
    reload(
      "folder",
      [...input.files].map((f) => [f.webkitRelativePath, f]),
    )
    input.value = ""
  }
  window.addEventListener("dragover", (e) => e.preventDefault())
  window.addEventListener("drop", async (e) => {
    e.preventDefault()
    const files = []
    for (const entry of [...e.dataTransfer.items].map((i) => i.webkitGetAsEntry()).filter(Boolean))
      await walk(entry, "", files)
    if (files.length) reload("folder", files)
  })
  return () => input.click()
}
