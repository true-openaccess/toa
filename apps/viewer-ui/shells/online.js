// Only the web shell imports this module. RNL's external manifest channel
// expects a URL (Format 1), not the in-place Format 3 library we generate.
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
