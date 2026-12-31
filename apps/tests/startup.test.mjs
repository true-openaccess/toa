import { test } from "node:test"
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { createHash } from "node:crypto"
import { start } from "../viewer-ui/startup.js"

test("the first frame has inline styling allowed by both native CSPs", () => {
  const html = readFileSync("apps/viewer-ui/index.html", "utf8")
  for (const tag of ["style", "script"]) {
    const content = html.split("<" + tag + ">")[1].split("</" + tag + ">")[0]
    const hash = "sha256-" + createHash("sha256").update(content).digest("base64")
    for (const path of ["apps/desktop/tauri.conf.json", "crates/toa-viewer-serve/src/http.rs"])
      assert.ok(readFileSync(path, "utf8").includes(hash))
  }
  const config = JSON.parse(readFileSync("apps/desktop/tauri.conf.json", "utf8"))
  assert.ok(html.includes('id="startup-version">v' + config.version + "</small>"))
  assert.doesNotMatch(html, /rel="stylesheet"/)
})

test("startup releases the page after success, boot failure or snapshot failure", async () => {
  for (const failure of ["", "paint", "snapshot"]) {
    const events = []
    const doc = {
      getElementById: (id) => ({ remove: () => events.push(id) }),
      body: { classList: { remove: (name) => events.push(name) } },
    }
    const step = (name) => async () => {
      events.push(name)
      if (name === failure) throw Error(name)
    }
    const result = start(doc, step("paint"), step("snapshot"))
    if (failure) await assert.rejects(result, { message: failure })
    else await result
    assert.deepEqual(events.slice(-2), ["startup", "starting"])
    assert.equal(events[0], "paint")
    if (failure !== "paint") assert.equal(events[1], "snapshot")
  }
})
