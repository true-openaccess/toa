import test from "node:test"
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { defaultSymbol, parseSymbols } from "../viewer-ui/symbol-model.js"
import { drawSymbol, mountSymbol } from "../viewer-ui/symbol.js"
import { details } from "../viewer-ui/details.js"
import { project } from "../web/runtime.js"

const read = (path) => readFileSync(path, "utf8")
const symbol = (src) => parseSymbols("$MAIN = @DEFINE-SYMBOL {" + src + "}").resolve("$MAIN")

// Record the real renderer's element and attribute writes without a DOM dependency.
// Browser tests exercise the native geometry and viewport.
class Element {
  constructor(tag) {
    this.tag = tag
    this.attrs = {}
    this.children = []
  }
  setAttribute(k, v) { this.attrs[k] = String(v) }
  append(el) { this.children.push(el) }
  getBBox() { return { x: -5, y: -4, width: 12, height: 8 } }
  all() { return [this, ...this.children.flatMap((el) => el.all())] }
}

function render(model) {
  const root = new Element("svg")
  globalThis.document = { createElementNS: (_, tag) => new Element(tag) }
  try {
    const scene = drawSymbol(root, model)
    return { scene, nodes: root.all() }
  } finally {
    delete globalThis.document
  }
}

// A synthetic six-pin amplifier keeps the suite portable. Run the same checks
// on a local OTA-5T sample by setting TOA_TEST_OTA_SYMBOL to its symbol.rnl.
const amp = [
  '%inp=(-5,2) @PIN(terminal="inp", direction="left");',
  '%inn=(-5,-2) @PIN(terminal="inn", direction="left");',
  '%out=(7,0) @PIN(terminal="out", direction="right");',
  '%vdd=(1,4) @PIN(terminal="vdd", direction="up");',
  '%vss=(1,-4) @PIN(terminal="vss", direction="down");',
  '%bias=(-1,-4) @PIN(terminal="vbias", direction="down");',
  "@LINE {(-3,4) (5,0) (-3,-4) (-3,4)};",
  "@LINE {%inp (-3,2)}; @LINE {%inn (-3,-2)}; @LINE {(5,0) %out};",
  "@LINE {%vdd (1,2)}; @LINE {%vss (1,-2)}; @LINE {%bias (-1,-3)};",
  "@LINE {(-2.4,2) (-1.6,2)}; @LINE {(-2,1.6) (-2,2.4)}; @LINE {(-2.4,-2) (-1.6,-2)};",
  '? @TEXT("${name}",key="name") => @PLACE(2,2.2); (0.5,0) @TEXT("OTA");',
].join("\n")

test("amplifier symbol renders pin locations, leads, owner label and closed outline", () => {
  const models = [symbol(amp)]
  if (process.env.TOA_TEST_OTA_SYMBOL) {
    const lib = parseSymbols(read(process.env.TOA_TEST_OTA_SYMBOL))
    models.push(lib.resolve("$OTA_5T"))
  }
  for (const model of models) {
    assert.equal(model.partial, false)
    assert.equal(model.shapes.length, 10)
    assert.equal(model.pins.length, 6)
    assert.deepEqual(model.pins[0].at, [-5, 2])
    assert.deepEqual(model.texts[0].at, [2, 2.2])
    const { scene, nodes } = render(model)
    assert.equal(scene.layers.labels.children.length, 2)
    assert.ok(nodes.some((el) => el.attrs.d === "M-3,-4 L5,0 L-3,4 Z"))
    assert.ok(nodes.some((el) => el.textContent === "← inp"))
    assert.ok(nodes.some((el) => el.textContent === "out →"))
  }
})

test("all primitives, two forms of sized shapes, arrows, colors and collinear arcs", () => {
  const model = symbol(
    '%p=(1,2); @LINE(arrow="both", arrowsize=.3, linestyle="dashed", linewidth=.1, linecolor="#abcd") {%p (3,4)};' +
    '@RECTANGLE(fill="fillcolor", fillcolor="#09f") {(-2,-1) (2,1)}; (0,0) @RECTANGLE(width=4,height=2);' +
    '@CIRCLE {(0,0) (3,4)}; (0,0) @CIRCLE(radius=5);' +
    '@ELLIPSE {(-2,-1) (2,1)}; (0,0) @ELLIPSE(width=4,height=2);' +
    '@ARC(arrow="start") {(1,0) (0,1) (-1,0)}; @ARC {(0,0) (1,0) (2,0)};' +
    '@BEZIER(fill="linecolor",arrow="end") {(0,0) (1,1) (2,1) (3,0) (4,-1) (5,-1) (6,0)};',
  )
  assert.equal(model.partial, false)
  const { nodes } = render(model)
  const shapes = nodes.filter((el) => el.attrs.stroke).map((el) => el.attrs)
  assert.equal(shapes.length, 10)
  assert.equal(shapes[0].stroke, "#abcd")
  assert.equal(shapes[0]["marker-start"], shapes[0]["marker-end"])
  assert.equal(shapes[1].fill, "#09f")
  assert.equal(shapes[1].width, shapes[2].width)
  assert.equal(shapes[3].r, "5")
  assert.deepEqual(shapes[3], shapes[4])
  assert.deepEqual(shapes[5], shapes[6])
  const arc = shapes[7].d.split(" A")[1].split(" ")
  assert.ok(Math.abs(Number(arc[0]) - 1) < 1e-10)
  assert.deepEqual(arc.slice(1), [arc[0], "0", "0", "0", "-1,0"])
  assert.equal(shapes[8].d, "M0,0 L1,0 L2,0")
  assert.match(shapes[9].d, /C1,-1 2,-1 3,0 4,1 5,1 6,0/)
})

test("local fragments, named pins, variants, orientation and partial recovery", () => {
  const lib = parseSymbols([
    "/* $IGNORED = @DEFINE-SYMBOL {} */ // comment",
    '%FRAG = @DEFINE-SYMBOL { %a=(1,0) @PIN(terminal=["D<3>","D<2>"],label="D",direction="right"); @LINE {(0,0) %a} };',
    "$OTHER = @DEFINE-SYMBOL { %FRAG; };",
    "$MAIN = @DEFINE-SYMBOL(box=[-4,-3,4,3]) {",
    '$ARROW @ATTACH (2,1) => @SET-SYMBOL $OTHER => @ORIENT("R90");',
    "$LOOP; $UNAVAILABLE; @UNKNOWN; @BEZIER {(1,2)}; (1,1) @PIN(terminal=2);",
    '@LINE {(0,0) (1,1)} }; $LOOP = @DEFINE-SYMBOL { $MAIN; };',
  ].join("\n"))
  assert.deepEqual(lib.names, ["$OTHER", "$MAIN", "$LOOP"])
  const model = lib.resolve("$MAIN")
  assert.equal(model.partial, true)
  assert.deepEqual(model.box, [-4,-3,4,3])
  assert.deepEqual(model.shapes[0].points, [[2,1],[2,2]])
  assert.equal(model.shapes.length, 2)
  assert.equal(model.pins[0].direction, "up")
  assert.deepEqual(model.pins[0].terminals, ["D<3>", "D<2>"])
  assert.deepEqual(model.pins[1].terminals, [2])
})

test("strings stay inert, including escaped quotes, comment markers and hostile colors", () => {
  const model = symbol(
    '(1,2) @TEXT("<script>""///*x*/</script>",bold=true,italic=true,rotate=90,textcolor="url(https://invalid/)");' +
    '(0,0) @TEXT("\\overline{CS}"); @LINE(linecolor="url(#x)") {(0,0) (1,0)};',
  )
  const { nodes } = render(model)
  const [label, overline] = nodes.filter((el) => el.tag === "text")
  assert.equal(label.textContent, '<script>"///*x*/</script>')
  assert.equal(label.attrs["font-weight"], "bold")
  assert.match(label.attrs.transform, /rotate\(-90\)/)
  assert.equal(overline.textContent, "CS")
  assert.equal(overline.attrs["text-decoration"], "overline")
  assert.equal(label.attrs.fill, "currentColor")
  assert.ok(!nodes.some((el) => el.tag === "script" || el.attrs.stroke === "url(#x)"))
})

test("default block follows the RNL split, spacing and module label on the official interface", async () => {
  const id = "ifc_525dcfcb6929c1ed61bc8a7763dd8632eed740eb"
  const files = new Map(["toa.yaml", "ifc.yaml"].map((p) =>
    [id + "/" + p, readFileSync("examples/official/" + id + "/" + p)]))
  const { snapshot } = await project(new WebAssembly.Module(readFileSync("apps/web/dist/core.wasm")), files)
  const n = snapshot.objects[0]
  const model = defaultSymbol(n.definition)
  assert.deepEqual(model.box, [-4,-4,4,4])
  assert.deepEqual(model.pins.map((p) => p.at), [[-4,3],[-4,1],[-4,-1],[-4,-3],[4,2],[4,0],[4,-2]])
  assert.equal(model.texts[1].text, n.definition.module)
  const { layers } = render(model).scene
  const names = layers.pins.children.filter((el) => el.tag === "text").map((el) => el.textContent)
  assert.deepEqual(names, ["← inp", "← inn", "← clk", "← outp", "outn →", "vdd →", "vss →"])
  assert.deepEqual(layers.labels.children.map((el) => el.textContent), model.texts.map((text) => text.text))
  assert.deepEqual(defaultSymbol({pins: []}).box, [-1,-1,1,1])
  const html = details(new Map(), { ...n, meta: {}, parents: [], next: [], incoming: [] }, "web")
  assert.match(html, /wide symbol-card[\s\S]*ifc.yaml/)
})

test("only distinct pin labels join the ordinary text overlay", () => {
  const model = symbol(
    '(-3,0) @PIN(terminal=1,label="IN+",direction="left");' +
    '(3,0) @PIN(terminal="out",label="out",direction="right");' +
    '(0,3) @PIN(terminal="CS",label="\\overline{CS}",direction="up");',
  )
  const { pins, labels } = render(model).scene.layers
  const marks = pins.children.filter((el) => el.tag === "text")
  assert.deepEqual(marks.map((el) => el.textContent), ["← 1", "out →", "CS ↑"])
  assert.deepEqual(labels.children.map((el) => el.textContent), ["IN+"])
  assert.equal(labels.children[0].attrs.fill, "currentColor")
})

test("a late file result cannot paint after navigation", async () => {
  globalThis.document = { createElementNS: (_, tag) => new Element(tag) }
  try {
    const card = new Element("article")
    let finish
    const file = new Promise((resolve) => { finish = resolve })
    const dispose = mountSymbol(card, { id: "ifc_a", files: { "symbol.rnl": 100 } }, () => file)
    dispose()
    finish({text: "$A = @DEFINE-SYMBOL {}"})
    await file
    assert.equal(card.all().some((el) => el.tag === "svg" || el.tag === "input"), false)
  } finally {
    delete globalThis.document
  }
})

test("offline assets include the complete symbol module graph without inline styles", () => {
  const sw = read("apps/viewer-ui/panel-sw.js")
  const server = read("crates/toa-viewer-serve/src/http.rs")
  const cached = [...sw.matchAll(/"\/([^"]+\.(?:js|css|html|svg|png))"/g)].map((m) => m[1])
  const served = [...server.split("assets!(")[1].split(")")[0].matchAll(/"([^"]+)"/g)].map((m) => m[1])
  assert.deepEqual(new Set([...cached, "panel-sw.js"]), new Set(served))
  for (const file of ["symbol.js", "symbol-model.js"]) {
    assert.ok(cached.includes(file))
    const src = read("apps/viewer-ui/" + file)
    assert.equal(read("apps/web/dist/" + file), src)
    assert.doesNotMatch(src, /innerHTML|\.style\.|style="/)
  }
})
