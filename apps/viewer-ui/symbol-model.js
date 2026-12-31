// A drawing-only reader for RNL 0.4 §9.2. No expressions, package loads or execution.
const tokens = /"(?:""|[^"])*"|\/\*[\s\S]*?\*\/|\/\/[^\n\r]*|=>|[@$%][\w-]+|[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?|[\w-]+|[^\s]/gi
const orientations = {
  R0: [1, 0, 0, 1], R90: [0, -1, 1, 0], R180: [-1, 0, 0, -1], R270: [0, 1, -1, 0],
  MX: [1, 0, 0, -1], MY: [-1, 0, 0, 1], MXR90: [0, 1, 1, 0], MYR90: [0, -1, -1, 0],
}
const directions = ["right", "up", "left", "down"]

function check(ok) {
  if (!ok) throw Error("Unsupported symbol statement")
}
function number(n) {
  check(Number.isFinite(n))
  return n
}

class Reader {
  constructor(words) {
    this.words = words
    this.i = 0
  }
  get next() { return this.words[this.i] }
  accept(word) {
    if (this.next !== word) return false
    this.i++
    return true
  }
  take(word) {
    const value = this.next
    check(value !== undefined && (!word || word === value))
    this.i++
    return value
  }
  value() {
    const word = this.take()
    if (word.startsWith('"')) return word.slice(1, -1).replaceAll('""', '"')
    if (word === "true" || word === "false") return word === "true"
    return number(Number(word))
  }
  args() {
    const args = Object.create(null)
    if (!this.accept("(")) return args
    let index = 0
    while (!this.accept(")")) {
      const key = this.words[this.i + 1] === "=" ? this.take() : index++
      if (typeof key === "string") this.take("=")
      if (this.accept("[")) {
        const list = []
        while (!this.accept("]")) {
          list.push(this.value())
          this.accept(",")
        }
        args[key] = list
      } else args[key] = this.value()
      this.accept(",")
    }
    return args
  }
  point(locals) {
    if (this.accept("(")) {
      const x = number(this.value())
      this.take(",")
      const y = number(this.value())
      this.take(")")
      return [x, y]
    }
    const point = locals.get(this.take())
    check(point)
    return point
  }
}

function graphic(type, points, style, swap) {
  check(["LINE", "ARC", "BEZIER", "RECTANGLE", "CIRCLE", "ELLIPSE"].includes(type))
  const count = points.length
  if (type === "LINE") check(count >= 2)
  else if (type === "ARC") check(count === 3)
  else if (type === "BEZIER") check(count >= 4 && count % 3 === 1)
  else if (count === 1) {
    const [x, y] = points[0]
    if (type === "CIRCLE") points.push([x + number(style.radius), y])
    else {
      const w = number(swap ? style.height : style.width) / 2
      const h = number(swap ? style.width : style.height) / 2
      points = [[x - w, y - h], [x + w, y + h]]
    }
  } else check(count === 2)
  return { type, points, style }
}

function expand(defs, name) {
  const result = { name, box: defs.get(name)?.box, shapes: [], pins: [], texts: [], partial: false }
  const active = new Set()
  // Bound both recursion and repeated expansion of shared fragments.
  let budget = 64000
  function include(id, transform, locals) {
    const def = defs.get(id)
    check(def && active.size < 32 && !active.has(id))
    active.add(id)
    const origin = transform([0, 0])
    const axis = transform([1, 0])
    const angle = Math.atan2(axis[1] - origin[1], axis[0] - origin[0]) * 180 / Math.PI
    for (const words of def.body) {
      budget -= words.length
      if (budget < 0) {
        result.partial = true
        break
      }
      try {
        const r = new Reader(words)
        if (words.length === 1 && /^[$%]/.test(words[0])) {
          include(words[0], transform, locals)
          continue
        }
        if (words[1] === "@ATTACH") {
          r.take()
          r.take("@ATTACH")
          const [x, y] = r.point(locals)
          r.take("=>")
          r.take("@SET-SYMBOL")
          const target = r.take()
          let code = "R0"
          if (r.accept("=>")) {
            r.take("@ORIENT")
            code = r.args()[0]
          }
          check(!r.next && Object.hasOwn(orientations, code))
          const [a, b, c, d] = orientations[code]
          include(target, ([u, v]) => transform([x + a*u + b*v, y + c*u + d*v]), new Map())
          continue
        }
        let local, point
        if (words[1] === "=") {
          local = r.take()
          r.take("=")
        }
        const owner = r.accept("?")
        if (!owner && !r.next?.startsWith("@")) {
          point = r.point(locals)
          if (local) locals.set(local, point)
          if (!r.next && local) continue
        }
        check(r.next?.startsWith("@"))
        const type = r.take().slice(1)
        const style = r.args()
        if (type === "PIN") {
          check(point && !r.next)
          const terminals = [style.terminal ?? []].flat()
          const i = directions.indexOf(style.direction)
          let direction
          if (i >= 0) {
            const tip = transform([[1,0], [0,1], [-1,0], [0,-1]][i])
            const dx = tip[0] - origin[0], dy = tip[1] - origin[1]
            direction = dx ? (dx > 0 ? "right" : "left") : (dy > 0 ? "up" : "down")
          }
          result.pins.push({ at: transform(point), terminals, direction, label: style.label })
        } else if (type === "TEXT") {
          if (owner) {
            r.take("=>")
            r.take("@PLACE")
            const p = r.args()
            point = [number(p.x ?? p[0]), number(p.y ?? p[1])]
          }
          check(point && !r.next && typeof style[0] === "string")
          if (style.textvisible !== false)
            result.texts.push({ at: transform(point), text: style[0], angle, style })
        } else {
          const points = []
          if (point) points.push(point)
          else {
            r.take("{")
            while (!r.accept("}")) {
              points.push(r.point(locals))
              r.accept(",")
            }
          }
          check(!r.next)
          result.shapes.push(graphic(type, points.map(transform), style, axis[0] === origin[0]))
        }
      } catch {
        result.partial = true
      }
    }
    active.delete(id)
  }
  include(name, (p) => p, new Map())
  return result
}

export function parseSymbols(text) {
  const words = (text.match(tokens) || []).filter((w) => !w.startsWith("//") && !w.startsWith("/*"))
  const defs = new Map()
  const r = new Reader(words)
  while (r.next) {
    const id = r.take()
    if (!/^[$%]/.test(id) || !r.accept("=") || !r.accept("@DEFINE-SYMBOL")) continue
    try {
      const { box } = r.args()
      r.take("{")
      const body = []
      let statement = [], depth = 1
      while (depth) {
        const w = r.take()
        if (w === "{") depth++
        if (w === "}") depth--
        if (!depth || (depth === 1 && w === ";")) {
          if (statement.length) body.push(statement)
          statement = []
        } else statement.push(w)
      }
      defs.set(id, { body, box: Array.isArray(box) && box.length === 4 && box.every(Number.isFinite) ? box : null })
    } catch {
      // Resume looking for the next complete definition.
    }
  }
  const names = [...defs.keys()].filter((id) => id.startsWith("$"))
  return { names, resolve: (id) => expand(defs, id) }
}

export function defaultSymbol(definition) {
  const ports = Array.isArray(definition?.pins) ? definition.pins : []
  const left = Math.ceil(ports.length / 2)
  const h = Math.max(left, 1)
  const pins = ports.map((pin, i) => ({
    at: i < left ? [-h, left - 1 - 2*i] : [h, ports.length - left - 1 - 2*(i-left)],
    terminals: [pin?.name ?? i + 1],
    direction: i < left ? "left" : "right",
  }))
  const name = definition?.module || "?"
  return {
    name, pins, box: [-h, -h, h, h],
    shapes: [graphic("RECTANGLE", [[-h, -h], [h, h]], {}, false)],
    texts: [
      { at: [0, h + 0.8], text: "${name}", style: { size: 0.64 } },
      { at: [0, -h - 0.8], text: name, style: { size: 0.64 } },
    ],
  }
}
