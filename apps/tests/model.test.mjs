import { test } from "node:test"
import assert from "node:assert/strict"
import { initial, index, select, switchView, lenses, toggle, forest } from "../viewer-ui/model.js"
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
  assert.equal(first.html.match(/data-id="ckt_child"/g)?.length, 1)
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
  // Put the plan first so a depth-first 'seen' set would pick the wrong release.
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
