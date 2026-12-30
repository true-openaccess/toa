import assert from "node:assert/strict"
import test from "node:test"
import { initSplitter, sidebarWidth } from "../viewer-ui/splitter.js"

test("clamp sidebar preferences and restore the responsive default", () => {
  assert.deepEqual(sidebarWidth(1000, 100), { min: 220, width: 220, max: 640 })
  assert.equal(sidebarWidth(721, 800).width, 361)
  assert.equal(sidebarWidth(1000, null).width, 326)
  assert.equal(sidebarWidth(1200).width, 336)
  assert.equal(sidebarWidth(1800, NaN).width, 370)
})

function fixture(embed = false) {
  let stored = "452"
  let accesses = 0
  const host = {
    addEventListener(_, handler) { this.resize = handler },
    get localStorage() {
      accesses++
      return {
        getItem: () => stored,
        setItem: (_, value) => { stored = value },
        removeItem: () => { stored = null },
      }
    },
  }
  const bar = {
    parentElement: {
      clientWidth: 1000,
      classList: { add() {}, remove() {} },
      style: { setProperty() {} },
    },
    setAttribute(key, value) { this[key] = value },
    setPointerCapture(id) { this.captured = id },
    hasPointerCapture(id) { return this.captured === id },
    releasePointerCapture() { this.captured = null },
  }
  initSplitter(bar, embed, host)
  return {
    host, bar, storage: () => ({ accesses, stored }),
    width: () => bar["aria-valuenow"],
    key: (key) => bar.onkeydown({ key, preventDefault() {} }),
  }
}

test("capture, keyboard resizing, viewport changes, cancellation and reset", () => {
  const { bar, width, key, storage, host } = fixture()
  assert.equal(width(), 452)
  const down = { button: 0, isPrimary: true, clientX: 452, pointerId: 42 }
  bar.onpointerdown(down)
  assert.equal(bar.captured, 42)
  bar.onpointermove({ ...down, clientX: 710 })
  assert.equal(width(), 640)
  bar.onpointercancel({ ...down, type: "pointercancel" })
  assert.equal(width(), 452)
  bar.onpointerdown(down)
  bar.onpointermove({ ...down, clientX: 501 })
  bar.onpointerup({ ...down, type: "pointerup" })
  assert.equal(bar.captured, null)
  assert.equal(storage().stored, "501")
  key("ArrowLeft")
  assert.equal(width(), 493)
  key("ArrowRight")
  assert.equal(width(), 501)
  bar.parentElement.clientWidth = 760
  host.resize()
  assert.equal(width(), 400)
  bar.parentElement.clientWidth = 1000
  host.resize()
  assert.equal(width(), 501)
  bar.ondblclick()
  assert.equal(width(), 326)
  assert.equal(storage().stored, null)
})

test("embedding never accesses browser storage", () => {
  const { bar, key, width, storage } = fixture(true)
  assert.equal(width(), 326)
  key("ArrowRight")
  assert.equal(width(), 334)
  bar.ondblclick()
  assert.equal(storage().accesses, 0)
})
