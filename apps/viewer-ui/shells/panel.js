import { t } from "../lang.js"

const encode = (s) => new TextEncoder().encode(s)
const hex = (bytes) => [...new Uint8Array(bytes)].map((n) => n.toString(16).padStart(2, "0")).join("")
let db, slot, key, pack
const proof = async (s) => hex(await crypto.subtle.sign("HMAC", key, encode(s)))

function store(data) {
  return new Promise((resolve, reject) => {
    const transaction = db.transaction("libraries", data ? "readwrite" : "readonly")
    const table = transaction.objectStore("libraries")
    const op = data ? table.put(data, slot) : table.get(slot)
    transaction.oncomplete = () => resolve(op.result)
    transaction.onabort = () => reject(transaction.error)
  })
}

export async function init() {
  const secret = sessionStorage.getItem("toa.panel")
  if (!secret) throw Error("Open the private URL from --panel-push in this tab.")
  key = await crypto.subtle.importKey("raw", encode(secret), { name: "HMAC", hash: "SHA-256" }, false, [
    "sign",
  ])
  slot = await proof("storage")
  if (!navigator.serviceWorker.controller) {
    const registration = await navigator.serviceWorker.register("./panel-sw.js")
    const worker = registration.installing
    if (worker) {
      await new Promise((resolve, reject) => {
        const check = () => {
          if (worker.state === "activated") resolve()
          if (worker.state === "redundant") reject(Error("Could not cache the offline panel."))
        }
        worker.addEventListener("statechange", check)
        check()
      })
    }
    await navigator.serviceWorker.ready
  }
  db = await new Promise((resolve, reject) => {
    const open = indexedDB.open("toa-panel", 1)
    open.onupgradeneeded = () => open.result.createObjectStore("libraries")
    open.onsuccess = () => resolve(open.result)
    open.onerror = () => reject(open.error)
  })
  pack = await store()
  for (const key of ["theme", "lang"]) {
    if (pack && sessionStorage.getItem("toa.panel.manual." + key) === slot + ":" + pack.rev)
      delete pack[key]
  }
}
export const revision = () => pack?.rev || 0
export const preferences = () => ({ lang: pack?.lang, theme: pack?.theme })
// A manual choice supersedes this push's override, including on offline reload.
export function clearOverride(key) {
  if (pack?.[key] == null) return
  delete pack[key]
  // A full IndexedDB rewrite can lose the race with an immediate page reload.
  sessionStorage.setItem("toa.panel.manual." + key, slot + ":" + pack.rev)
}
export function request(q) {
  if (q.action === "snapshot") return pack?.snapshot || { objects: [], catalog: {}, warnings: [] }
  if (q.action !== "file") throw Error(t("panelOnly"))
  const members = pack?.previews[q.id]
  return members && Object.hasOwn(members, q.file)
    ? { text: members[q.file] }
    : { text: null, message: t("panelOnly") }
}

async function post(path, value, auth) {
  const headers = { "Content-Type": "application/json" }
  if (auth) headers.Authorization = "Bearer " + auth
  const response = await fetch("/panel/" + path, {
    method: "POST",
    headers,
    body: JSON.stringify(value),
    cache: "no-store",
    credentials: "omit",
    redirect: "error",
    signal: AbortSignal.timeout(path === "probe" ? 3000 : 15000),
  })
  if (response.status === 204) return null
  if (!response.ok) throw Error("Panel unavailable")
  return response.json()
}

// The port can be reused by unrelated processes. Check the listener's proof
// before exchanging a command or a receipt, even on the original origin.
export function listen(api, refresh) {
  let delay = 250
  let completed
  async function poll() {
    try {
      const nonce = hex(crypto.getRandomValues(new Uint8Array(16)))
      const peer = await post("probe", { nonce })
      if (!peer || peer.proof !== (await proof("server:" + nonce + ":" + peer.id))) return
      const { id } = peer
      if (completed?.id !== id) {
        const data = await post("take", { rev: revision() }, await proof("take:" + id))
        let result
        if (data.snapshot) {
          try {
            await store(data)
            pack = data
            await refresh()
            result = { ok: true, persisted: true }
          } catch (error) {
            result = { ok: false, reason: "storage", error: error.message }
          }
        } else result = await api.run(data.command, data.args)
        completed = { id, result }
      }
      await post("done", completed.result, await proof("done:" + id))
      delay = 250
    } catch {
      // No listener between commands is the normal offline state.
    } finally {
      setTimeout(poll, delay)
      delay = Math.min(2500, delay * 1.5)
    }
  }
  poll()
}
