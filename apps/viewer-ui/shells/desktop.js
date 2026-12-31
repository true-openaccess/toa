import { entries } from "../commands.js"
const { core, event } = window.__TAURI__
export const finishStartup = () => core.invoke("finish_startup")
export const startupTheme = (theme) => core.invoke("startup_theme", { theme })
export let nativeBusy = false
let report
export async function request(q) {
  const picker = ["folder", "list", "export"].includes(q.action)
  if (picker) {
    nativeBusy = true
    report?.()
  }
  try {
    return await core.invoke("request", { q })
  } finally {
    if (picker) {
      nativeBusy = false
      report?.()
    }
  }
}
export const bridge = (action) => core.invoke("bridge", { action })
export async function listen(api, health) {
  report = () => core.invoke("agent_status", health())
  await event.listen("agent-request", async ({ payload }) => {
    const { id, command, args } = payload
    const result = await api.run(command, args)
    await core.invoke("agent_result", { id, result })
  })
  return report
}

let lastShape,
  lastTitle,
  lastEntries = new Map()
let pending = Promise.resolve()
const recheck = new Set()

export async function init(reload, run) {
  await event.listen("open-drop", () => reload("snapshot"))
  await event.listen("menu", ({ payload }) => {
    // Native check items toggle themselves even if the user chooses an
    // already selected radio item. Restore the authoritative JS value.
    recheck.add(payload)
    run(payload)
  })
}

export function updateMenu(plan, title) {
  const sync = async () => {
    if (title !== lastTitle) {
      await core.invoke("set_title", { title })
      lastTitle = title
    }
    const shape = JSON.stringify(plan, (key, v) => (key === "enabled" || key === "checked" ? undefined : v))
    const next = new Map(entries(plan).map((e) => [e.id, e]))
    if (shape !== lastShape) {
      await core.invoke("set_menu", { plan })
      lastShape = shape
    } else {
      for (const [id, entry] of next) {
        const old = lastEntries.get(id)
        if (entry.enabled !== old?.enabled) await core.invoke("set_enabled", { id, enabled: entry.enabled })
        if (entry.checked != null && (entry.checked !== old?.checked || recheck.has(id)))
          await core.invoke("set_check", { id, checked: entry.checked })
      }
    }
    lastEntries = next
    recheck.clear()
  }
  pending = pending.then(sync, sync)
  return pending
}
