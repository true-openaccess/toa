import { defaultSymbol, parseSymbols } from "./symbol-model.js"
import { t } from "./lang.js"

const arrows = { right: "→", up: "↑", left: "←", down: "↓" }
const fmt = (n) => String(Number(n.toFixed(4)))
const xy = ([x, y]) => x + "," + -y
const clean = (s) => String(s).replace(/\\overline\{([^{}]*)\}/g, "$1")
const color = (s) =>
  typeof s === "string" && /^#(?:[\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i.test(s) ? s : "currentColor"

function node(parent, tag, attrs = {}, text) {
  const el = document.createElementNS(
    tag === "svg" ? "http://www.w3.org/2000/svg" : parent.namespaceURI, tag,
  )
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value)
  if (text !== undefined) el.textContent = text
  parent.append(el)
  return el
}

// The cross product is in scene coordinates. SVG's positive y points down.
function arc([a, b, c]) {
  const x = b[0] - a[0], y = b[1] - a[1]
  const u = c[0] - a[0], v = c[1] - a[1]
  const cross = x * v - y * u
  if (!cross) return "M" + [a, b, c].map(xy).join(" L")
  const radius = Math.hypot(x, y) * Math.hypot(u, v) * Math.hypot(u-x, v-y) / (2 * Math.abs(cross))
  const large = x * (x-u) + y * (y-v) > 0
  return "M" + xy(a) + " A" + radius + " " + radius + " 0 " + Number(large) + " " + Number(cross < 0) + " " + xy(c)
}

function geometry(type, points) {
  const [[x, y], [u, v]] = points
  const width = Math.abs(u-x), height = Math.abs(v-y)
  switch (type) {
    case "RECTANGLE":
      return ["rect", { x: Math.min(x,u), y: -Math.max(y,v), width, height }]
    case "ELLIPSE":
      return ["ellipse", { cx: (x+u)/2, cy: -(y+v)/2, rx: width/2, ry: height/2 }]
    case "CIRCLE":
      return ["circle", { cx: x, cy: -y, r: Math.hypot(width, height) }]
    case "ARC":
      return ["path", { d: arc(points) }]
    case "BEZIER":
      return ["path", { d: "M" + xy(points[0]) + " C" + points.slice(1).map(xy).join(" ") }]
    case "LINE": {
      const closed = xy(points[0]) === xy(points.at(-1))
      return ["path", { d: "M" + (closed ? points.slice(0,-1) : points).map(xy).join(" L") + (closed ? " Z" : "") }]
    }
  }
}

function drawShape(parent, defs, { type, points, style }, i) {
  const [tag, attrs] = geometry(type, points)
  const ink = color(style.linecolor)
  const line = style.linestyle
  const width = style.linewidth > 0 ? Number(style.linewidth) : 0
  const dash = { dashed: "6 4", dotted: "1 3", "dash-dot": "6 3 1 3" }
  const fill = style.fill === "linecolor" ? ink : style.fill === "fillcolor" ? color(style.fillcolor) : "none"
  const pen = {
    stroke: line === "none" ? "none" : ink,
    "stroke-width": width || (line === "bold" ? 3 : 1.6),
    "stroke-linecap": style.cap === "square" ? "square" : "round",
    "stroke-linejoin": ["miter", "bevel"].includes(style.join) ? style.join : "round",
  }
  if (!width) pen["vector-effect"] = "non-scaling-stroke"
  if (Object.hasOwn(dash, line)) {
    const units = width || 1
    pen["stroke-dasharray"] = dash[line].split(" ").map((n) => n * units).join(" ")
  }
  if (line === "double") {
    node(parent, tag, { ...attrs, ...pen, fill, "stroke-width": width ? width * 3 : 4 })
    pen.stroke = "var(--v-sunken)"
  }
  const el = node(parent, tag, { ...attrs, ...pen, fill: line === "double" ? "none" : fill })
  if (tag === "path" && ["start", "end", "both"].includes(style.arrow)) {
    const id = "symbol-arrow-" + i
    const size = Number(style.arrowsize) || 0.48
    const marker = node(defs, "marker", {
      id, refX: 10, refY: 5, markerWidth: size, markerHeight: size,
      viewBox: "0 0 10 10", orient: "auto-start-reverse", markerUnits: "userSpaceOnUse",
    })
    node(marker, "path", { d: "M0 1L10 5L0 9Z", fill: ink })
    for (const end of ["start", "end"])
      if (style.arrow === end || style.arrow === "both") el.setAttribute("marker-" + end, "url(#" + id + ")")
  }
}

function label(parent, { at, text, angle = 0, style }) {
  const align = style.halign ?? style[1]
  const vertical = style.valign ?? style[2]
  node(parent, "text", {
    transform: "translate(" + xy(at) + ") rotate(" + -(angle + (Number(style.rotate ?? style[4]) || 0)) + ")",
    "font-size": Number(style.size ?? style[3]) || 0.65,
    "font-weight": style.bold ?? style[5] ? "bold" : "normal",
    "font-style": style.italic ?? style[6] ? "italic" : "normal",
    "text-anchor": ["start", "end"].includes(align) ? align : "middle",
    "dominant-baseline": vertical === "top" ? "hanging" : vertical === "bottom" ? "auto" : "central",
    "text-decoration": text.startsWith("\\overline{") ? "overline" : "none",
    fill: color(style.textcolor ?? style[7] ?? style.linecolor),
  }, clean(text))
}

export function drawSymbol(svg, model) {
  const defs = node(svg, "defs")
  const pattern = node(defs, "pattern", { id: "symbol-grid", patternUnits: "userSpaceOnUse" })
  const grid = node(pattern, "path", { class: "symbol-grid", "vector-effect": "non-scaling-stroke" })
  const paper = node(svg, "rect", { fill: "url(#symbol-grid)" })
  const art = node(svg, "g")
  const shapes = node(art, "g")
  model.shapes.forEach((shape, i) => drawShape(shapes, defs, shape, i))
  const bounds = shapes.getBBox()
  const box = model.box || [bounds.x, -bounds.y - bounds.height, bounds.x + bounds.width, -bounds.y]
  const [x, y, u, v] = box
  const layers = {
    box: node(art, "rect", {
      class: "symbol-box", x: Math.min(x,u), y: -Math.max(y,v), width: Math.abs(x-u), height: Math.abs(y-v),
      "vector-effect": "non-scaling-stroke",
    }),
    origin: node(art, "path", { class: "symbol-origin", d: "M-.22 0H.22M0 -.22V.22", "vector-effect": "non-scaling-stroke" }),
    pins: node(art, "g", { class: "symbol-pins" }),
    labels: node(art, "g", { class: "symbol-labels" }),
  }
  for (const text of model.texts) label(layers.labels, text)
  for (const { at: [x, y], direction, terminals, label } of model.pins) {
    const left = direction === "left"
    const side = left ? -1 : 1
    const names = clean(terminals.join(", ") || label || "")
    const arrow = arrows[direction] || ""
    node(layers.pins, "circle", { cx: x, cy: -y, r: 0.12 })
    node(layers.pins, "text", {
      x: x + side * 0.24, y: -y + (direction === "down" ? 0.58 : -0.25),
      "font-size": 0.55, "text-anchor": left ? "end" : "start",
    }, left ? arrow + " " + names : names + " " + arrow)
    if (label && clean(label) !== names) {
      node(layers.labels, "text", {
        fill: "currentColor",
        x: x - side * 0.22, y: -y, "dominant-baseline": "central",
        "font-size": 0.5, "text-anchor": left ? "start" : "end",
      }, clean(label))
    }
  }
  return { box, layers, bounds: art.getBBox(), paper, pattern, grid }
}

function viewport(svg, { bounds, paper, grid, pattern }, controls, signal) {
  let zoom = 1, cx, cy, drag, scale
  const { x, y, width, height } = bounds
  function paint() {
    const w = svg.clientWidth, h = svg.clientHeight
    if (!w || !h) return
    scale = zoom * Math.min(w / (width + 1.6), (h - 20) / (height + 1.4))
    if (!(scale > 0)) return
    const view = [cx - w / (2*scale), cy - h / (2*scale), w / scale, h / scale]
    svg.setAttribute("viewBox", view.join(" "))
    for (const [i, key] of ["x", "y", "width", "height"].entries()) paper.setAttribute(key, view[i])
    const step = 2 ** Math.round(Math.log2(26 / scale))
    pattern.setAttribute("width", step)
    pattern.setAttribute("height", step)
    grid.setAttribute("d", "M0 " + step + "V0H" + step)
  }
  function fit() {
    zoom = 1
    cx = x + width / 2
    cy = y + height / 2
    paint()
  }
  function magnify(factor, dx = 0, dy = 0) {
    if (!scale) return
    const next = Math.min(64, Math.max(0.1, zoom * factor))
    cx += dx * (1 - zoom / next) / scale
    cy += dy * (1 - zoom / next) / scale
    zoom = next
    paint()
  }
  for (const [caption, action, title] of [
    [t("symbolFit"), fit, t("symbolFit")],
    ["+", () => magnify(1.25), t("symbolZoomIn")],
    ["−", () => magnify(0.8), t("symbolZoomOut")],
  ]) node(controls, "button", { title, "aria-label": title }, caption).addEventListener("click", action, { signal })
  const on = (type, fn) => svg.addEventListener(type, fn, { signal, passive: false })
  on("wheel", (event) => {
    event.preventDefault()
    const rect = svg.getBoundingClientRect()
    magnify(Math.exp(-event.deltaY * 0.002), event.clientX - rect.left - rect.width/2, event.clientY - rect.top - rect.height/2)
  })
  on("dblclick", fit)
  on("keydown", (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return
    if (["0", "f", "F"].includes(event.key)) fit()
    else if (["+", "="].includes(event.key)) magnify(1.25)
    else if (event.key === "-") magnify(0.8)
    else return
    event.preventDefault()
    event.stopPropagation()
  })
  on("pointerdown", (e) => {
    if (e.button !== 0 || !e.isPrimary) return
    svg.focus({ preventScroll: true })
    svg.setPointerCapture(e.pointerId)
    drag = { id: e.pointerId, x: e.clientX, y: e.clientY, cx, cy }
  })
  on("pointermove", (e) => {
    if (drag?.id !== e.pointerId) return
    cx = drag.cx - (e.clientX - drag.x) / scale
    cy = drag.cy - (e.clientY - drag.y) / scale
    paint()
  })
  on("lostpointercapture", () => { drag = null })
  fit()
  const observer = new ResizeObserver(paint)
  observer.observe(svg)
  signal.addEventListener("abort", () => observer.disconnect(), { once: true })
}

function preview(host, model, toggles, signal) {
  const wrap = node(host, "div", { class: "symbol-view" })
  const svg = node(wrap, "svg", { tabindex: 0, role: "img", "aria-label": t("symbol") + " " + model.name })
  const scene = drawSymbol(svg, model)
  viewport(svg, scene, node(wrap, "div", { class: "symbol-tools" }), signal)
  for (const [key, layer] of Object.entries(scene.layers)) {
    const input = toggles[key]
    const update = () => layer.setAttribute("display", input.checked ? "inline" : "none")
    update()
    input.addEventListener("change", update, { signal })
  }
  const summary = node(host, "div", { class: "symbol-summary" })
  node(summary, "code", {}, t("symbolBox") + " = [" + scene.box.map(fmt).join(", ") + "]")
  if (model.partial) node(summary, "span", { class: "symbol-warning" }, t("symbolPartial"))
  if (!model.pins.length) return
  const table = node(node(host, "div", { class: "symbol-table" }), "table")
  const head = node(node(table, "thead"), "tr")
  for (const key of ["symbolTerminal", "symbolDirection", "symbolAt"]) node(head, "th", {}, t(key))
  const rows = node(table, "tbody")
  for (const { terminals, label, at, direction } of model.pins) {
    const row = node(rows, "tr")
    node(row, "td", {}, clean(terminals.join(", ") || label || "—"))
    node(row, "td", {}, arrows[direction] || "—")
    node(row, "td", {}, "(" + at.map(fmt).join(", ") + ")")
  }
}

export function mountSymbol(card, n, request) {
  const lifetime = new AbortController()
  let current
  const header = node(card, "div", { class: "symbol-header" })
  node(header, "h3", {}, t("symbol"))
  const source = node(header, "small", { role: "status" }, t("loading"))
  const toolbar = node(card, "div", { class: "symbol-toolbar" })
  const host = node(card, "div")
  async function load() {
    let library
    const member = Object.hasOwn(n.files, "symbol.rnl")
    if (member) {
      const file = await request({ action: "file", id: n.id, file: "symbol.rnl" })
      if (lifetime.signal.aborted) return
      if (!file.text || file.truncated) throw Error()
      library = parseSymbols(file.text)
      if (!library.names.length) throw Error()
    }
    source.textContent = member ? "symbol.rnl" : t("symbolDefault")
    let select
    if (library?.names.length > 1) {
      select = node(header, "select", { "aria-label": t("symbol") })
      for (const name of library.names) node(select, "option", {}, name)
    } else if (member) node(header, "code", {}, library.names[0])
    const toggles = {}
    for (const key of ["Box", "Origin", "Pins", "Labels"]) {
      const label = node(toolbar, "label")
      const input = node(label, "input", { type: "checkbox" })
      input.checked = true
      toggles[key.toLowerCase()] = input
      node(label, "span", {}, t("symbol" + key))
    }
    function show() {
      current?.abort()
      current = new AbortController()
      host.replaceChildren()
      const model = library ? library.resolve(select?.value || library.names[0]) : defaultSymbol(n.definition)
      preview(host, model, toggles, current.signal)
    }
    select?.addEventListener("change", show, { signal: lifetime.signal })
    show()
  }
  load().catch(() => {
    if (!lifetime.signal.aborted) source.textContent = t("symbolUnavailable")
  })
  return () => {
    lifetime.abort()
    current?.abort()
  }
}
