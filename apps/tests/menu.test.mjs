import { test } from "node:test"
import assert from "node:assert/strict"
import { menuPlan, entries, shortcut } from "../viewer-ui/commands.js"
import { language } from "../viewer-ui/lang.js"
import { initial, select, switchView } from "../viewer-ui/model.js"

function context(platform) {
  const s = initial()
  select(s, "c")
  return {
    platform,
    s,
    sidebar: true,
    loaded: true,
    theme: "system",
    graph: false,
    by: new Map([
      ["c", { kind: "ckt", mtime: 123 }],
      ["l", { kind: "lay", git: 456, definition: { kind: "laylark", entries: { main: {} } } }],
      ["u", { kind: "tbn", absent: true }],
    ]),
  }
}
function map(ctx) {
  const all = entries(menuPlan(ctx))
  const index = new Map(all.map((e) => [e.id, e]))
  assert.equal(index.size, all.length)
  return Object.fromEntries(index)
}

test("a single translated menu plan filters the three shells and embed", () => {
  for (const platform of ["desktop", "web"]) {
    const ctx = context(platform)
    const items = map(ctx)
    assert.deepEqual(
      menuPlan(ctx).map((m) => m.text),
      ["File", "View", "Help"],
    )
    assert.deepEqual(menuPlan({ ...ctx, embed: true }), [])
    assert.equal(items.updates.text, "Check for Updates…")
    assert.deepEqual(items.help.items.slice(-3).map((e) => e.id || e.kind), ["updates", "separator", "about"])
    assert.ok(items.folder)
    assert.equal(items["connect-agent"]?.agent, platform === "desktop" ? "person" : undefined)
    assert.equal(!!items.list, platform === "desktop")
    assert.equal(!!items.example, platform === "web")
    assert.equal(!!items.exit, platform === "desktop")
    for (const key of ["reload", "reveal", "sort:mtime", "sort:git"])
      assert.equal(!!items[key], platform !== "web")
    assert.equal(items.openRnl.text.includes("Web"), platform === "web")
    assert.equal(items.openLay.text.includes("Web"), platform === "web")
  }
  assert.deepEqual(menuPlan(context("panel")), [])
  const mac = { ...context("desktop"), mac: true }
  assert.equal(menuPlan(mac)[0].text, "TOA Viewer")
  assert.equal(map(mac).quit.shortcut, "Ctrl+Q")
  language("zh")
  try {
    assert.deepEqual(
      menuPlan(context("web")).map((m) => m.text),
      ["文件", "查看", "帮助"],
    )
    assert.equal(map(mac).updates.text, "检查更新…")
    assert.ok(map(mac)["language:zh"].checked)
    assert.equal(map(mac).openRnl.text, "在 RNL Viewer 中打开")
  } finally {
    language("en")
  }
})

test("selection, history, navigation and toggle states follow the live model", () => {
  const ctx = context("desktop"),
    s = ctx.s
  const before = map(ctx)
  assert.ok(
    before.openRnl.enabled && !before.saveLay.enabled && !before.back.enabled && before.sidebar.checked,
  )
  assert.ok(before["mode:design"].checked && before["scope:all"].checked && before.fold.checked)
  select(s, "l")
  switchView(s, "family")
  s.only = true
  s.showDuplicates = true
  s.fold = false
  s.sort = "git"
  ctx.theme = "dark"
  ctx.graph = true
  ctx.sidebar = false
  const after = map(ctx)
  assert.ok(after.saveLay.enabled && !after.openRnl.enabled && after.back.enabled && !after.forward.enabled)
  assert.ok(!after.treeScope.enabled && after["mode:family"].checked && !after["mode:design"].checked)
  for (const key of ["only", "showDuplicates", "graph", "theme:dark", "sort:git"])
    assert.ok(after[key].checked)
  assert.ok(!after.sidebar.checked && !after.fold.checked)
  s.cursor = 0
  s.focus = "u"
  assert.ok(map(ctx).forward.enabled)
  for (const key of ["openRnl", "saveLay", "reveal", "graph"]) assert.ok(!map(ctx)[key].enabled)
  ctx.loaded = false
  ctx.by.clear()
  const empty = map(ctx)
  assert.ok(!empty.reload.enabled && !empty.locate.enabled && !empty["mode:pinned"].enabled)
  assert.ok(!empty["sort:mtime"] && !empty["sort:git"])
})

test("shortcuts use the filtered plan and leave text editing and composition alone", () => {
  const ctx = context("desktop")
  const ctrl = { ctrlKey: true },
    input = { target: { tagName: "INPUT" } }
  const key = (key, opts = {}) => shortcut(menuPlan(ctx), { key, ...opts })
  assert.equal(key("o", ctrl), "folder")
  assert.equal(key("O", { ...ctrl, shiftKey: true }), "list")
  assert.equal(key("F5"), "reload")
  for (const [letter, id] of [
    ["f", "search"],
    ["b", "sidebar"],
    ["l", "locate"],
  ])
    assert.equal(key(letter, ctrl), id)
  assert.equal(key("ArrowLeft", { altKey: true }), undefined)
  select(ctx.s, "l")
  assert.equal(key("ArrowLeft", { altKey: true }), "back")
  assert.equal(key("ArrowLeft", { ...input, altKey: true }), undefined)
  assert.equal(key("F5", input), undefined)
  assert.equal(key("f", { ...input, ...ctrl }), "search")
  assert.equal(key("f", { ...ctrl, isComposing: true }), undefined)
  for (const letter of ["a", "z", "v", "x", "c", "ArrowLeft", "Backspace"])
    assert.equal(key(letter, { ...input, ...ctrl }), undefined)
  assert.equal(shortcut(menuPlan(ctx), { key: "o", metaKey: true }, true), "folder")
  ctx.platform = "web"
  assert.equal(key("F5"), undefined)
  assert.equal(key("O", { ...ctrl, shiftKey: true }), undefined)
})

test("native changes update handles, rebuilding only for language or structure changes", async () => {
  const calls = [],
    listeners = {}
  globalThis.window = {
    __TAURI__: {
      core: { invoke: async (name, args) => calls.push({ name, args }) },
      event: { listen: async (name, fn) => (listeners[name] = fn) },
    },
  }
  try {
    const shell = await import("../viewer-ui/shells/desktop.js")
    const ctx = context("desktop")
    await shell.init(
      () => {},
      () => {},
    )
    await shell.updateMenu(menuPlan(ctx), "Title")
    select(ctx.s, "l")
    ctx.s.only = true
    await shell.updateMenu(menuPlan(ctx), "Layout")
    assert.equal(calls.filter((c) => c.name === "set_menu").length, 1)
    assert.ok(calls.some((c) => c.name === "set_check" && c.args.id === "only" && c.args.checked))
    assert.ok(calls.some((c) => c.name === "set_enabled" && c.args.id === "saveLay" && c.args.enabled))
    listeners.menu({ payload: "theme:system" })
    await shell.updateMenu(menuPlan(ctx), "Layout")
    assert.ok(calls.some((c) => c.name === "set_check" && c.args.id === "theme:system" && c.args.checked))
    language("zh")
    await shell.updateMenu(menuPlan(ctx), "Layout")
    assert.equal(calls.filter((c) => c.name === "set_menu").length, 2)
  } finally {
    delete globalThis.window
    language("en")
  }
})

test("layout menu distinguishes direct GDS opens from entry-based exports", () => {
  for (const platform of ["desktop", "web"]) {
    const ctx = context(platform)
    select(ctx.s, "l")
    const layout = ctx.by.get("l")
    layout.definition = { kind: "gds" }
    assert.equal(map(ctx).openLay.enabled, platform === "desktop")
    assert.equal(map(ctx).saveLay.enabled, false)
    layout.definition = { kind: "laylark" }
    assert.equal(map(ctx).openLay.enabled, false)
    assert.equal(map(ctx).saveLay.enabled, false)
  }
})
