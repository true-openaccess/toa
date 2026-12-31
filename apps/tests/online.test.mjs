import test from "node:test"
import assert from "node:assert/strict"
import { envelopeMessage } from "../viewer-ui/shells/online.js"
import { details } from "../viewer-ui/details.js"
import { index } from "../viewer-ui/model.js"

test("Laylark load_envelope uses the frame token, serialized envelope and binary buffers", () => {
  const ready = { token: "a".repeat(48), data: { envelope: "0.1", blobAttachments: true } }
  const result = {
    envelope: {schema: "laylark.workspace_envelope", schema_version:"0.1"},
    attachments_base64: {b0001: "AAYAAg=="},
  }
  const payload = envelopeMessage(result, ready)
  assert.equal(payload.laylark_envelope_v1, true)
  assert.equal(payload.type, "load_envelope")
  assert.equal(payload.token, ready.token)
  assert.deepEqual(JSON.parse(payload.envelope), result.envelope)
  assert.deepEqual([...new Uint8Array(payload.attachments.b0001)], [0, 6, 0, 2])
  assert.equal(envelopeMessage(result, {data:{}}), null)
  ready.data.maxWorkspaceBytes = 2
  assert.equal(envelopeMessage(result, ready), null)
})

test("file and viewer actions follow the platform and escape object member names", () => {
  const by = index({catalog:{},objects:[{
    id:"ckt_draft-test", kind:"ckt", files:{'a"b.rnl':10}, checks:{}, diagnostics:[],
    reference_files:[], references:[], dependencies:[], roles:[], external:[], history:[],
  }]})
  const render = p=>details(by,by.get("ckt_draft-test"),p,false)
  assert.match(render("desktop"), /data-do="open_file" data-value="a&quot;b.rnl"/)
  assert.match(render("desktop"), /data-do="open"/)
  assert.doesNotMatch(render("panel"), /data-do="(open_file|open|export|online|reveal)"/)
  assert.match(render("web"), /data-do="online"/)
  assert.doesNotMatch(render("web"), /data-do="open_file"/)
})

test("GDS is desktop-only and cell libraries never offer entry actions", () => {
  const id = "lay_draft-demo"
  function render(platform, definition) {
    const by = index({ catalog: {}, objects: [{ id, definition, files: {}, checks: {}, diagnostics: [], reference_files: [] }] })
    return details(by, by.get(id), platform, false)
  }
  for (const gds of [{ kind: "gds", path: "top.gds" }, { kind: "gds", file: "external.gds" }]) {
    const desktop = render("desktop", gds)
    assert.match(desktop, /data-do="open"/)
    assert.doesNotMatch(desktop, /id="format"|data-do="export"/)
    assert.doesNotMatch(render("web", gds), /id="format"|data-do="(online|export|open)"/)
  }
  for (const platform of ["desktop", "web"]) {
    const cells = render(platform, { kind: "laylark", entries: {} })
    assert.match(cells, /No @entry in lay.yaml/)
    assert.doesNotMatch(cells, /id="format"|data-do="(online|export|open)"/)
    const layout = render(platform, { kind: "laylark", entries: { a: {}, b: {} } })
    assert.match(layout, /id="entry"/)
    assert.match(layout, /id="format"/)
    assert.match(layout, /data-do="export"/)
    assert.match(layout, platform === "desktop" ? /data-do="open"/ : /data-do="online"/)
  }
})
