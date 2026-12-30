import { spawn } from "node:child_process"
import { mkdtempSync, existsSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { setTimeout as delay } from "node:timers/promises"
import assert from "node:assert/strict"
export async function connect(input, callback) {
  const tmp = mkdtempSync(join(tmpdir(), "toa-session-")),
    ticket = join(tmp, "ticket")
  // An AppImage may keep the viewer in a child process of its launcher.
  const group = process.platform !== "win32"
  const child = spawn(
    process.env.TOA_DESKTOP || process.env.TOA_LOCAL || "target/debug/toa-viewer-local",
    [...(process.env.TOA_DESKTOP ? ["--serve"] : []), input, "--ticket-file", ticket],
    { windowsHide: true, detached: group },
  )
  let logs = ""
  child.stderr.on("data", (b) => (logs += b))
  try {
    for (let i = 0; i < 3000 && !existsSync(ticket) && child.exitCode === null; i++) await delay(20)
    assert.ok(existsSync(ticket), logs || "service timeout")
    const url = new URL(readFileSync(ticket, "utf8"))
    const key = new URLSearchParams(url.hash.slice(1)).get("key")
    assert.ok(key && !logs.includes(key))
    async function post(q, headers = {}) {
      return fetch(url.origin + "/api", {
        method: "POST",
        headers: { Origin: url.origin, "X-TOA-Key": key, ...headers },
        body: JSON.stringify(q),
      })
    }
    async function request(q) {
      const res = await post(q),
        value = await res.json()
      if (!res.ok) throw Error(value.error)
      return value
    }
    await callback({ request, post, url })
  } finally {
    if (group && child.pid && child.exitCode === null) process.kill(-child.pid)
    else child.kill()
    rmSync(tmp, { recursive: true, force: true })
  }
}
