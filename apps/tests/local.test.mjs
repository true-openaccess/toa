import { request as http } from "node:http"
import { test } from "node:test"
import assert from "node:assert/strict"
import { mkdtempSync, mkdirSync, symlinkSync, renameSync, writeFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { connect } from "./service.mjs"
test("loopback isolation, preview and real Format 3", async () => {
  const root = mkdtempSync(join(tmpdir(), "toa-input-"))
  const id = "ckt_draft-inverter"
  const dir = join(root, id)
  try {
    mkdirSync(dir)
    writeFileSync(join(dir, "toa.yaml"), "toa: 1\ntype: ckt\ntitle: Example\n")
    writeFileSync(join(dir, "ckt.yaml"), "subckt: inv\nform: ideal\nfiles: {netlist: [inv.sp]}\n")
    writeFileSync(join(dir, "inv.sp"), "* example\n.subckt inv a y\nR1 a y 1k\n.ends inv\n")
    mkdirSync(join(dir, "parts"))
    writeFileSync(join(dir, "parts", "readme.txt"), "inside")
    await connect(root, async ({ url, post, request }) => {
      const page = await fetch(url.origin)
      assert.match(page.headers.get("content-security-policy"), /frame-ancestors 'none'/)
      assert.equal((await post({}, { "X-TOA-Key": "wrong" })).status, 403)
      const hostStatus = await new Promise((resolve, reject) => {
        const req = http(url.origin, { headers: { Host: "example.org" } }, (res) => {
          res.resume()
          resolve(res.statusCode)
        })
        req.on("error", reject)
        req.end()
      })
      assert.equal(hostStatus, 403)
      assert.equal((await post({}, { Origin: "https://example.org" })).status, 403)
      assert.equal((await post({ action: "file", id, file: "../secret" })).status, 400)
      for (const file of ["../secret", "missing", "parts", "C:/Windows/notepad.exe"]) {
        assert.equal((await post({ action: "open_file", id, file })).status, 400)
      }
      assert.equal((await post({ action: "handoff_folder", id, file: root })).status, 400)
      for (const file of [
        "favicon.svg",
        "favicon-32.png",
        "apple-touch-icon.png",
        "toa-logo.svg",
        "toa-logo-dark.svg",
      ]) {
        const r = await fetch(url.origin + "/" + file)
        assert.equal(r.status, 200)
        assert.match(r.headers.get("content-type"), /^image\//)
      }
      const snap = await request({ action: "snapshot" })
      assert.equal(snap.objects[0].id, id)
      writeFileSync(join(dir, "toa.yaml"), "toa: 1\ntype: ckt\ntitle: Revised\n")
      assert.equal((await request({ action: "snapshot" })).objects[0].manifest.title, "Example")
      // A browser cannot redirect reload to a different filesystem root.
      const fresh = await request({ action: "reload", file: "../elsewhere" })
      assert.equal(fresh.objects[0].manifest.title, "Revised")
      assert.equal((await request({ action: "snapshot" })).objects[0].manifest.title, "Revised")
      assert.equal((await post({ action: "reveal", id: "unknown" })).status, 400)
      assert.equal((await request({ action: "file", id, file: "inv.sp" })).text.slice(0, 1), "*")
      const r = await request({ action: "export", id, mode: "rnl" })
      assert.equal(r.data.format, 3)
      assert.equal(r.data.entries.length, 1)
      renameSync(join(dir, "parts"), join(root, "moved"))
      symlinkSync(join(root, "moved"), join(dir, "parts"), "junction")
      for (const action of ["file", "open_file"])
        assert.equal((await post({ action, id, file: "parts/readme.txt" })).status, 400)
    })
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
})
