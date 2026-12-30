import { keyLabel } from "./commands.js"

// A bar and its popup menus share one roving tab stop. Popup buttons stay
// outside the tab order. Arrow keys move focus across siblings or levels.
export function menubar(bar, run, mac) {
  let previous,
    alt = false
  const triggers = () => [...bar.querySelectorAll('[aria-expanded="true"]')]
  const buttons = (menu) => [...menu.querySelectorAll(":scope > div > button:not(:disabled)")]
  const owner = (menu) => menu.previousElementSibling
  const parent = (b) => b.parentElement.parentElement
  const active = () => bar.contains(document.activeElement)
  function close(restore = false) {
    const focused = active() && document.activeElement
    if (focused && parent(focused) !== bar) focused.blur()
    for (const b of triggers()) b.setAttribute("aria-expanded", "false")
    if (restore && focused) {
      if (previous?.isConnected && !bar.contains(previous)) previous.focus()
      else document.activeElement.blur()
    }
  }
  function focus(b) {
    if (!b) return
    if (parent(b) === bar) for (const title of buttons(bar)) title.tabIndex = title === b ? 0 : -1
    b.focus({ preventScroll: true })
    if (parent(b) !== bar) b.scrollIntoView({ block: "nearest" })
  }
  function open(b, keyboard = false, last = false) {
    for (const other of triggers())
      if (!other.parentElement.contains(b)) other.setAttribute("aria-expanded", "false")
    if (b.disabled) return
    focus(b)
    const menu = b.nextElementSibling
    if (!menu) return
    b.setAttribute("aria-expanded", "true")
    const rect = b.getBoundingClientRect()
    const top = parent(b) === bar
    let x = top ? rect.left : rect.right
    let y = top ? rect.bottom : rect.top - 4
    menu.style.maxHeight = ""
    if (!top && x + menu.offsetWidth > innerWidth) {
      x = rect.left - menu.offsetWidth
      // On narrow screens keep the trigger visible, even when neither
      // side has space. Long submenus scroll within the available height.
      if (x < 0) {
        const above = rect.top > innerHeight - rect.bottom
        menu.style.maxHeight = (above ? rect.top : innerHeight - rect.bottom) - 2 + "px"
        x = rect.left
        y = above ? rect.top - menu.offsetHeight : rect.bottom
      }
    }
    menu.style.left = Math.max(2, Math.min(x, innerWidth - menu.offsetWidth - 3)) + "px"
    menu.style.top = Math.max(2, Math.min(y, innerHeight - menu.offsetHeight - 3)) + "px"
    if (keyboard) focus(buttons(menu).at(last ? -1 : 0))
  }
  function build(menu, items) {
    for (const entry of items) {
      const wrap = document.createElement("div")
      menu.append(wrap)
      if (entry.kind === "separator") {
        wrap.setAttribute("role", "separator")
        continue
      }
      wrap.setAttribute("role", "none")
      const b = document.createElement("button")
      b.type = "button"
      b.tabIndex = menu === bar && menu.firstChild === wrap ? 0 : -1
      b.dataset.command = entry.id
      b.disabled = !entry.enabled
      b.setAttribute("aria-disabled", String(!entry.enabled))
      b.setAttribute(
        "role",
        entry.radio ? "menuitemradio" : entry.checked != null ? "menuitemcheckbox" : "menuitem",
      )
      if (entry.checked != null) b.setAttribute("aria-checked", String(entry.checked))
      b.textContent = entry.text
      wrap.append(b)
      if (entry.shortcut) {
        const k = document.createElement("kbd")
        k.textContent = keyLabel(entry.shortcut, mac)
        b.append(k)
      }
      if (entry.items) {
        b.setAttribute("aria-haspopup", "menu")
        b.setAttribute("aria-expanded", "false")
        const list = document.createElement("div")
        list.setAttribute("role", "menu")
        list.setAttribute("aria-label", entry.text)
        wrap.append(list)
        build(list, entry.items)
      }
      b.onpointermove = (event) => {
        if (event.pointerType === "mouse" && document.activeElement !== b && triggers().length) open(b)
      }
      b.onclick = (event) => {
        if (entry.items) {
          if (b.getAttribute("aria-expanded") === "true") {
            if (menu === bar) close(true)
            else if (event.pointerType !== "mouse") b.setAttribute("aria-expanded", "false")
          } else open(b)
        } else {
          close(true)
          run(entry.id)
        }
      }
    }
  }
  function step(b, delta) {
    const list = buttons(parent(b))
    return list[(list.indexOf(b) + delta + list.length) % list.length]
  }
  function activate() {
    if (active()) return close(true)
    previous = document.activeElement
    focus(buttons(bar)[0])
  }
  window.addEventListener("keydown", (e) => {
    alt = e.key === "Alt" && !e.ctrlKey && !e.shiftKey && !e.metaKey
    if (bar.hidden || document.querySelector("dialog[open]") || e.isComposing || e.defaultPrevented) {
      alt = false
      return
    }
    if (alt) return
    if (e.key === "F10" && !e.shiftKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault()
      activate()
      return
    }
    if (!active()) return
    if (e.key === "Tab") {
      close()
      return
    }
    const b = document.activeElement,
      menu = parent(b)
    const top = menu === bar
    const nested = !top && parent(owner(menu)) !== bar
    const move = e.key === "ArrowRight" ? 1 : -1
    switch (e.key) {
      case "Escape":
        if (nested) {
          owner(menu).setAttribute("aria-expanded", "false")
          focus(owner(menu))
        } else close(true)
        break
      case "ArrowUp":
      case "ArrowDown":
        if (top) open(b, true, e.key === "ArrowUp")
        else {
          const next = step(b, e.key === "ArrowUp" ? -1 : 1)
          if (b.nextElementSibling) b.setAttribute("aria-expanded", "false")
          focus(next)
        }
        break
      case "ArrowRight":
      case "ArrowLeft":
        if (!top && move === 1 && b.nextElementSibling) open(b, true)
        else if (nested && move === -1) {
          owner(menu).setAttribute("aria-expanded", "false")
          focus(owner(menu))
        } else {
          const title = step(top ? b : owner(nested ? parent(owner(menu)) : menu), move)
          if (triggers().length) open(title, true)
          else focus(title)
        }
        break
      case "Enter":
      case " ":
        if (b.nextElementSibling) open(b, true)
        else b.click()
        break
      default:
        return
    }
    e.preventDefault()
  })
  window.addEventListener("keyup", (e) => {
    if (alt && e.key === "Alt" && !bar.hidden) {
      alt = false
      e.preventDefault()
      activate()
    }
  })
  document.addEventListener(
    "pointerdown",
    (e) => {
      alt = false
      if (!bar.contains(e.target)) close()
      else if (!active()) previous = document.activeElement
    },
    true,
  )
  window.addEventListener("blur", () => {
    alt = false
    close()
  })
  window.addEventListener("resize", () => close())
  return (plan) => {
    close()
    bar.hidden = !plan.length
    bar.replaceChildren()
    build(bar, plan)
  }
}
