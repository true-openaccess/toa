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
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
  if (window.__TAURI__) {
    const desktop = await import("./shells/desktop.js")
    await desktop.finishStartup()
  }
}

if (typeof document !== "undefined") {
  start(document, painted, async () => {
    await Promise.all([stylesheet("./style.css"), stylesheet("./menu.css")])
    await import("./app.js")
  }).catch((error) => {
    document.getElementById("inspector").textContent = String(error)
  })
}
