// Cache only the immutable shell. Snapshots and commands never enter the HTTP cache.
const assets = [
  "/index.html",
  "/style.css",
  "/menu.css",
  "/startup.js",
  "/preferences.js",
  "/app.js",
  "/commands.js",
  "/model.js",
  "/tree.js",
  "/details.js",
  "/symbol.js",
  "/symbol-model.js",
  "/lang.js",
  "/shell.js",
  "/shells/panel.js",
  "/actions.js",
  "/splitter.js",
  "/updates.js",
  "/menubar.js",
  "/agent.js",
  "/toa-logo.svg",
  "/toa-logo-dark.svg",
  "/plain-analog/card-included-light.svg",
  "/plain-analog/card-included-dark.svg",
  "/plain-analog/card-included-zh-light.svg",
  "/plain-analog/card-included-zh-dark.svg",
  "/favicon.svg",
  "/favicon-32.png",
  "/apple-touch-icon.png",
]
const cacheName = "toa-panel-0.1.4"
self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(cacheName)
      .then((cache) => cache.addAll(assets))
      .then(() => self.skipWaiting()),
  )
})
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()))
self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url)
  if (url.origin !== location.origin) return
  if (event.request.method === "POST" && url.pathname === "/panel/probe") {
    event.respondWith(fetch(event.request).catch(() => new Response(null, { status: 204 })))
    return
  }
  const path = url.pathname === "/" ? "/index.html" : url.pathname
  if (event.request.method === "GET" && assets.includes(path))
    event.respondWith(caches.open(cacheName).then((cache) => cache.match(path)))
})
