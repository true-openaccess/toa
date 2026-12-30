const key = "toa.sidebarWidth"
const min = 220

export function sidebarWidth(available, preferred) {
  const max = Math.max(min, available - 360)
  const initial = Math.min(370, Math.max(326, available * 0.28))
  const width = Number.isFinite(preferred) && preferred > 0 ? preferred : initial
  return { min, max, width: Math.round(Math.min(max, Math.max(min, width))) }
}

export function initSplitter(bar, embed, host = window) {
  const workspace = bar.parentElement
  let preferred, drag, width
  if (!embed) {
    try {
      preferred = Number(host.localStorage.getItem(key))
    } catch {
      // Storage can be disabled by the browser.
    }
  }

  function layout() {
    const bounds = sidebarWidth(workspace.clientWidth, preferred)
    width = bounds.width
    workspace.style.setProperty("--sidebar-width", width + "px")
    bar.setAttribute("aria-valuemin", bounds.min)
    bar.setAttribute("aria-valuemax", bounds.max)
    bar.setAttribute("aria-valuenow", width)
  }

  function commit(value) {
    preferred = value
    layout()
    if (embed) return
    try {
      if (value == null) host.localStorage.removeItem(key)
      else host.localStorage.setItem(key, String(width))
    } catch {
      // Resizing still works for the current page.
    }
  }

  bar.onpointerdown = (event) => {
    if (event.button !== 0 || !event.isPrimary || drag) return
    bar.setPointerCapture(event.pointerId)
    drag = { id: event.pointerId, x: event.clientX, width, preferred }
    workspace.classList.add("resizing")
  }
  bar.onpointermove = (event) => {
    if (event.pointerId !== drag?.id) return
    preferred = Math.max(min, drag.width + event.clientX - drag.x)
    layout()
  }
  function finish(event) {
    if (event.pointerId !== drag?.id) return
    const saved = drag.preferred
    drag = null
    workspace.classList.remove("resizing")
    if (bar.hasPointerCapture(event.pointerId)) bar.releasePointerCapture(event.pointerId)
    if (event.type === "pointerup") commit(width)
    else {
      preferred = saved
      layout()
    }
  }
  bar.onpointerup = bar.onpointercancel = bar.onlostpointercapture = finish
  bar.ondblclick = () => commit(null)
  bar.onkeydown = (event) => {
    if (event.altKey || event.metaKey || event.ctrlKey) return
    if (!["ArrowLeft", "ArrowRight"].includes(event.key)) return
    event.preventDefault()
    const step = event.key === "ArrowLeft" ? -8 : 8
    commit(sidebarWidth(workspace.clientWidth, width + step).width)
  }
  host.addEventListener("resize", layout)
  layout()
}
