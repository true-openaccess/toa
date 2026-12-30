import { test } from "node:test"
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { project } from "../web/runtime.js"
const mod = (name) => new WebAssembly.Module(readFileSync("apps/web/dist/" + name + ".wasm"))
const path = "lay_draft-demo"
const fixture = new Map(
  Object.entries({
    "toa.yaml": "toa: 1\ntype: lay\ntitle: Demo\nlicense: MIT\n",
    "lay.yaml":
      "kind: laylark\nlanguage: laylark_0_2\nclasses:\n  tech.lyk:Tech: {tech: Tech}\ntechmap:\n  Tech: {abstract: false, source: {self: tech.lyk}, bases: [BaseTech]}\nentries:\n  main.lyk:main: {tech: Tech}\n",
    "src/tech.lyk": "from __future__ import laylark_0_2\nclass Tech(BaseTech):\n    pass\n",
    "src/main.lyk": "from __future__ import laylark_0_2\n@entry\ndef main():\n    pass\n",
  }).map(([p, b]) => [path + "/" + p, Buffer.from(b)]),
)

test("Worker ABI, draft and actual Laylark projections", async () => {
  const { snapshot } = await project(mod("core"), fixture)
  assert.equal(snapshot.objects[0].draft, true)
  assert.equal(snapshot.objects[0].mtime, null)
  for (const mode of ["web", "embed"]) {
    const result = await project(mod("export"), fixture, { path, mode })
    const envelope = result.envelope || result
    assert.equal(envelope.schema, "laylark.workspace_envelope")
    assert.equal(envelope.schema_version, "0.1")
  }
})
