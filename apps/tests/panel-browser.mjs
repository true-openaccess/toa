// Run separately with a test-only playwright-core installation and Chrome or Edge.
import assert from "node:assert/strict"
import { execFile } from "node:child_process"
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs"
import { createRequire } from "node:module"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { setTimeout as wait } from "node:timers/promises"
import { promisify } from "node:util"

const { chromium } = createRequire(import.meta.url)("playwright-core")
const exe = resolve(process.argv[2])
const env = { ...process.env }
delete env.TOA_PANEL_KEY
async function cli(...args) {
  const result = await promisify(execFile)(exe, args, { env, windowsHide: true, timeout: 45000 })
  return JSON.parse(result.stdout)
}
const browser = await chromium.launch({ channel: process.argv[3] || "chrome", headless: true })
const page = await browser.newPage()
const root = mkdtempSync(join(tmpdir(), "toa-panel-"))
const file = join(root, "launch")
try {
  const first = cli(
    "--panel-push",
    "--url-file",
    file,
    "--lang",
    "zh",
    "--theme",
    "dark",
    "examples/official",
  )
  for (let i = 0; i < 500 && !existsSync(file); i++) await wait(30)
  const url = new URL(readFileSync(file, "utf8"))
  env.TOA_PANEL_KEY = url.hash.slice(3)
  const args = ["--port", url.port]
  url.hostname = "localhost"
  await page.goto(url.href)
  const receipt = await first
  assert.ok(receipt.ok && receipt.persisted && receipt.objects > 1)
  assert.ok(!page.url().includes("#"))
  assert.ok(await page.locator("#menubar").isHidden())
  await page.context().setOffline(true)
  await page.reload()
  await page.waitForFunction(() => window.toaViewer?.state().loaded)
  const state = await page.evaluate(() => window.toaViewer.state())
  assert.equal(state.lang, "zh")
  assert.equal(state.theme, "dark")
  assert.equal(state.revision, 1)
  assert.ok(await page.evaluate(() => Object.isFrozen(window.toaViewer)))
  await page.locator('[data-do="file"]').first().click()
  assert.ok(await page.locator("dialog[open] pre").innerText())
  await page.keyboard.press("Escape")
  await page.context().setOffline(false)
  const command = (...more) => cli("--panel-exec", ...args, ...more)
  const view = await command(
    "set-view",
    "--arg",
    "tab=list",
    "--arg",
    "preset=flat",
    "--json",
    "showDuplicates=true",
  )
  assert.ok(view.state.showDuplicates)
  assert.equal(view.state.tab, "list")
  assert.ok((await command("read-file", "--arg", "id=" + state.focus, "--arg", "path=toa.yaml")).text)
  const next = await cli("--panel-push", ...args, "--lang", "en", "examples/official/" + state.focus)
  assert.equal(next.rev, 2)
  assert.equal(next.objects, 1)
  await page.reload()
  await page.waitForFunction(() => window.toaViewer?.state().revision === 2)
  assert.equal(await page.evaluate(() => window.toaViewer.state().lang), "en")
  console.log("Panel persisted across offline reload, commands and hot refresh")
} finally {
  await browser.close()
  rmSync(root, { recursive: true, force: true })
}
