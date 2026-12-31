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

test("Mode B embed leaves the PDK slot unbound and carries the circuit and its included netlist", async () => {
  const core = mod("core")
  const files = new Map()
  async function seal(kind, members) {
    const paths = (id) => Object.entries(members).map(([p, text]) => [id + "/" + p, Buffer.from(text)])
    const { snapshot } = await project(core, new Map(paths(kind + "_draft-mini")))
    const id = kind + "_" + snapshot.objects[0].hash
    for (const [p, bytes] of paths(id)) files.set(p, bytes)
    return id
  }
  const ifc = await seal("ifc", {
    "toa.yaml": "toa: 1\ntype: ifc\nlicense: MIT\ntitle: Mini\n",
    "ifc.yaml": "module: mini\npins:\n- {name: a, direction: in}\n- {name: b, direction: out}\n",
  })
  const netlist = "* mini\n.subckt mini a b\nr1 a b 1k\n.ends mini\n"
  const ckt = await seal("ckt", {
    "toa.yaml": "toa: 1\ntype: ckt\ntitle: Mini\nlicense: MIT\ndependencies:\n  toa: [" + ifc + "]\n",
    "ckt.yaml": "ifc: " + ifc + "\nsubckt: mini\nform: ideal\nfiles:\n  netlist: [mini.sp]\n",
    "mini.sp": netlist,
  })
  const layout = await seal("lay", {
    "toa.yaml": "toa: 1\ntype: lay\ntitle: Mini\nlicense: MIT\ndependencies:\n  toa: [" + ckt + "]\n",
    "lay.yaml": "kind: laylark\nlanguage: laylark_0_2\nuses: {pdk: external}\n" +
      "techmap:\n  Tech: {abstract: false, source: {slot: pdk, path: tech.lyk}, bases: [BaseTech]}\n" +
      "entries:\n  main.lyk:main: {tech: Tech, netlists: {sch: " + ckt + "}}\n",
    "src/main.lyk": "from __future__ import laylark_0_2\nload('@pdk/tech.lyk', 'Tech')\n" +
      "@entry(tech=Tech, dbu=0.001, grid=0.005, netlists={'sch':'input.sp'})\ndef main():\n    pass\n",
  })
  const { envelope } = await project(mod("export"), files, { path: layout, mode: "embed" })
  assert.equal(envelope.schema, "laylark.workspace_envelope")
  assert.equal(envelope.schema_version, "0.1")
  const config = JSON.parse(envelope.eval_config)
  assert.equal(config.roots[layout].mounts?.pdk, undefined)
  const net = config.netlist_map.sch
  assert.equal(net.path, "input.sp")
  const members = envelope.directories[net.roots[0]].files
  const include = members["input.sp"].text.match(/"([^"]+)"/)[1]
  assert.equal(members[include].text, netlist)
})
