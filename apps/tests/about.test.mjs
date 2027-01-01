import { test } from "node:test"
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { inclusionCard } from "../viewer-ui/actions.js"

const read = (file) => readFileSync("apps/viewer-ui/" + file, "utf8")

test("About links to the localized PlainAnalog page and bundles both palettes offline", () => {
  const cache = read("panel-sw.js")
  for (const [lang, prefix, page, alt] of [
    ["en", "", "https://plain-analog.github.io/", "Included in PlainAnalog Design Flow"],
    ["zh", "zh-", "https://plain-analog.github.io/zh/", "PlainAnalog 已收录"],
  ]) {
    const html = inclusionCard(lang)
    assert.ok(html.includes('href="' + page + '" target="_blank" rel="noopener noreferrer"'))
    assert.equal(html.match(/<img /g).length, 2)
    assert.equal(html.split('alt="' + alt + '"').length - 1, 2)
    for (const theme of ["light", "dark"]) {
      const path = "plain-analog/card-included-" + prefix + theme + ".svg"
      assert.ok(html.includes('class="' + theme + '" src="./' + path + '"'))
      assert.ok(cache.includes('"/' + path + '"'))
      const svg = read(path)
      assert.ok(svg.includes('aria-label="' + alt + '"'))
      assert.doesNotMatch(svg, /<script|<image|href=|url\((?!#)/i)
      assert.equal(readFileSync("apps/web/dist/" + path, "utf8"), svg)
    }
  }
})

test("About follows forced and system dark mode without inline styles", () => {
  const css = read("menu.css").replace(/\s+/g, " ")
  for (const mode of ["dark", "system"]) {
    const rules = mode === "system" ? css.split("@media (prefers-color-scheme: dark)").at(-1) : css
    for (const [image, display] of [["light", "none"], ["dark", "block"]])
      assert.ok(rules.includes('body[data-theme="' + mode + '"] .inclusion .' + image + ' { display: ' + display))
  }
  assert.doesNotMatch(inclusionCard("en"), /style=/)
  assert.doesNotMatch(css, /\.about .inclusion\s*\{[^}]*line-height:\s*0/)
})
