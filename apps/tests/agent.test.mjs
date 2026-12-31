import assert from "node:assert/strict"
import test from "node:test"
import { createAgent } from "../viewer-ui/agent.js"
import { index, initial } from "../viewer-ui/model.js"

function fixture(platform = "desktop") {
  const make = (id, dependencies = []) => ({
    id,
    dependencies,
    history: [],
    references: [],
    external: [],
    roles: [],
    diagnostics: [],
    manifest: { title: id },
    checks: { manifest: "ok" },
    files: { "toa.yaml": 1 },
  })
  let sidebar = true
  const view = {
    by: index({ catalog: {}, objects: [make("ckt_one"), make("tbn_two", ["ckt_one"])] }),
    s: initial(),
    platform,
    version: "test",
    theme: "system",
    lang: "en",
    health: () => ({ ready: true, busy: !!view.busy, loaded: true }),
    revision: () => 1,
    sidebar: () => sidebar,
    setSidebar: (show) => {
      sidebar = show
    },
    dismiss: () => {
      view.dialog = false
    },
    open: async (path) => {
      view.input = path
    },
    request: async (q) => {
      view.last = q
      if (q.action === "open") return { launched: true, path: "artifact.json" }
      if (q.action === "save_path") return { out: q.out }
    },
    read: async () => ({ text: "test" }),
    reload: async () => {
      view.refreshed = true
    },
    locate: (id) => {
      view.located = id
    },
    render: () => agent.changed(),
  }
  const agent = createAgent(view)
  return { view, ...agent.api, api: agent.api }
}

test("v1 discovery, object inspection, member policy and navigation", async () => {
  const { api, view, run } = fixture()
  assert.ok(Object.isFrozen(api))
  assert.equal(api.version, 1)
  assert.equal(api.capabilities().shell, "desktop")
  assert.deepEqual((await run("commands")).commands, api.commands())
  assert.deepEqual((await run("state")).state, api.state())
  assert.ok((await run("health")).ready)
  assert.equal((await run("list-objects", { type: "ckt", query: "ONE" })).total, 1)
  assert.equal((await run("list-objects", { limit: 1, offset: 1 })).objects[0].id, "tbn_two")
  const id = "ckt_one"
  const object = (await run("get-object", { id })).object
  assert.deepEqual(object.parents, ["tbn_two"])
  object.files.extra = 5
  assert.equal((await run("read-file", { id, path: "extra" })).ok, false)
  assert.equal((await run("read-file", { id, path: "../toa.yaml" })).ok, false)
  assert.equal((await run("read-file", { id, path: "toa.yaml" })).text, "test")
  let events = 0
  const off = api.on("changed", () => events++)
  await run("select", { id })
  assert.equal(view.located, id)
  off()
  await run("select", { id: "tbn_two" })
  assert.equal(events, 1)
  assert.equal((await run("history", { dir: "back" })).state.focus, id)
  assert.equal((await run("history", { dir: "forward" })).state.focus, "tbn_two")
  assert.equal((await run("set-view", { tab: "interface", preset: "flat" })).ok, false)
  for (const [tab, preset] of [
    ["interface", "family"],
    ["list", "flat"],
    ["hierarchy", "design"],
  ]) {
    const settings = {
      tab,
      preset,
      scope: "related",
      query: "abc",
      showDuplicates: true,
      sort: "reuse",
      sidebar: false,
    }
    const { state } = await run("set-view", settings)
    for (const [k, value] of Object.entries(settings)) assert.equal(state[k], value)
  }
  for (const [mode, preset] of [
    ["start-here", "pinned"],
    ["impact-tree", "impact"],
    ["normal", "design"],
  ])
    assert.equal((await run("focus-mode", { mode, id })).state.preset, preset)
  assert.ok((await run("focus-mode", { mode: "graph" })).state.graph)
  assert.equal((await run("set-theme", { theme: "dark" })).state.theme, "dark")
  assert.equal((await run("set-lang", { lang: "zh" })).state.lang, "zh")
  assert.equal((await run("select", { clear: true })).state.focus, null)
  await run("reload")
  assert.ok(view.refreshed)
  assert.match((await fixture("panel").run("reload")).error, /--panel-push --port/)
})

test("desktop commands work through an open HTML dialog and navigation dismisses it", async () => {
  const { api, view, run } = fixture()
  view.dialog = true
  assert.ok((await run("list-objects")).ok)
  assert.ok(view.dialog)
  assert.ok((await run("open", { path: "library.source.jsonl" })).ok)
  assert.equal(view.input, "library.source.jsonl")
  assert.equal(view.dialog, false)
  const id = "ckt_one"
  for (const [name, args] of [
    ["select", { id }],
    ["set-view", { tab: "list" }],
    ["focus-mode", { id, mode: "graph" }],
    ["reload", {}],
  ]) {
    view.dialog = true
    assert.ok((await run(name, args)).ok)
    assert.equal(view.dialog, false)
  }
  for (const name of ["open", "open-file", "open-rnl", "open-laylark", "export"])
    assert.equal(api.commands().find((c) => c.id === name).agent, "allowed")
  assert.equal((await run("open-file", { id, path: "../private" })).ok, false)
  assert.ok((await run("open-file", { id, path: "toa.yaml" })).launched)
  assert.deepEqual(view.last, { action: "open_file", id, file: "toa.yaml" })
  assert.ok((await run("open-rnl", { id })).launched)
  assert.equal(view.last.mode, "rnl")
  assert.equal((await run("export", { id, format: "rnl" })).ok, false)
  const out = "library.rnl.json"
  assert.equal((await run("export", { id, format: "rnl", out })).out, out)
  assert.equal(view.last.action, "save_path")
  const lay = { id: "lay_one", kind: "lay", definition: { kind: "laylark", entries: { top: {} } } }
  view.by.set(lay.id, lay)
  assert.equal((await run("open-rnl", lay)).ok, false)
  for (const mode of [undefined, "config"]) {
    assert.ok((await run("open-laylark", { id: lay.id, mode })).launched)
    assert.equal(view.last.mode, "config")
  }
  assert.equal((await run("export", { id: lay.id, format: "laylark", mode: "config", out })).ok, false)
  for (const mode of ["mixed", "embed", "web"]) {
    const options = { id: lay.id, mode, entry: "top" }
    assert.ok((await run("open-laylark", options)).launched)
    assert.equal(view.last.entry, "top")
    assert.equal(view.last.mode, "config")
    assert.ok((await run("export", { ...options, format: "laylark", out: "layout.json" })).ok)
    assert.equal(view.last.mode, mode)
  }
  lay.definition = { kind: "gds", path: "sample.gds" }
  assert.ok((await run("open-laylark", { id: lay.id })).launched)
  assert.equal(view.last.mode, "config")
  assert.equal((await run("export", { id: lay.id, format: "laylark", out })).ok, false)
  lay.definition = { kind: "laylark", entries: {} }
  assert.match((await run("open-laylark", { id: lay.id })).error, /@entry/)
  view.request = async () => ({ launched: false, path: "temp.json", error: "failed" })
  assert.deepEqual(await run("open-rnl", { id }), {
    ok: false,
    launched: false,
    path: "temp.json",
    reason: "launch",
    error: "failed",
  })
})

test("panels stay offline, native pickers and snapshot loads still block control", async () => {
  for (const platform of ["desktop", "panel"]) {
    const { api, view } = fixture(platform)
    const personal = ["open-folder", "open-list", "connect-agent"]
    if (platform === "panel")
      personal.push("open", "open-file", "open-file-external", "open-rnl", "open-laylark", "export")
    for (const id of personal) {
      assert.equal(api.commands().find((c) => c.id === id).agent, "person")
      assert.equal((await api.run(id)).reason, "refused")
    }
    assert.equal((await api.run("__proto__")).reason, "refused")
    view.busy = true
    for (const { id, agent } of api.commands()) {
      if (agent === "person") continue
      const result = await api.run(id)
      if (["health", "state", "commands"].includes(id)) assert.ok(result.ok)
      else assert.deepEqual(result, { ok: false, reason: "busy", error: "Viewer is busy" })
    }
  }
})
