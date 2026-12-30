// Exercise the packaged binary without a WebView, display server or external network.
import assert from "node:assert/strict"
import { execFile, execFileSync } from "node:child_process"
import { createHmac, randomBytes } from "node:crypto"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs"
import { createServer, request as http } from "node:http"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { setTimeout as delay } from "node:timers/promises"
import { promisify } from "node:util"

const [, , binary, version] = process.argv
assert.ok(binary && version)
const exe = resolve(binary)
const options = { encoding: "utf8", windowsHide: true, timeout: 60000 }
for (const flag of ["--version", "-V"])
  assert.equal(execFileSync(exe, [flag], options).trim(), "toa-viewer " + version + " (TOA 0.3)")
for (const flag of ["--help", "-h"]) {
  const help = execFileSync(exe, [flag], options)
  for (const name of ["--panel-push", "--panel-exec", "--agent-exec", "--agent-bridge"])
    assert.ok(help.includes(name))
}

const env = { ...process.env }
delete env.TOA_PANEL_KEY
delete env.TOA_AGENT_KEY
for (const args of [["--port", "65536"], ["--key", "bad"], ["--url-file"]]) {
  const failure = await promisify(execFile)(exe, ["--agent-bridge", ...args], { ...options, env }).catch(
    (e) => e,
  )
  assert.equal(failure.code, 2)
}
async function cli(args, expected = 0) {
  const result = await promisify(execFile)(exe, args, { ...options, env }).catch((e) => e)
  assert.equal(result.code ?? 0, expected, "Unexpected exit for " + args[0])
  const lines = result.stdout.trim().split("\n")
  assert.equal(lines.length, 1)
  for (const key of [env.TOA_PANEL_KEY, env.TOA_AGENT_KEY])
    if (key) assert.ok(!result.stdout.includes(key) && !result.stderr.includes(key))
  return JSON.parse(lines[0])
}
for (const args of [
  ["--panel-exec", "state"],
  ["--agent-exec", "--port", "0", "health"],
  ["--panel-push", "--no-browser", "--key", "short", "."],
  ["--panel-exec", "--port", "42", "--timeout", "121", "state"],
  ["--agent-exec", "--port", "42", "select", "--json", "clear=maybe"],
])
  assert.equal((await cli(args, 2)).reason, "arguments")

const root = mkdtempSync(join(tmpdir(), "toa-panel-"))
const file = join(root, "launch")
const input = join(root, ".workspace")
const object = "doc_draft-sample"
const dir = join(input, object)
mkdirSync(dir, { recursive: true })
writeFileSync(join(dir, "toa.yaml"), "toa: 1\ntype: doc\ntitle: Example\n")
writeFileSync(join(dir, "note.txt"), "test")
writeFileSync(join(dir, "binary.gds"), Buffer.from([0, 1, 2]))
writeFileSync(join(dir, "large.txt"), "x".repeat(131073))

async function waitFor(read) {
  for (let i = 0; i < 400; i++) {
    const value = await read()
    if (value) return value
    await delay(50)
  }
  throw Error("Panel readiness timeout")
}

try {
  const push = cli(["--panel-push", "--no-browser", "--url-file", file, input])
  const url = new URL(await waitFor(() => existsSync(file) && readFileSync(file, "utf8")))
  if (process.platform !== "win32") assert.equal(statSync(file).mode & 0o777, 0o600)
  assert.equal(url.search, "?shell=panel")
  assert.equal(url.hostname, "127.0.0.1")
  const key = new URLSearchParams(url.hash.slice(1)).get("k")
  assert.ok(key)
  env.TOA_PANEL_KEY = key
  const sign = (text) => createHmac("sha256", key).update(text).digest("hex")
  async function post(path, value, auth) {
    const headers = { Origin: url.origin, "Content-Type": "application/json", Connection: "close" }
    if (auth) headers.Authorization = "Bearer " + auth
    return fetch(url.origin + "/panel/" + path, { method: "POST", headers, body: JSON.stringify(value) })
  }
  async function receive(rev, check) {
    const nonce = randomBytes(16).toString("hex")
    const peer = await waitFor(() => post("probe", { nonce }).catch(() => null))
    const { id, proof } = await peer.json()
    assert.ok(proof === sign("server:" + nonce + ":" + id))
    assert.equal((await post("take", {}, "invalid")).status, 403)
    const data = await (await post("take", { rev }, sign("take:" + id))).json()
    check(data)
    const result = { ok: true, persisted: true, rev: data.rev }
    assert.ok((await post("done", result, sign("done:" + id))).ok)
  }
  const local = "localhost:" + url.port
  const ip = "127.0.0.1:" + url.port
  for (const [host, origin, expected] of [
    [local, local, 200],
    [ip, ip, 200],
    [local, ip, 403],
    [ip, local, 403],
    [local, "example.org", 403],
    ["example.org", "example.org", 403],
  ]) {
    const status = await new Promise((resolve, reject) => {
      const req = http(
        url.origin + url.search,
        {
          agent: false,
          headers: { Host: host, Origin: "http://" + origin, Connection: "close" },
        },
        (response) => {
          response.on("end", () => resolve(response.statusCode))
          response.resume()
        },
      )
      req.on("error", (error) => reject(new Error(host + " / " + origin + ": " + error.message)))
      req.end()
    })
    assert.equal(status, expected)
  }
  const page = await fetch(url.origin + url.search)
  assert.match(page.headers.get("content-security-policy"), /connect-src 'self';.*frame-ancestors 'none'/)
  assert.match(await page.text(), /id="menubar"/)
  await receive(0, (data) => {
    assert.equal(data.snapshot.objects[0].id, object)
    assert.equal(data.previews[object]["note.txt"], "test")
    assert.ok(!("binary.gds" in data.previews[object]) && !("large.txt" in data.previews[object]))
  })
  const receipt = await push
  assert.equal(receipt.rev, 1)
  assert.equal(receipt.objects, 1)
  assert.ok(receipt.persisted)
  await assert.rejects(post("probe", {}))
  const command = cli([
    "--panel-exec",
    "--port",
    url.port,
    "set-view",
    "--arg",
    "tab=list",
    "--json",
    "sidebar=false",
  ])
  await receive(1, (data) => {
    assert.equal(data.command, "set-view")
    assert.deepEqual(data.args, { tab: "list", sidebar: false })
  })
  assert.ok((await command).ok)
  writeFileSync(join(dir, "note.txt"), "updated")
  const again = cli(["--panel-push", "--port", url.port, dir])
  await receive(1, (data) => assert.equal(data.previews[object]["note.txt"], "updated"))
  assert.equal((await again).rev, 2)
} finally {
  rmSync(root, { recursive: true, force: true })
}

// The bridge itself has Rust integration tests. Here the packaged client must
// use the authenticated protocol, including the GET health shortcut.
env.TOA_AGENT_KEY = randomBytes(24).toString("hex")
const server = createServer((req, res) => {
  assert.ok(req.headers.authorization === "Bearer " + env.TOA_AGENT_KEY)
  const health = req.url === "/agent/health"
  assert.equal(req.method, health ? "GET" : "POST")
  if (!health) assert.equal(req.url, "/agent/exec")
  let text = ""
  req.on("data", (b) => (text += b))
  req.on("end", () => {
    if (!health) assert.equal(JSON.parse(text).command, "state")
    res.end(JSON.stringify({ ok: true, health }))
  })
})
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve))
const client = ["--agent-exec", "--port", String(server.address().port)]
try {
  assert.ok((await cli([...client, "health"])).health)
  assert.equal((await cli([...client, "state"])).health, false)
} finally {
  await new Promise((resolve) => server.close(resolve))
}
assert.equal((await cli([...client, "state"], 1)).ok, false)
console.log("toa-viewer " + version + " passed version, panel and agent CLI checks")
