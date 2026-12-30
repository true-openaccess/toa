import { test } from "node:test"
import { readFileSync } from "node:fs"
import assert from "node:assert/strict"
import { project } from "../web/runtime.js"
import { index, initial, lineage } from "../viewer-ui/model.js"
import { renderTree } from "../viewer-ui/tree.js"

function moduleFor(name) {
  return new WebAssembly.Module(readFileSync("apps/web/dist/" + name + ".wasm"))
}

test("hash and browse an actual two-generation virtual tree", async () => {
  const core = moduleFor("core")
  const trees = new Map()
  async function add(base) {
    const draft = "doc_draft-note"
    const files = new Map([["toa.yaml", "toa: 1\ntype: doc\ntitle: Note\nlicense: MIT\n"]])
    if (base) {
      files.set("toa.yaml", files.get("toa.yaml") + "base: " + base + "\n")
      files.set("history.json", JSON.stringify({ history: [base] }, null, 2) + "\n")
    }
    function members(id) {
      return [...files].map(([path, text]) => [id + "/" + path, Buffer.from(text)])
    }
    const { snapshot } = await project(core, new Map(members(draft)))
    const id = "doc_" + snapshot.objects[0].hash
    for (const [p, b] of members(id)) trees.set(p, b)
    return id
  }
  const parent = await add()
  const child = await add(parent)
  const { snapshot } = await project(core, trees)
  const by = index(snapshot)
  assert.equal(by.get(child).checks.tree_hash, "pass")
  assert.deepEqual(by.get(child).history, [parent])
  assert.deepEqual(lineage(by, by.get(child)), [parent])
  assert.match(renderTree(by, initial()).html, /⧉2/)
})

test("the worker's in-memory files produce a Format 3 library", async () => {
  const path = "ckt_draft-example"
  const files = new Map([
    [path + "/toa.yaml", Buffer.from("toa: 1\ntype: ckt\ntitle: Example\n")],
    [path + "/ckt.yaml", Buffer.from("subckt: inv\nform: ideal\nfiles: {netlist: [inv.sp]}\n")],
    [path + "/inv.sp", Buffer.from("* example\n.subckt inv a y\nR1 a y 1k\n.ends inv\n")],
  ])
  const manifest = await project(moduleFor("export"), files, { path, mode: "rnl" })
  assert.equal(manifest.format, 3)
  assert.equal(manifest.files[manifest.entries[0]].src, path + "/inv.sp")
})
