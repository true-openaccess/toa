import test from "node:test"
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { applyPreferences, preferences } from "../viewer-ui/preferences.js"

const defaults = { lang: "en", theme: "system" }
test("language and theme survive restart, explicit panel options apply only to that snapshot", () => {
  const storage = new Map([["toa.lang", "invalid"], ["toa.theme", "blue"]])
  const host = { localStorage: { getItem: (k) => storage.get(k), setItem: (k, v) => storage.set(k, v) } }
  const first = preferences(host)
  assert.deepEqual(first.resolve(), defaults)
  first.save("theme", "dark")
  first.save("lang", "zh")
  const restored = preferences(host)
  assert.deepEqual(restored.resolve({ lang: "en" }), { lang: "en", theme: "dark" })
  assert.deepEqual(restored.resolve({ theme: "light" }), { lang: "zh", theme: "light" })
  restored.save("theme", "invalid")
  const prefs = restored.resolve({ lang: null, theme: "bad" })
  assert.deepEqual(prefs, { lang: "zh", theme: "dark" })
  const doc = { body: { dataset: {} }, documentElement: { dataset: {} } }
  applyPreferences(doc, prefs)
  assert.equal(doc.documentElement.lang, "zh")
  for (const el of [doc.documentElement, doc.body]) assert.equal(el.dataset.theme, "dark")
  restored.save("theme", "system")
  assert.equal(preferences(host).resolve().theme, "system")
})

test("blocked storage keeps session values, embed never touches storage", () => {
  let count = 0
  const host = { get localStorage() { count++; throw Error("disabled") } }
  for (const embed of [true, false]) {
    const prefs = preferences(host, embed)
    assert.deepEqual(prefs.resolve(), defaults)
    prefs.save("lang", "zh")
    assert.equal(prefs.resolve().lang, "zh")
    assert.equal(count > 0, !embed)
  }
})

test("startup and running palettes cover native and WebKit scrollbars", () => {
  const css = readFileSync("apps/viewer-ui/style.css", "utf8")
  const html = readFileSync("apps/viewer-ui/index.html", "utf8")
  for (const text of [css, html]) {
    assert.match(text, /color-scheme: light dark;/)
    assert.match(text, /\[data-theme="dark"\] \{\s*color-scheme: dark;/)
    assert.match(text, /\[data-theme="light"\] \{\s*color-scheme: light;/)
    assert.match(text, /prefers-color-scheme: dark[\s\S]*?\[data-theme="system"\] \{\s*color-scheme: dark;/)
  }
  assert.match(css, /scrollbar-color: var\(--v-muted\) var\(--v-sunken\)/)
  for (const part of ["track", "thumb", "corner"]) assert.ok(css.includes("::-webkit-scrollbar-" + part))
})
