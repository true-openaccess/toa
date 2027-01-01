// Run separately with a test-only playwright-core installation and Chrome or Edge.
import assert from "node:assert/strict"
import { execFile } from "node:child_process"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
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
const violations = []
const external = []
page.on("request", (request) => {
  if (/^https?:/.test(request.url()) && new URL(request.url()).hostname !== "localhost")
    external.push(new URL(request.url()).origin)
})
page.on("console", (message) => {
  if (/content security policy/i.test(message.text())) violations.push(message.text())
})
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
  const filter = page.locator('#scope [data-do="collapse"] + [data-do="filter"]')
  const popup = page.locator("#type-filter")
  assert.equal(await filter.getAttribute("aria-label"), "过滤")
  assert.equal(await filter.getAttribute("title"), "过滤")
  assert.equal(await filter.textContent(), "")
  assert.ok(await filter.locator('svg[aria-hidden="true"] path').isVisible())
  await filter.click()
  assert.deepEqual(await popup.locator("code").allTextContents(), ["lib", "ifc", "ckt", "tbn", "tpl"])
  await popup.getByText("全不选", { exact: true }).click()
  assert.equal(await page.locator("#tree .row").count(), 0)
  assert.equal(await page.locator("#scope small").textContent(), "0 顶层")
  await popup.locator('input[value="ifc"]').check()
  assert.deepEqual(await page.locator("#tree .row code").allTextContents(), ["ifc"])
  assert.ok(await popup.isVisible())
  assert.ok(await filter.evaluate((el) => el.classList.contains("active")))
  await page.keyboard.press("Escape")
  assert.ok(await popup.isHidden())
  await filter.click()
  await popup.getByText("全选", { exact: true }).click()
  assert.ok(await popup.isVisible())
  assert.equal(await filter.evaluate((el) => el.classList.contains("active")), false)
  await popup.locator('input[value="lib"]').uncheck()
  await page.locator("#trail").click()
  assert.ok(await popup.isHidden())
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
  assert.equal(await filter.count(), 0)
  assert.ok((await command("set-view", "--arg", "tab=hierarchy")).ok)
  assert.ok(await filter.evaluate((el) => el.classList.contains("active")))
  assert.ok((await command("read-file", "--arg", "id=" + state.focus, "--arg", "path=toa.yaml")).text)
  const next = await cli("--panel-push", ...args, "--lang", "en", "examples/official/" + state.focus)
  assert.equal(next.rev, 2)
  assert.equal(next.objects, 1)
  assert.equal(await filter.getAttribute("aria-label"), "Filter")
  assert.equal(await filter.getAttribute("title"), "Filter")
  assert.equal(await filter.evaluate((el) => el.classList.contains("active")), false)
  await page.reload()
  await page.waitForFunction(() => window.toaViewer?.state().revision === 2)
  assert.equal(await page.evaluate(() => window.toaViewer.state().lang), "en")
  // The second push omitted theme, so the first push's dark override has expired.
  assert.equal(await page.evaluate(() => window.toaViewer.state().theme), "system")
  await page.locator('[data-do="panel-theme"]').click()
  await page.locator('[data-do="panel-lang"]').click()
  await page.reload()
  await page.waitForFunction(() => window.toaViewer?.state().revision === 2)
  const saved = await page.evaluate(() => window.toaViewer.state())
  assert.equal(saved.theme, "dark")
  assert.equal(saved.lang, "zh")
  const push = (...options) => cli("--panel-push", ...args, ...options, "examples/official")
  await push("--theme", "light", "--lang", "en")
  const override = await page.evaluate(() => window.toaViewer.state())
  assert.equal(override.theme, "light")
  assert.equal(override.lang, "en")
  await push()
  const restored = await page.evaluate(() => window.toaViewer.state())
  assert.equal(restored.theme, "dark")
  assert.equal(restored.lang, "zh")
  const sample = join(root, "ifc_draft-sample")
  mkdirSync(sample)
  writeFileSync(join(sample, "toa.yaml"), "toa: 1\ntype: ifc\ntitle: Sample\n")
  writeFileSync(join(sample, "ifc.yaml"), "module: sample\npins: [{name: a, direction: in}]\n")
  writeFileSync(join(sample, "symbol.rnl"), [
    '$A = @DEFINE-SYMBOL { (0,0) @PIN(terminal="a",direction="right"); @CIRCLE {(0,0) (1,0)} };',
    '$B = @DEFINE-SYMBOL { (0,0) @TEXT("<img src=x onerror=alert(1)>"); $MISSING; };',
  ].join("\n"))
  await cli("--panel-push", ...args, sample)
  await page.context().setOffline(true)
  await page.reload()
  const svg = page.locator(".symbol-view svg")
  await svg.waitFor()
  assert.equal(await page.locator(".symbol-pins circle").count(), 1)
  const start = await svg.getAttribute("viewBox")
  await svg.press("+")
  assert.notEqual(await svg.getAttribute("viewBox"), start)
  await svg.press("f")
  assert.equal(await svg.getAttribute("viewBox"), start)
  await page.locator(".symbol-header select").selectOption("$B")
  assert.equal(await page.locator(".symbol-card img").count(), 0)
  assert.match(await page.locator(".symbol-labels").textContent(), /<img src=/)
  assert.ok(await page.locator(".symbol-warning").isVisible())
  // No server is running. Switch language and theme without closing About.
  await page.locator('[data-do="options"]').click()
  await page.locator('dialog [data-do="about"]').click()
  const card = page.locator("dialog[open] .about .inclusion")
  for (const lang of ["en", "zh"]) {
    await page.evaluate((lang) => window.toaViewer.run("set-lang", { lang }), lang)
    const base = "https://plain-analog.github.io/"
    assert.equal(await card.getAttribute("href"), lang === "zh" ? base + "zh/" : base)
    for (const theme of ["light", "dark"]) {
      await page.evaluate((theme) => window.toaViewer.run("set-theme", { theme }), theme)
      const image = card.locator("img:visible")
      assert.equal(await image.count(), 1)
      assert.equal(await image.getAttribute("class"), theme)
      await image.evaluate((el) => el.decode())
      assert.equal(await image.evaluate((el) => el.naturalHeight), 40)
      assert.ok(await page.locator("dialog").evaluate((el) => el.scrollWidth <= el.clientWidth))
    }
  }
  assert.deepEqual(external, [])
  assert.deepEqual(violations, [])
  console.log("Panel persisted across offline reload, commands, hot refresh and CSP-safe symbol preview")
} finally {
  await browser.close()
  rmSync(root, { recursive: true, force: true })
}
