export const rnlViewer = "https://rich-netlist.github.io/rnl/viewer/"
export const layoutViewer = "https://layout-lark.github.io/laylark/viewer/"

export function envelopeMessage(result, ready) {
  const { data, token } = ready
  if (data?.envelope !== "0.1" || data.blobAttachments !== true) return null
  const envelope = JSON.stringify(result.envelope)
  const max = (limit, mib) => Math.min(mib * 1024 ** 2, limit > 0 ? limit : Infinity)
  if (new TextEncoder().encode(envelope).length > max(data.maxControlBytes, 4)) return null
  const attachments = Object.create(null)
  let size = 0
  for (const [key, encoded] of Object.entries(result.attachments_base64)) {
    const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0))
    size += bytes.byteLength
    if (size > max(data.maxWorkspaceBytes, 8)) return null
    attachments[key] = bytes.buffer
  }
  return { laylark_envelope_v1: true, type: "load_envelope", token, envelope, attachments }
}

export function mountLayout(dialog, result, t) {
  const url = new URL(layoutViewer)
  url.search = new URLSearchParams({ embed: "1", origin: location.origin })
  const frame = document.createElement("iframe")
  const status = dialog.querySelector("[role=status]")
  frame.referrerPolicy = "no-referrer"
  frame.title = "Laylark Viewer"
  let token
  const timer = setTimeout(() => {
    status.textContent = t("webTimeout")
  }, 20000)
  function receive(event) {
    if (
      !dialog.open ||
      event.source !== frame.contentWindow ||
      event.origin !== url.origin ||
      typeof event.data !== "string"
    )
      return
    let message
    try {
      message = JSON.parse(event.data)
    } catch {
      return
    }
    if (
      message?.type === "ready" &&
      !token &&
      typeof message.token === "string" &&
      /^[a-f0-9]{48}$/.test(message.token)
    ) {
      token = message.token
      const payload = envelopeMessage(result, message)
      if (!payload) {
        clearTimeout(timer)
        status.textContent = t("webUnsupported")
        return
      }
      frame.contentWindow.postMessage(payload, url.origin, Object.values(payload.attachments))
    } else if (token && message?.token === token && ["status", "error"].includes(message.type)) {
      clearTimeout(timer)
      status.textContent = message.type === "error" ? String(message.data) : ""
    }
  }
  window.addEventListener("message", receive)
  dialog.addEventListener(
    "close",
    () => {
      window.removeEventListener("message", receive)
      clearTimeout(timer)
      frame.remove()
    },
    { once: true },
  )
  frame.src = url.href
  status.after(frame)
}

// Keep only the authenticated popup and its negotiated limits between opens.
// Opening it must stay in the original click, before any worker or network await.
export function rnlChannel(host, timeout = 30000) {
  let session
  const origin = new URL(rnlViewer).origin
  return function open(build) {
    if (!session || session.win.closed) {
      const token = host.crypto.randomUUID()
      const url = new URL(rnlViewer)
      url.search = new URLSearchParams({ api: "1", origin: host.location.origin, token })
      const win = host.open(url.href, "rnl-viewer")
      if (!win) throw Error("popupBlocked")
      session = { win, token }
    } else session.win.focus()
    const current = session
    const { win, token } = current
    const requestId = host.crypto.randomUUID()
    return new Promise((resolve, reject) => {
      let manifest, sent = false, done = false
      const timer = setTimeout(() => finish("webTimeout"), timeout)
      function finish(error) {
        if (done) return
        done = true
        host.removeEventListener("message", receive)
        clearTimeout(timer)
        if (error && session === current) session = null
        if (error) reject(error instanceof Error ? error : Error(error))
        else resolve()
      }
      function send() {
        if (sent || done || !current.ready || !manifest) return
        const message = { rnl: 1, type: "open", token, requestId, manifest }
        try {
          if (new TextEncoder().encode(JSON.stringify(message)).length > current.limit)
            return finish("rnlTooLarge")
          sent = true
          win.postMessage(message, origin)
        } catch (error) {
          finish(error)
        }
      }
      function receive(event) {
        const data = event.data
        if (event.source !== win || event.origin !== origin || data?.rnl !== 1 || data.token !== token) return
        if (data.type === "ready" && !sent) {
          if (
            !Array.isArray(data.features) ||
            !data.features.includes("manifestObject") ||
            !Number.isSafeInteger(data.maxOpenBytes) ||
            data.maxOpenBytes <= 0
          )
            return finish("rnlUnsupported")
          current.limit = Math.min(64 * 1024 ** 2, data.maxOpenBytes)
          current.ready = true
          send()
        } else if (sent && data.requestId === requestId) {
          if (data.type === "loaded") finish()
          if (data.type === "error") finish(data.message || "rnlRejected")
        }
      }
      host.addEventListener("message", receive)
      Promise.resolve()
        .then(build)
        .then((data) => {
          manifest = data
          send()
        }, finish)
    })
  }
}
