import { t, esc, button as btn } from "./lang.js"

export function inclusionCard(lang) {
  const zh = lang === "zh"
  const href = zh ? "https://plain-analog.github.io/zh/" : "https://plain-analog.github.io/"
  const alt = zh ? "PlainAnalog 已收录" : "Included in PlainAnalog Design Flow"
  const base = "./plain-analog/card-included-" + (zh ? "zh-" : "")
  const image = (theme) =>
    `<img class="${theme}" src="${base}${theme}.svg" width="${zh ? 227 : 236}" height="40" alt="${alt}">`
  return (
    `<a class="inclusion" href="${href}" target="_blank" rel="noopener noreferrer">` +
    image("light") + image("dark") + "</a>"
  )
}

export function download(data, name) {
  const a = document.createElement("a")
  a.href = URL.createObjectURL(new Blob([jsonText(data)], { type: "application/json" }))
  a.download = name
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 10000)
}

const jsonText = (data) => JSON.stringify(data, null, 2) + "\n"

export async function saveExport(query, request, host = window, fallback = download) {
  if (typeof host.showSaveFilePicker !== "function") {
    const { data, name } = await request(query)
    fallback(data, name)
    return
  }
  // Open the picker in the original click, before awaiting the worker or HTTP.
  let handle
  try {
    handle = await host.showSaveFilePicker({
      suggestedName: query.mode === "rnl" ? "library.rnl.json" : "workspace-envelope.json",
      types: [{ description: "JSON", accept: { "application/json": [".json"] } }],
    })
  } catch (error) {
    if (error.name === "AbortError") return
    throw error
  }
  const { data } = await request(query)
  const stream = await handle.createWritable()
  try {
    await stream.write(jsonText(data))
    await stream.close()
  } catch (error) {
    await stream.abort?.().catch(() => {})
    throw error
  }
}

export function launchFeedback(action, result) {
  // File-open failures reject the request and reach the common error dialog.
  if (action !== "open" || result.launched) return ""
  const status = result.error
    ? t("launchFailed") + "<pre>" + esc(result.error) + "</pre>"
    : t("noApp") + " " + esc(result.extension)
  return (
    "<p>" +
    status +
    "</p>" +
    t("handoff") +
    "<pre>" +
    esc(result.path) +
    "</pre>" +
    btn("handoff_folder", t("openFolder"), result.path)
  )
}
