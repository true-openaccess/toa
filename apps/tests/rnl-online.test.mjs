import { test } from "node:test"
import assert from "node:assert/strict"
import { randomUUID } from "node:crypto"
import { inlineFormat3 } from "../web/runtime.js"
import { rnlChannel, rnlViewer } from "../viewer-ui/shells/online.js"

test("inline the export graph and search targets without changing the download", () => {
  const unit = {
    src: "./nested/ckt/device.sp", member: "old", label: "device", definitions: ["x"],
    symbol: "ifc/symbol.rnl", uses: ["x"], baseDir: "ckt",
    redirects: { include: { sub: "ckt/sub/custom.ext" }, package: { x: { versions: { "1.0": "pkg/x.rnl" } } } },
  }
  const manifest = {
    format: 3, files: { "device/main.sp": unit },
    paths: [{ path: "symbols", for: ["package"] }, { path: "models/", for: ["include"] }],
  }
  const files = new Map([
    "nested/ckt/device.sp", "nested/ckt/sub/custom.ext", "ifc/symbol.rnl", "pkg/x.rnl",
    "symbols/a.rnl", "models/sub/device.inc", "models/private.md", "symbols2/other.rnl",
  ].map((name) => [name, Buffer.from("Ω " + name)]))
  const result = inlineFormat3(manifest, files, { ckt: "nested/ckt" })
  const { src, member, ...metadata } = unit
  assert.deepEqual(result.files["device/main.sp"], { ...metadata, text: "Ω nested/ckt/device.sp" })
  assert.equal(unit.member, "old")
  for (const path of ["ifc/symbol.rnl", "pkg/x.rnl", "symbols/a.rnl"])
    assert.deepEqual(result.files[path], { format: "rnl", text: "Ω " + path })
  assert.equal(result.files["ckt/sub/custom.ext"].text, "Ω nested/ckt/sub/custom.ext")
  assert.equal(result.files["models/sub/device.inc"].text, "Ω models/sub/device.inc")
  assert.equal(Object.keys(result.files).length, 6)
  for (const file of Object.values(result.files)) assert.ok(!("src" in file || "member" in file))
  files.delete("nested/ckt/device.sp")
  assert.throws(() => inlineFormat3(manifest, files), /Missing/)
  files.set("nested/ckt/device.sp", Uint8Array.of(255))
  assert.throws(() => inlineFormat3(manifest, files), TypeError)
})

const origin = new URL(rnlViewer).origin
const ready = { type: "ready", features: ["opener", "manifestObject"], maxOpenBytes: 67108864 }
const manifest = { format: 3, files: { "a.sp": { text: "模拟" } } }
const tick = () => new Promise((resolve) => setImmediate(resolve))

function popup(timeout = 1000) {
  const events = new Set()
  const sent = []
  const win = {
    focus() { this.focused = true },
    postMessage(message, target) {
      assert.equal(target, origin)
      sent.push(message)
    },
  }
  const host = {
    crypto: { randomUUID }, location: { origin: "https://example.org" }, opens: 0,
    addEventListener: (_, fn) => events.add(fn),
    removeEventListener: (_, fn) => events.delete(fn),
    open(url, name) {
      this.opens++
      assert.equal(name, "rnl-viewer")
      const params = new URL(url).searchParams
      assert.equal(params.get("api"), "1")
      assert.equal(params.get("origin"), this.location.origin)
      this.token = params.get("token")
      assert.ok(this.token)
      return win
    },
  }
  function emit(data, overrides = {}) {
    for (const fn of events)
      fn({ data: { rnl: 1, token: host.token, ...data }, origin, source: win, ...overrides })
  }
  return { open: rnlChannel(host, timeout), host, win, sent, emit, events }
}

test("open synchronously, authenticate ready and loaded, then reuse the window", async () => {
  const { open, host, win, sent, emit, events } = popup()
  const first = open(() => manifest)
  assert.equal(host.opens, 1)
  await tick()
  emit(ready, { origin: "https://example.org" })
  emit(ready, { source: {} })
  emit({ ...ready, token: "wrong" })
  emit({ ...ready, rnl: 2 })
  assert.equal(sent.length, 0)
  emit(ready)
  emit(ready)
  assert.equal(sent.length, 1)
  const { requestId } = sent[0]
  assert.ok(requestId)
  assert.deepEqual(sent[0], { rnl: 1, token: host.token, type: "open", requestId, manifest })
  emit({ type: "loaded", requestId: "wrong" })
  assert.equal(events.size, 1)
  emit({ type: "loaded", requestId, errors: 0 })
  await first
  const second = open(() => manifest)
  await tick()
  assert.equal(host.opens, 1)
  assert.ok(win.focused)
  assert.notEqual(sent[1].requestId, requestId)
  emit({ type: "error", requestId: sent[1].requestId, message: "rejected" })
  await assert.rejects(second, /rejected/)
  assert.equal(events.size, 0)
})

test("blocked, unsupported, oversized and timed-out opens report fallback reasons", async () => {
  const blocked = popup()
  blocked.host.open = () => null
  assert.throws(() => blocked.open(() => manifest), /popupBlocked/)
  for (const [reply, reason] of [
    [{ ...ready, features: [] }, /rnlUnsupported/],
    [{ ...ready, maxOpenBytes: 1 }, /rnlTooLarge/],
    [null, /webTimeout/],
  ]) {
    const { open, emit, events, sent } = popup(50)
    const result = open(() => manifest)
    if (reply) emit(reply)
    await assert.rejects(result, reason)
    assert.equal(events.size, 0)
    assert.equal(sent.length, 0)
  }
})
