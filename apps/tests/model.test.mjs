import { test } from "node:test"
import { readFileSync } from "node:fs"
import { project } from "../web/runtime.js"
import assert from "node:assert/strict"
import { initial, index, select, switchView, lenses, toggle, forest, typeCounts } from "../viewer-ui/model.js"
import { renderTree } from "../viewer-ui/tree.js"
import { details } from "../viewer-ui/details.js"
function object(id, dependencies = [], extra = {}) {
  return {
    id,
    kind: id.split("_")[0],
    dependencies,
    roles: dependencies.map((target) => ({ target, pointer: "/uses/a" })),
    checks: {},
    references: [],
    external: [],
    diagnostics: [],
    history: [],
    reference_files: [],
    files: {},
    ...extra,
  }
}
const by = index({
  catalog: {},
  objects: [
    object("ckt_top", ["ckt_a", "ckt_b"], { base: "ckt_old" }),
    object("ckt_a", ["ckt_child"]),
    object("ckt_b", ["ckt_child"]),
    object("ckt_child"),
    object("ckt_old"),
    object("doc_note", [], { references: ["ckt_top"] }),
    object("tpl_plan", ["ckt_top"], { roles: [{ pointer: "/configs/a/dut", target: "ckt_top" }] }),
    object("evd_result", ["ckt_top"], { references: ["tpl_plan"] }),
  ],
})
test("DAG and independent sections", () => {
  const s = initial()
  select(s, "ckt_top")
  const first = renderTree(by, s)
  assert.equal(s.showDuplicates, false)
  assert.equal(first.html.match(/data-id="ckt_child"/g)?.length, 2)
  assert.equal(first.html.match(/data-do="jump" data-value="ckt_child"/g)?.length, 1)
  assert.ok(first.html.includes('data-key="' + first.homes.get("ckt_b").key + ':ckt_child"'))
  s.showDuplicates = true
  const repeated = renderTree(by, s)
  assert.match(repeated.html, /↗/)
  assert.equal(repeated.html.match(/data-id="ckt_child"/g)?.length, 2)
  s.showDuplicates = false
  assert.match(first.html, /⧉2/)
  assert.equal(first.homes.get("ckt_child").parent, first.homes.get("ckt_a").key)
  toggle(s, first.homes.get("ckt_top").key + ":sub", true)
  const second = renderTree(by, s)
  assert.ok(!second.visible.has("ckt_a") && second.visible.has("tpl_plan"))
  assert.deepEqual(by.get("tpl_plan").children, ["evd_result"])
  assert.ok(!by.get("tpl_plan").parents.includes("evd_result"))
  assert.equal(forest(["a"], (x) => [x === "a" ? "b" : "a"]).size, 2)
})
test("stable visits, pinned root and full view inventory", () => {
  const s = initial()
  select(s, "ckt_top")
  switchView(s, "pinned")
  select(s, "ckt_a")
  assert.equal(s.root, "ckt_top")
  assert.deepEqual(s.frozen, ["ckt_top"])
  for (const mode of Object.values(lenses).flat()) {
    switchView(s, mode)
    for (const scope of ["sub", "all", "links"]) {
      s.scope = scope
      renderTree(by, s)
    }
  }
  for (const n of by.values()) details(by, n, "web", true)
})

test("ancestor and shallower related leaves disappear before deciding whether to show a twist", () => {
  // The parent's release is visible even when it comes after the plan.
  const by = index({
    catalog: {},
    objects: [
      object("ckt_top"),
      object("tpl_plan", ["ckt_top"], { roles: [{ pointer: "/configs/case/dut", target: "ckt_top" }] }),
      object("lib_release", ["ckt_top", "tpl_plan"]),
    ],
  })
  const s = initial()
  s.scope = "links"
  const first = renderTree(by, s)
  const key = first.homes.get("tpl_plan").key
  const togglePlan = 'data-do="toggle" data-value="' + key + '"'
  assert.equal(first.html.includes(togglePlan), false)
  assert.doesNotMatch(first.html, /↗/)
  s.showDuplicates = true
  assert.ok(renderTree(by, s).html.includes(togglePlan))
  toggle(s, key, false)
  const repeated = renderTree(by, s)
  for (const id of ["ckt_top", "lib_release"]) {
    assert.equal(repeated.html.split('data-id="' + id + '"').length - 1, 2)
    assert.ok(repeated.html.includes('data-do="jump" data-value="' + id + '"'))
  }
  assert.equal(repeated.homes.get("lib_release").parent, repeated.homes.get("ckt_top").key)
  s.showDuplicates = false
  const hidden = renderTree(by, s)
  assert.equal(hidden.html, first.html)
  assert.equal(hidden.html.split('data-id="lib_release"').length - 1, 1)
})

test("shared related leaves stay independent across siblings and disappear only below a visible owner", () => {
  const s = initial()
  const tree = (atRoot) => renderTree(index({
    catalog: {},
    objects: [
      object("ckt_d", ["ckt_b", "ckt_c"]),
      object("ckt_b"),
      object("ckt_c"),
      object("doc_a", [], { references: atRoot ? ["ckt_b", "ckt_c", "ckt_d"] : ["ckt_b", "ckt_c"] }),
    ],
  }), s)
  const prefix = "design:all:down:"
  for (const id of ["ckt_b", "ckt_c"]) s.toggles.set(prefix + id + ":links", true)
  const shared = tree(false)
  assert.equal(shared.html.match(/data-id="doc_a"/g).length, 2)
  assert.doesNotMatch(shared.html, /data-do="jump" data-value="doc_a"|Other objects/)
  for (const id of ["ckt_b", "ckt_c"])
    assert.ok(shared.html.includes('data-key="' + prefix + id + ':doc_a"'))

  const upper = tree(true)
  assert.equal(upper.html.match(/data-id="doc_a"/g).length, 1)
  assert.doesNotMatch(upper.html, /data-do="toggle" data-value="design:all:down:ckt_[bc]"/)
  s.showDuplicates = true
  assert.equal(tree(true).html.match(/data-id="doc_a"/g).length, 3)
  s.showDuplicates = false
  s.toggles.set(prefix + "ckt_d:links", false)
  assert.equal(tree(true).html.match(/data-id="doc_a"/g).length, 2)
  s.toggles.set(prefix + "ckt_d:sub", false)
  assert.match(tree(true).html, /Other objects/)
})

test("a shared mounted layout has one expandable home and a shortcut in the other branch", () => {
  const owners = ["ckt_b", "ckt_c"]
  const by = index({
    catalog: {},
    objects: [
      object("ckt_d", owners),
      ...owners.map((id) => object(id)),
      object("lay_shared", owners, {
        roles: owners.map((target) => ({ pointer: "/cells/main/ckt", target })),
      }),
    ],
  })
  const s = initial()
  for (const id of owners) s.toggles.set("design:all:down:" + id + ":links", true)
  const { html, homes } = renderTree(by, s)
  assert.equal(homes.get("lay_shared").parent, homes.get("ckt_b").key)
  assert.equal(html.match(/data-id="lay_shared"/g).length, 2)
  assert.match(html, /data-key="design:all:down:ckt_c:lay_shared" data-id="lay_shared"><button [^>]*data-do="jump"/)
})

test("a related branch keeps new targets while suppressing its visible parent and release", () => {
  const by = index({
    catalog: {},
    objects: [
      object("ckt_top"),
      object("tpl_plan", ["ckt_top", "ifc_new"], { roles: [{ pointer: "/configs/dut", target: "ckt_top" }] }),
      object("ifc_new"),
      object("lib_release", ["ckt_top", "tpl_plan"]),
    ],
  })
  const s = initial()
  s.scope = "links"
  const key = renderTree(by, s).homes.get("tpl_plan").key
  s.toggles.set(key, true)
  const { html } = renderTree(by, s)
  assert.ok(html.includes('data-key="' + key + ':ifc_new"'))
  assert.equal(html.match(/data-id="ckt_top"|data-id="lib_release"/g).length, 2)
  assert.doesNotMatch(html, /↗/)
})

test("a structural cycle has no empty twist and can be shown as a shortcut", () => {
  const by = index({ catalog: {}, objects: [object("ckt_a", ["ckt_b"]), object("ckt_b", ["ckt_a"])] })
  const s = initial()
  select(s, "ckt_a")
  switchView(s, "pinned")
  s.scope = "sub"
  const first = renderTree(by, s)
  const key = first.homes.get("ckt_b").key
  assert.ok(!first.html.includes('data-do="toggle" data-value="' + key + '"'))
  s.showDuplicates = true
  assert.match(renderTree(by, s).html, /data-do="jump" data-value="ckt_a"/)
})

test("separate roots and collapsed children do not suppress unrelated occurrences", () => {
  const by = index({
    catalog: {},
    objects: [
      object("ckt_a", ["ckt_child"]),
      object("ckt_b"),
      object("ckt_child"),
      object("doc_shared", [], { references: ["ckt_a", "ckt_b"] }),
      object("tpl_plan", ["ckt_a", "ckt_child"], { roles: [{ target: "ckt_a", pointer: "/configs/dut" }] }),
    ],
  })
  const s = initial()
  for (const key of ["ckt_b", "tpl_plan", "tpl_plan:links"]) s.toggles.set("design:all:down:" + key, true)
  const shown = renderTree(by, s)
  assert.equal(shown.html.match(/data-id="doc_shared"/g).length, 2)
  assert.doesNotMatch(shown.html, /tpl_plan:ckt_child/)
  s.toggles.set(shown.homes.get("ckt_a").key + ":sub", false)
  assert.match(renderTree(by, s).html, /tpl_plan:ckt_child/)
})

test("official signoff hides the ancestor and release, keeping the circuit interface visible", async () => {
  const read = (path) => readFileSync("apps/web/dist/" + path)
  const files = new Map(JSON.parse(read("example.json")).map((path) => [path, read("example/" + path)]))
  const { snapshot } = await project(new WebAssembly.Module(read("core.wasm")), files)
  const by = index(snapshot)
  const id = (title) => [...by.values()].find((n) => n.title === title).id
  const top = id("strongarm-comp/razavi.g1")
  const plan = id("strongarm-comp/signoff.g1")
  const release = id("official.g1")
  const port = id("strongarm-comp")
  const s = initial()
  s.scope = "links"
  const key = renderTree(by, s).homes.get(plan).key
  s.toggles.set(key, true)
  const { html, homes } = renderTree(by, s)
  assert.ok(!html.includes('data-do="toggle" data-value="' + key + '"'))
  assert.ok(html.includes('data-key="' + homes.get(top).key + ":" + port + '"'))
  for (const target of [top, release, port]) assert.equal(html.split('data-id="' + target + '"').length - 1, 1)
  s.showDuplicates = true
  const repeated = renderTree(by, s)
  for (const target of [top, release]) {
    assert.ok(repeated.html.includes('data-key="' + key + ":" + target + '"'))
    assert.ok(repeated.html.includes('data-do="jump" data-value="' + target + '"'))
  }
})

test("All keeps independent short headings and only counts the outer bands", () => {
  const s = initial()
  const tree = renderTree(by, s)
  const key = tree.homes.get("ckt_top").key
  for (const [part, title] of [
    ["sub", "▎Children"],
    ["links", "┆Related"],
  ]) {
    const marker = 'data-value="' + key + ":" + part + '"'
    const label = tree.html.split(marker)[1].split("</button>")[0].split(">").at(-1)
    assert.equal(label, "▾ " + title)
  }
  toggle(s, key + ":links", true)
  const subOnly = renderTree(by, s)
  assert.ok(subOnly.visible.has("ckt_a") && !subOnly.visible.has("tpl_plan"))
  assert.ok(subOnly.html.includes("▸ ┆Related</button>"))
})

test("a hidden shallower section does not suppress a visible deeper association", () => {
  const by = index({
    catalog: {},
    objects: [
      object("ckt_top", ["ckt_child"]),
      object("ckt_child"),
      object("doc_shared", [], { references: ["ckt_top", "ckt_child"] }),
    ],
  })
  const s = initial()
  const first = renderTree(by, s)
  const child = first.homes.get("ckt_child").key
  assert.ok(!first.html.includes('data-value="' + child + '"'))
  toggle(s, first.homes.get("ckt_top").key + ":links", true)
  toggle(s, child + ":links", false)
  const lower = renderTree(by, s)
  assert.ok(lower.visible.has("doc_shared"))
  assert.ok(lower.html.includes('data-key="' + child + ':doc_shared"'))
})

test("stacked versions, stale focus and session-only recency", () => {
  const s = initial()
  select(s, "ckt_top")
  const first = renderTree(by, s)
  assert.ok(!first.homes.has("ckt_old"))
  toggle(s, first.homes.get("ckt_top").key + ":versions", false)
  assert.ok(renderTree(by, s).visible.has("ckt_old"))
  switchView(s, "work")
  s.only = true
  select(s, "ckt_child")
  assert.ok(!renderTree(by, s).visible.has(s.focus))
  assert.deepEqual(s.frozen, ["ckt_top"])
})

test("single-section trees hide the other branch, its headers and orphaned layout roots", () => {
  const by = index({
    catalog: {},
    objects: [
      object("ckt_top", ["ckt_child"]),
      object("ckt_child"),
      object("lay_bound", ["ckt_top", "lay_child"], {
        roles: [
          { pointer: "/cells/main/ckt", target: "ckt_top" },
          { pointer: "/uses/pad", target: "lay_child" },
        ],
      }),
      object("lay_child"),
      object("doc_note", [], { references: ["lay_bound"] }),
      object("lay_separate"),
    ],
  })
  const s = initial()
  const both = renderTree(by, s)
  assert.match(both.html, /branch children/)
  assert.match(both.html, /branch related/)
  s.scope = "sub"
  const sub = renderTree(by, s)
  assert.match(sub.html, /rail sub/)
  assert.doesNotMatch(sub.html, /related|branch children|▎|┆|lay_bound|lay_child|doc_note/)
  assert.ok(sub.visible.has("ckt_child"))
  assert.ok(!sub.homes.has("lay_bound"))
  s.scope = "links"
  const first = renderTree(by, s)
  assert.equal(first.homes.get("lay_bound").parent, first.homes.get("ckt_top").key)
  toggle(s, first.homes.get("lay_bound").key, false)
  const links = renderTree(by, s)
  assert.match(links.html, /rail related/)
  assert.doesNotMatch(links.html, /children|branch related|▎|┆|ckt_child|lay_child/)
  assert.ok(links.visible.has("doc_note"))
  assert.ok(links.visible.has("lay_separate"))
  assert.equal(links.html.match(/data-id="lay_bound"/g)?.length, 1)
})

test("type counts use loaded objects in standard order followed by custom prefixes", () => {
  const library = index({
    catalog: { lib_unloaded: {} },
    objects: [
      object("zeta_a"), object("doc_a", ["adp_missing"]), object("ckt_a"),
      object("ifc_a"), object("ckt_b"), object("alpha_b"),
    ],
  })
  assert.deepEqual([...typeCounts(library)], [["ifc", 1], ["ckt", 2], ["doc", 1], ["alpha", 1], ["zeta", 1]])
  const s = initial()
  s.hiddenTypes = new Set(typeCounts(library).keys())
  s.hiddenTypes.delete("zeta")
  switchView(s, "entries")
  assert.deepEqual([...renderTree(library, s).visible], ["zeta_a"])
})

test("filtering removes empty disclosures and bypasses a hidden test plan", () => {
  const library = index({
    catalog: {},
    objects: [
      object("ckt_top"),
      object("lib_release", ["ckt_top"]),
      object("tpl_plan", ["ckt_top"], { roles: [{ pointer: "/configs/test/dut", target: "ckt_top" }] }),
      object("evd_run", ["ckt_top"], { references: ["tpl_plan"], roles: [{ pointer: "/dut", target: "ckt_top" }] }),
    ],
  })
  const s = initial()
  s.scope = "links"
  const original = renderTree(library, s)
  assert.ok(!original.visible.has("evd_run"))
  s.hiddenTypes.add("tpl")
  const direct = renderTree(library, s)
  assert.ok(direct.visible.has("evd_run") && !direct.visible.has("tpl_plan"))
  assert.equal(direct.homes.get("evd_run").parent, direct.homes.get("ckt_top").key)
  s.hiddenTypes.add("evd")
  s.hiddenTypes.add("lib")
  const leaf = renderTree(library, s)
  assert.deepEqual([...leaf.visible], ["ckt_top"])
  assert.doesNotMatch(leaf.html, /data-do="toggle"/)
  s.hiddenTypes.clear()
  assert.equal(renderTree(library, s).html, original.html)
})

test("select none empties the hierarchy, isolated types promote only their missing roots", () => {
  const library = index({
    catalog: {},
    objects: [
      object("ckt_top", ["ifc_a"], { roles: [{ pointer: "/ifc", target: "ifc_a" }] }),
      object("ifc_a"), object("ifc_b"),
      object("lay_parent", ["ckt_top", "lay_child"], {
        roles: [{ pointer: "/cells/top/ckt", target: "ckt_top" }, { pointer: "/uses/part", target: "lay_child" }],
      }),
      object("lay_child"),
    ],
  })
  const s = initial()
  const full = renderTree(library, s)
  assert.equal(full.count, 1)
  s.hiddenTypes = new Set(typeCounts(library).keys())
  const none = renderTree(library, s)
  assert.equal(none.html, "")
  assert.equal(none.count, 0)
  assert.equal(none.visible.size, 0)
  s.hiddenTypes.delete("ifc")
  const ports = renderTree(library, s)
  assert.equal(ports.count, 2)
  assert.deepEqual([...ports.visible], ["ifc_a", "ifc_b"])
  assert.doesNotMatch(ports.html, /Other objects/)
  s.hiddenTypes.add("ifc")
  s.hiddenTypes.delete("lay")
  for (const mode of ["design", "release", "entries"]) {
    switchView(s, mode)
    const layout = renderTree(library, s)
    assert.equal(layout.count, 1)
    assert.deepEqual([...layout.visible], ["lay_parent", "lay_child"])
    assert.equal(layout.homes.get("lay_child").parent, layout.homes.get("lay_parent").key)
  }
  switchView(s, "design")
  s.hiddenTypes.clear()
  assert.equal(renderTree(library, s).html, full.html)
})

test("fixed roots keep their anchor, while search and non-hierarchy views ignore the filter", () => {
  const s = initial()
  s.hiddenTypes.add("ckt")
  select(s, "ckt_top")
  for (const mode of ["pinned", "impact"]) {
    switchView(s, mode)
    const fixed = renderTree(by, s)
    assert.ok(fixed.visible.has("ckt_top"))
    assert.ok(!fixed.visible.has("ckt_a"))
    assert.ok(!fixed.homes.has("ckt_child"))
    assert.equal(s.root, "ckt_top")
  }
  switchView(s, "design")
  s.query = "ckt_a"
  assert.ok(renderTree(by, s).visible.has("ckt_a"))
  for (const mode of ["family", "type", "flat"]) {
    switchView(s, mode)
    assert.ok(renderTree(by, s).visible.has("ckt_a"))
  }
  switchView(s, "design")
  assert.ok(!renderTree(by, s).visible.has("ckt_a"))
})

test("filtered trees retain shared branches and do not promote ordinary related leaves twice", () => {
  const library = index({
    catalog: {},
    objects: [
      object("ckt_top", ["ckt_b", "ckt_c"]), object("ckt_b"), object("ckt_c"),
      object("doc_shared", [], { references: ["ckt_b", "ckt_c"] }),
      object("evd_hidden"),
    ],
  })
  const s = initial()
  s.hiddenTypes.add("evd")
  for (const id of ["ckt_b", "ckt_c"]) s.toggles.set("design:all:down:" + id + ":links", true)
  const tree = renderTree(library, s)
  assert.equal(tree.count, 1)
  assert.equal(tree.html.match(/data-id="doc_shared"/g).length, 2)
  assert.doesNotMatch(tree.html, /data-do="jump"|evd_hidden/)
})
