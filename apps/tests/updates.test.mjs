import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import test from "node:test"
import {
  checkUpdates, compareVersions, homepage, newestRelease, releases, repository, updateContent,
} from "../viewer-ui/updates.js"

const release = (tag_name, props) => ({ tag_name, draft: false, prerelease: false, ...props })
const fake = (data) => async () => Response.json(data)

test("stable viewer tags use semantic ordering and ignore build metadata", () => {
  assert.equal(compareVersions("0.10.0", "0.9.99"), 1)
  assert.equal(compareVersions("0.1.1", "1.0.0"), -1)
  assert.equal(compareVersions("0.1.1+ci.23", "0.1.1"), 0)
  const skipped = [
    ...["v0.3.3", "spec-0.3-r1", "viewer-v1.0.0-rc.1", "viewer-v01.2.3", "viewer-v2.0",
      "viewer-v2.3.4/", "viewer-v1.0.0?x", "viewer-v1.0.0+bad..metadata", " viewer-v2.0.0", null].map((s) => release(s)),
    release("viewer-v3.0.0", { draft: true }),
    release("viewer-v4.0.0", { prerelease: true }),
  ]
  assert.equal(newestRelease(skipped), null)
  assert.deepEqual(newestRelease([...skipped, release("viewer-v0.2.2"),
    release("viewer-v0.10.0", { html_url: "https://invalid.example/" }), release("viewer-v0.9.0")]),
    { version: "0.10.0", url: releases + "/tag/viewer-v0.10.0" })
})

test("manual check uses a fixed endpoint and reports newer, equal and older versions", async () => {
  const request = async (url, options) => {
    assert.equal(url, "https://api.github.com/repos/true-openaccess/toa/releases?per_page=30")
    assert.equal(options.headers.Accept, "application/vnd.github+json")
    assert.equal(options.cache, "no-store")
    assert.equal(options.credentials, "omit")
    assert.ok(options.signal instanceof AbortSignal)
    return Response.json([release("viewer-v0.1.1")])
  }
  const result = await checkUpdates("0.1.0", request)
  assert.equal(result.status, "updateAvailable")
  const html = updateContent("0.1.0", result)
  assert.match(html, /0\.1\.0/)
  assert.match(html, /0\.1\.1/)
  assert.ok(html.includes('href="' + releases + '/tag/viewer-v0.1.1"'))
  assert.equal((await checkUpdates("0.1.1", request)).status, "updateCurrent")
  assert.equal((await checkUpdates("0.1.2", request)).status, "updateAhead")
})

test("timeouts, API errors and rate limits offer the fixed releases page", async () => {
  const pending = (_, { signal }) => new Promise((_, reject) => {
    signal.addEventListener("abort", () => reject(signal.reason))
  })
  for (const [status, request] of [
    ["updateTimeout", pending],
    ["updateOffline", async () => { throw TypeError("offline") }],
    ["updateLimited", async () => new Response("", { status: 403, headers: { "x-ratelimit-remaining": "0" } })],
    ["updateFailed", async () => new Response("", { status: 502 })],
    ["updateFailed", fake({})],
    ["updateMissing", fake([release("v0.3.3")])],
  ]) {
    assert.deepEqual(await checkUpdates("0.1.0", request, 10), { status, url: releases })
  }
})

test("About and update links match the desktop allowlist and both network policies", () => {
  assert.equal(homepage, "https://true-openaccess.github.io/toa/")
  assert.equal(repository, "https://github.com/true-openaccess/toa")
  const read = (path) => readFileSync(path, "utf8")
  const native = read("apps/desktop/src/main.rs").split("#[tauri::command]")[0]
  for (const url of [homepage, repository, releases, releases + "/tag/viewer-v"])
    assert.ok(native.includes('"' + url + '"'))
  const app = read("apps/viewer-ui/app.js")
  assert.ok(app.includes("true-openaccess.github.io/toa</a>"))
  assert.ok(!(app + native).includes(["true-openaccess", "org"].join(".")))
  const csp = JSON.parse(read("apps/desktop/tauri.conf.json")).app.security.csp
  assert.ok(csp.includes("connect-src ipc: http://ipc.localhost https://api.github.com;"))
  assert.ok(read("crates/toa-viewer-serve/src/http.rs").includes("connect-src 'self' https://api.github.com;"))
})
