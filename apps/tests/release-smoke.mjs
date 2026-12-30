// Exercise the packaged binary without a display or a system browser.
import assert from "node:assert/strict"
import { execFileSync } from "node:child_process"
import { resolve } from "node:path"
import { connect } from "./service.mjs"

const [, , binary, version, variant] = process.argv
assert.ok(binary && version && ["desktop", "local"].includes(variant))
const exe = resolve(binary)
const desktop = variant === "desktop"
const name = desktop ? "toa-viewer" : "toa-viewer-local"
for (const flag of ["--version", "-V"]) {
  const output = execFileSync(exe, [flag], { encoding: "utf8", windowsHide: true, timeout: 60000 })
  assert.equal(output.trim(), name + " " + version + " (TOA 0.3)")
}
if (desktop) {
  for (const flag of ["--help", "-h"]) {
    const help = execFileSync(exe, [flag], { encoding: "utf8", windowsHide: true, timeout: 60000 })
    assert.match(help, /Usage: toa-viewer/)
    assert.match(help, /--serve INPUT/)
  }
}
delete process.env.TOA_DESKTOP
process.env[desktop ? "TOA_DESKTOP" : "TOA_LOCAL"] = exe
await connect(resolve("examples/official"), async ({ request, url }) => {
  const index = await fetch(url.origin)
  assert.ok(index.ok)
  assert.match(await index.text(), /id="menubar"/)
  const snapshot = await request({ action: "snapshot" })
  assert.ok(snapshot.objects.length > 0)
})
console.log(name + " " + version + " passed version and loopback checks")
