import test from "node:test"
import assert from "node:assert/strict"
import { details, sourceSchematics } from "../viewer-ui/details.js"
import { index } from "../viewer-ui/model.js"
import { language } from "../viewer-ui/lang.js"

function sample(references) {
  const circuit = (id, form = "transistor", ifc = "ifc_a") => ({ id, definition: { form, ifc } })
  const objects = [
    { ...circuit("ckt_post", "extracted"), references, files: { "raw.scs": 10 },
      checks: {}, diagnostics: [], reference_files: [] },
    circuit("ckt_a"), circuit("ckt_b"), circuit("ckt_other", "transistor", "ifc_b"),
    circuit("ckt_rc", "extracted"),
    { id: "lay_a", definition: { cells: { unit: { ckt: "ckt_b" } },
      tops: [{ ckt: "ckt_b" }, { ckt: "ckt_other" }, { ckt: "ckt_rc" }, { ckt: "ckt_missing" }] } },
  ]
  const by = index({ objects: objects.map((o) => ({ diagnostics: [], ...o })), catalog: {} })
  return [by, by.get("ckt_post")]
}

test("direct source references take precedence over layouts and preserve the extracted file actions", () => {
  const [by, post] = sample(["lay_a", "ckt_a", "ckt_other", "ckt_a", "ckt_missing", "ckt_rc"])
  assert.deepEqual(sourceSchematics(by, post), ["ckt_a"])
  for (const platform of ["desktop", "web"]) {
    const html = details(by, post, platform)
    assert.match(html, /data-do="source-rnl" data-value="ckt_a"[^>]*>Open source schematic/)
    assert.match(html, /data-do="select" data-value="ckt_a"/)
    assert.match(html, /data-do="file" data-value="raw.scs"/)
    if (platform === "desktop") assert.match(html, /data-do="open_file" data-value="raw.scs"/)
  }
  const panel = details(by, post, "panel")
  assert.match(panel, /data-do="select" data-value="ckt_a"/)
  assert.doesNotMatch(panel, /source-rnl/)
  for (const change of [{ kind: "tpl" }, { definition: { form: "transistor" } }])
    assert.doesNotMatch(details(by, { ...post, ...change }, "desktop"), /class="extracted"/)
})

test("layout fallback deduplicates cells and tops and requires loaded same-interface circuits", () => {
  const [by, post] = sample(["ckt_other", "ckt_rc", "lay_a", "lay_missing"])
  assert.deepEqual(sourceSchematics(by, post), ["ckt_b"])
  by.get("lay_a").definition.cells = {}
  assert.deepEqual(sourceSchematics(by, post), ["ckt_b"])
  by.get("lay_a").absent = true
  assert.deepEqual(sourceSchematics(by, post), [])
  assert.match(details(by, post, "web"), /Parasitic R\/C elements are not drawn/)
  assert.doesNotMatch(details(by, post, "web"), /source-rnl/)
})

test("multiple candidates have individual links and no automatic handoff", () => {
  const [by, post] = sample(["ckt_b", "ckt_a", "ckt_b"])
  assert.deepEqual(sourceSchematics(by, post), ["ckt_a", "ckt_b"])
  const notice = details(by, post, "desktop").split('class="extracted">')[1].split("</div>")[0]
  assert.equal(notice.match(/data-do="select"/g).length, 2)
  assert.doesNotMatch(notice, /source-rnl/)
  language("zh")
  try {
    post.references = ["ckt_a"]
    assert.match(details(by, post, "desktop"), /打开源前仿原理图/)
  } finally {
    language("en")
  }
})
