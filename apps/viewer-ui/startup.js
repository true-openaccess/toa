import { applyPreferences, preferences } from "./preferences.js"
// Keep the first paint independent of both the stylesheets and the app module graph.
function stylesheet(path) {
  return new Promise((resolve, reject) => {
    const link = document.createElement("link")
    link.rel = "stylesheet"
    link.href = path
    link.onload = resolve
    link.onerror = () => reject(Error("Cannot load " + path))
    document.head.append(link)
  })
}

export async function start(doc, ready, load) {
  try {
    await ready()
    doc.getElementById("startup-status").textContent = "Starting…"
    await load()
  } finally {
    doc.getElementById("startup")?.remove()
    doc.body.classList.remove("starting")
  }
}

async function painted() {
  // A covered or background WebView can throttle animation frames indefinitely.
  // Allow two frames in the normal case, but never gate startup on visibility.
  const shell = window.__TAURI__ && import("./shells/desktop.js")
  await new Promise((resolve) => {
    const fallback = setTimeout(resolve, 150)
    requestAnimationFrame(() => requestAnimationFrame(() => {
      clearTimeout(fallback)
      resolve()
    }))
  })
  if (shell) await (await shell).finishStartup()
}

if (typeof document !== "undefined") {
  if (new URLSearchParams(location.search).get("shell") === "panel" && location.hash) {
    const secret = new URLSearchParams(location.hash.slice(1)).get("k")
    history.replaceState(null, "", location.pathname + location.search)
    if (secret) sessionStorage.setItem("toa.panel", secret)
  }
  const embed = new URLSearchParams(location.search).get("embed") === "1"
  applyPreferences(document, preferences(window, embed).resolve())
  start(document, painted, async () => {
    await Promise.all([stylesheet("./style.css"), stylesheet("./menu.css")])
    await import("./app.js")
  }).catch((error) => {
    document.getElementById("inspector").textContent = String(error)
  })
}
