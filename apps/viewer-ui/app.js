import { applyPreferences, preferences } from "./preferences.js"
import { menuPlan, entries, shortcut, keyLabel, sortKeys } from "./commands.js"
import { initSplitter } from "./splitter.js"
import { checkUpdates, homepage, repository, updateContent } from "./updates.js"
import { menubar } from "./menubar.js"
import { platform, shell } from "./shell.js"
import { saveExport, launchFeedback, inclusionCard } from "./actions.js"
import { lang, language, t, esc, button as btn } from "./lang.js"
import { initial, index, lenses, select, switchView, toggle, typeCounts, types } from "./model.js"
import { renderTree } from "./tree.js"
import { mountSymbol } from "./symbol.js"
import { details } from "./details.js"

const panel = platform === "panel"
const VIEWER_VERSION = "0.1.4"
const $ = (s) => document.querySelector(s),
  body = document.body
const embed = new URLSearchParams(location.search).get("embed") === "1"
body.classList.toggle("embed", embed)
initSplitter($("#splitter"), embed)
const narrow = matchMedia("(max-width: 720px)")
const dialog = $("dialog")
const typeFilter = $("#type-filter")
const filterIcon =
  '<svg aria-hidden="true" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" ' +
  'stroke-width="1.5" stroke-linejoin="round"><path d="M2 2.5h12L9.5 8v4.25l-3 1.5V8Z"/></svg>'
let s = initial(),
  by = new Map(),
  warnings = [],
  tree,
  graph = false,
  pick,
  epoch = 0
const prefs = preferences(window, embed)
const initialPrefs = prefs.resolve()
language(initialPrefs.lang)
let theme = initialPrefs.theme,
  plan = [],
  loaded = false
const mac = /Mac/.test(navigator.platform)
const nativeKeys = platform === "desktop" && !/Win/.test(navigator.platform)
const pageMenu = platform === "desktop" || embed || panel ? null : menubar($("#menubar"), command, mac)
body.classList.toggle("panel", panel)
let agent, connection, report, ready = false, notifying = false

function health() {
  return { ready, busy: !!shell.nativeBusy || body.hasAttribute("aria-busy"), loaded }
}
function changed() {
  if (!agent || notifying) return
  notifying = true
  queueMicrotask(() => {
    notifying = false
    agent.changed()
    if (connection) report?.()
  })
}
function status() {
  const footer = $("#status")
  footer.hidden = platform === "web"
  if (panel) {
    footer.innerHTML = "<span>" + t("panel") + " · r" + shell.revision() + "</span>" +
      btn("drawer", "☰", "", "", t("sidebar")) +
      btn("panel-lang", lang === "en" ? "中文" : "English") +
      btn("panel-theme", t(theme === "dark" ? "light" : "dark"))
  } else if (platform === "desktop") {
    footer.innerHTML = "<span>TOA Viewer " + VIEWER_VERSION + "</span>" +
      btn("connect-agent", connection ? "Agent: " + connection.port : t("connectAgent"), "", connection ? "connected" : "")
  }
}
async function bridge(action = "status") {
  const { manageAgent } = await import("./bridge-ui.js")
  connection = await shell.bridge(action)
  status()
  manageAgent(connection, popup, bridge, error)
  changed()
}
function sidebarShown() {
  return narrow.matches ? body.classList.contains("drawer") : !body.classList.contains("sidebar-hidden")
}
function setSidebar(show) {
  body.classList.toggle(narrow.matches ? "drawer" : "sidebar-hidden", narrow.matches ? show : !show)
}
function syncMenu() {
  plan = menuPlan({ s, by, platform, mac, embed, loaded, graph, theme, sidebar: sidebarShown() })
  pageMenu?.(plan)
  shell.updateMenu?.(plan, document.title).catch(error)
  changed()
}
let checking
async function updates() {
  popup('<div class="updates" aria-live="polite"></div>')
  const panel = $("dialog .updates")
  panel.innerHTML = updateContent(VIEWER_VERSION, { status: "updateChecking" })
  checking ??= checkUpdates(VIEWER_VERSION).finally(() => { checking = null })
  const result = await checking
  if (dialog.open && panel.isConnected) panel.innerHTML = updateContent(VIEWER_VERSION, result)
}
function about() {
  popup(
    '<div class="about"><div class="mark" role="img" aria-label="TOA"></div>' +
      "<h2>TOA Viewer " + VIEWER_VERSION + "</h2><p>" +
      t("standard") +
      "</p><p>" +
      t("shell") +
      " · " +
      t(platform) +
      "</p>" +
      '<a href="' + homepage + '" target="_blank" rel="noopener noreferrer">true-openaccess.github.io/toa</a>' +
      '<a href="' + repository + '" target="_blank" rel="noopener noreferrer">GitHub ↗</a>' +
      inclusionCard(lang) + "</div>",
  )
}
function command(id) {
  const entry = entries(plan).find((x) => x.id === id)
  if (!entry?.enabled || entry.kind !== "item") return
  const [action, value] = id.split(":")
  const keepAbout = (action === "theme" || action === "language") && $("dialog .about")
  if (dialog.open && !keepAbout) dialog.close()
  switch (action) {
    case "connect-agent":
      return bridge().catch(error)
    case "appAbout":
    case "about":
      return about()
    case "updates":
      return updates().catch(error)
    case "warnings":
      return popup(
        "<h3>" + t("warnings") + "</h3><pre>" + esc(warnings.join("\n") || t("noWarnings")) + "</pre>",
      )
    case "shortcuts":
      return popup(
        "<h3>" +
          t("shortcuts") +
          '</h3><div class="shortcut-list">' +
          (pageMenu ? "<span>" + t("menuFocus") + "</span><kbd>Alt / F10</kbd>" : "") +
          entries(plan)
            .filter((x) => x.shortcut)
            .map((x) => "<span>" + esc(x.text) + "</span><kbd>" + esc(keyLabel(x.shortcut, mac)) + "</kbd>")
            .join("") +
          "</div>",
      )
    case "search":
      setSidebar(true)
      syncMenu()
      $("#search").focus()
      $("#search").select()
      return
    case "sidebar":
      return perform("drawer").catch(error)
    case "mode":
    case "sort":
    case "theme":
    case "language":
      applyOption(action, value)
      return
    case "fold":
    case "only":
    case "showDuplicates":
      applyOption(action, !s[action])
      return
    case "openRnl":
    case "openLay":
      return perform(platform === "web" ? "online" : "open").catch(error)
    case "saveRnl":
    case "saveLay":
      return perform("export").catch(error)
    default:
      perform(action, value).catch(error)
  }
}
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !typeFilter.hidden) {
    closeFilter()
    $('#scope [data-do="filter"]')?.focus()
    return
  }
  if (dialog.open || nativeKeys) return
  const id = shortcut(plan, e, mac)
  if (id) {
    e.preventDefault()
    command(id)
  }
})
function popup(html) {
  $("dialog section").innerHTML = html
  if (!dialog.open) dialog.showModal()
}
function error(e) {
  popup("<pre>" + esc(e.message || e) + "</pre>")
}
function options(values, current) {
  return values
    .map((k) => '<option value="' + k + '" ' + (current === k ? "selected" : "") + ">" + t(k) + "</option>")
    .join("")
}
let disposeSymbol
function render() {
  if (dialog.open && $("dialog .about") && document.documentElement.lang !== lang) about()
  applyPreferences(document, { lang, theme })
  status()
  $("#splitter").title = t("resizeSidebar")
  $("#splitter").setAttribute("aria-label", t("resizeSidebar"))
  const n = by.get(s.focus)
  document.title = n?.title ? n.title + " — TOA Viewer" : "TOA Viewer"
  syncMenu()
  $("#trail").innerHTML =
    btn("drawer", "☰", "", "mobile", t("sidebar")) +
    btn("back", "←", "", "", t("back")) +
    btn("forward", "→", "", "", t("forward")) +
    '<span class="crumb">' +
    (n ? esc(n.kind) + "　/　" + esc(n.title) : "") +
    "</span>"
  $('#trail [data-do="back"]').disabled = s.cursor <= 0
  $('#trail [data-do="forward"]').disabled = s.cursor + 1 >= s.history.length
  const tabs = Object.keys(lenses)
    .map((k) =>
      btn(
        "lens",
        t(k) + (k === "catalog" && [...by.values()].some((n) => n.work) ? '<b class="dot">•</b>' : ""),
        k,
        s.lens === k ? "active" : "",
      ),
    )
    .join("")
  const modes = Object.entries(lenses)
    .map(
      ([k, vs]) =>
        '<optgroup label="' +
        t(k) +
        '">' +
        vs
          .map(
            (v) =>
              '<option value="' +
              v +
              '" ' +
              (v === s.mode ? "selected" : "") +
              ">" +
              t(k) +
              " · " +
              t(v) +
              "</option>",
          )
          .join("") +
        "</optgroup>",
    )
    .join("")
  $("#toolbar").innerHTML =
    '<div class="segments">' +
    tabs +
    '</div><select id="mode" aria-label="' +
    t(s.lens) +
    '">' +
    (narrow.matches ? modes : options(lenses[s.lens], s.mode)) +
    "</select>" +
    btn("options", "⋯", "", "", t("options")) +
    btn("drawer", "×", "", "mobile")
  $("#search").placeholder = t("search") + " · " + by.size
  $("#search").value = s.query
  $("#find button").title = t("locate")
  nav()
  disposeSymbol?.()
  $("#inspector").innerHTML = details(by, n, platform, graph)
  const symbol = $("#inspector .symbol-card")
  disposeSymbol = symbol && mountSymbol(symbol, n, shell.request)
}
function closeFilter() {
  typeFilter.hidden = true
  $('#scope [data-do="filter"]')?.setAttribute("aria-expanded", "false")
}

function toggleFilter(button) {
  if (!typeFilter.hidden) return closeFilter()
  const rows = [...typeCounts(by)].map(([kind, count]) =>
    '<label><input type="checkbox" value="' + esc(kind) + '"' +
    (s.hiddenTypes.has(kind) ? "" : " checked") + '><code class="type-tag t-' +
    esc(kind) + '">' + esc(kind) + '</code><span>' +
    esc(types.includes(kind) ? t(kind) : kind) + "</span><small>" + count + "</small></label>",
  )
  typeFilter.setAttribute("aria-label", t("typeFilter"))
  typeFilter.innerHTML =
    "<div>" + btn("filter-all", t("selectAll")) + btn("filter-none", t("selectNone")) + "</div>" +
    rows.join("")
  typeFilter.hidden = false
  button.setAttribute("aria-expanded", "true")
}

function applyFilter() {
  s.hiddenTypes = new Set([...typeFilter.querySelectorAll("input:not(:checked)")].map((el) => el.value))
  nav()
}

document.addEventListener("pointerdown", (e) => {
  if (!typeFilter.hidden && !e.target.closest('#type-filter, [data-do="filter"]')) closeFilter()
})

function nav() {
  changed()
  tree = renderTree(by, s)
  const scope =
    s.lens === "hierarchy" && !s.query
      ? '<div class="segments">' +
        ["sub", "all", "links"]
          .map((k, i) => btn("scope", ["▎", "", "┆"][i] + t(k), k, s.scope === k ? "active" : ""))
          .join("") +
        "</div>"
      : ""
  const root = ["impact", "pinned"].includes(s.mode) && !s.query ? by.get(s.root) : null
  $("#scope").innerHTML =
    scope +
    "<small>" +
    (root && tree.count
      ? btn("select", "⌖ " + esc(root.title), root.id, "pin", t("pinnedRoot"))
      : tree.count + " " + (scope ? t("top") : "")) +
    "</small>" +
    btn("collapse", "⊟", "", "", t("collapse")) +
    (scope ? btn("filter", filterIcon, "", s.hiddenTypes.size ? "active" : "", t("typeFilter")) : "")
  if (scope) {
    const button = $('#scope [data-do="filter"]')
    button.setAttribute("aria-label", button.title)
    button.setAttribute("aria-controls", "type-filter")
    button.setAttribute("aria-expanded", String(!typeFilter.hidden))
  } else closeFilter()
  $("#detached").innerHTML =
    s.focus && !tree.visible.has(s.focus)
      ? btn("locate", t("out") + " · " + esc(by.get(s.focus).title) + " ⌖")
      : ""
  $("#tree").innerHTML = tree.html || (scope && s.hiddenTypes.size ? "" : "<p>" + t("empty") + "</p>")
}
function locate(id) {
  if (s.lens === "hierarchy") s.hiddenTypes.delete(by.get(id)?.kind)
  s.only = false
  s.query = ""
  s.occurrence = null
  render()
  const home = tree.homes.get(id)
  if (home) {
    let k = home.key
    const prefix = k.split(":").slice(0, 3).join(":") + ":"
    for (const band of ["lay", "lib", "ifc", "ckt", "tpl", "tbn", "evd", "doc", "adp", ""])
      s.toggles.set(prefix + band, true)
    const parent = new Map([...tree.homes.values()].map((h) => [h.key, h.parent]))
    while (k) {
      for (const suffix of ["", ":links", ":sub"]) s.toggles.set(k + suffix, true)
      k = parent.get(k)
    }
    s.collapsed = false
    nav()
  }
  let row = [...document.querySelectorAll(".row")].find((r) => r.dataset.key === tree.homes.get(id)?.key)
  if (!row) row = [...document.querySelectorAll(".row.selected")].find((r) => r.dataset.id === id)
  if (!row) {
    switchView(s, "flat")
    s.fold = false
    render()
    row = $(".row.selected")
  }
  setSidebar(true)
  syncMenu()
  row?.scrollIntoView({ block: "center" })
}
function menu() {
  const sorts = sortKeys(platform, embed, by)
  popup(
    "<h3>" +
      t("options") +
      "</h3><label>" +
      t("sort") +
      ' <select id="sort">' +
      options(sorts, s.sort) +
      "</select></label>" +
      ["fold", "only", "showDuplicates"]
        .map(
          (k) =>
            '<label><input type="checkbox" id="' +
            k +
            '" ' +
            (s[k] ? "checked" : "") +
            ">" +
            t(k) +
            "</label>",
        )
        .join("") +
      btn("collapse", t("collapse")) +
      (panel || embed ? btn("about", t("about")) : "") +
      "<pre>" +
      esc(warnings.join("\n")) +
      "</pre>",
  )
}
async function reload(action = "snapshot", files, remote = false) {
  const current = ++epoch
  body.setAttribute("aria-busy", "true")
  try {
    const snap = await shell.request(action === "load_path" ? { action, path: files } : { action, files })
    if (!snap || current !== epoch) return
    by = index(snap)
    closeFilter()
    s.hiddenTypes.clear()
    // The first render does not wait for an optional repository history scan.
    if (platform === "desktop" && action === "snapshot" && snap.loaded) {
      const library = by
      shell.request({ action: "git_times" }).then((times) => {
        if (by !== library || !Object.keys(times).length) return
        for (const [id, stamp] of Object.entries(times)) if (by.has(id)) by.get(id).git = stamp
        render()
      }).catch(() => {})
    }
    warnings = snap.warnings
    loaded = panel ? !!shell.revision() : platform !== "desktop" || !!snap.loaded
    if (panel) {
      const current = prefs.resolve(shell.preferences())
      theme = current.theme
      language(current.lang)
    }
    if ((action === "reload" || panel) && by.has(s.focus)) {
      s.cursor = s.history.slice(0, s.cursor + 1).filter((id) => by.has(id)).length - 1
      s.history = s.history.filter((id) => by.has(id))
      s.recent = s.recent.filter((id) => by.has(id))
      s.frozen = s.frozen.filter((id) => by.has(id))
      if (!by.has(s.root)) s.root = s.focus
      if (!sortKeys(platform, embed, by).includes(s.sort)) s.sort = "name"
      render()
      return
    }
    s = initial()
    graph = false
    const nodes = [...by.values()]
    const first =
      nodes.find(
        (n) =>
          n.kind === "ckt" &&
          !n.absent &&
          !n.next.length &&
          !n.parents.some((id) => by.get(id).kind === "ckt"),
      ) ||
      nodes.find((n) => !n.next.length) ||
      nodes[0]
    if (first) select(s, first.id)
    render()
  } catch (e) {
    render()
    if (remote) throw e
    error(e)
  } finally {
    if (epoch === current) body.removeAttribute("aria-busy")
  }
}
document.addEventListener("change", (e) => {
  if (typeFilter.contains(e.target)) return applyFilter()
  const { id, value, checked, type } = e.target
  applyOption(id, type === "checkbox" ? checked : value)
})
function choose(key, value) {
  prefs.save(key, value)
  if (key === "lang") language(value)
  else {
    theme = value
    if (platform === "desktop") shell.startupTheme(theme).catch(() => {})
  }
  if (panel) shell.clearOverride(key)
}
function applyOption(id, value) {
  if (id === "language") choose("lang", value)
  else if (id === "mode") switchView(s, value)
  else if (id === "theme") choose("theme", value)
  else if (id === "sort") {
    s.sort = value
    s.frozen = s.recent.slice()
  } else if (id === "showDuplicates") {
    s.showDuplicates = value
    s.occurrence = null
  } else if (id === "fold" || id === "only") s[id] = value
  else return
  render()
}
$("#search").oninput = (e) => {
  s.query = e.target.value
  nav()
}
document.addEventListener("click", (e) => {
  const link = e.target.closest(".about a, .updates a")
  if (link && platform === "desktop") {
    e.preventDefault()
    shell.request({ action: "link", url: link.getAttribute("href") }).catch(error)
    return
  }
  const b = e.target.closest("[data-do]")
  if (!b) return
  if (dialog.open) dialog.close()
  perform(b.dataset.do, b.dataset.value, b).catch(error)
})
async function perform(a, v = "", b) {
  if (a === "drawer") {
    setSidebar(!sidebarShown())
    syncMenu()
    return
  }
  if (a === "connect-agent") return bridge()
  if (a === "panel-lang") return applyOption("language", lang === "en" ? "zh" : "en")
  if (a === "panel-theme") return applyOption("theme", theme === "dark" ? "light" : "dark")
  if (a === "filter") return toggleFilter(b)
  if (a === "filter-all" || a === "filter-none") {
    for (const input of typeFilter.querySelectorAll("input")) input.checked = a === "filter-all"
    return applyFilter()
  }
  if (a === "options") return menu()
  if (a === "about") return about()
  if (a === "folder" && pick) return pick()
  if (["folder", "list", "example", "reload"].includes(a)) return reload(a)
  if (a === "select" || a === "jump") {
    select(s, v, b.closest(".row")?.dataset.key)
    if (a === "jump") return locate(v)
    body.classList.remove("drawer")
    $("#inspector").scrollTop = 0
  } else if (a === "locate") return s.focus && locate(s.focus)
  else if (a === "graph") graph = !graph
  else if (a === "toggle") {
    toggle(s, v, b.classList.contains("default"))
    return nav()
  } else if (a === "collapse") {
    s.toggles.clear()
    s.collapsed = true
  } else if (a === "lens") switchView(s, s.last[v] || lenses[v][0])
  else if (a === "mode") {
    if (!s.focus) return
    switchView(s, v)
    s.scope = "all"
    if (narrow.matches) body.classList.add("drawer")
  } else if (a === "scope") s.scope = v
  else if (a === "back" || a === "forward") {
    const i = s.cursor + (a === "back" ? -1 : 1)
    if (s.history[i]) {
      s.cursor = i
      select(s, s.history[i], null, false)
    }
  } else {
    // A source handoff and its download fallback target the same circuit.
    // Keep the extracted circuit selected and its own file actions unchanged.
    const focus = s.focus
    const source = a === "source-rnl" || a === "source-download"
    if (source) a = a === "source-download" ? "export" : platform === "web" ? "online" : "open"
    const openLayout = a === "open" && !source && by.get(focus)?.kind === "lay"
    const mode = openLayout ? "config" : source ? "rnl" : $("#format")?.value || "rnl"
    const query = { action: a, id: source ? v : focus, file: source ? "" : v, mode, entry: $("#entry")?.value }
    if (a === "online" && platform === "web") {
      if (mode === "rnl") {
        try {
          await shell.openRnl(() => shell.request({ ...query, action: "inlineRnl" }))
        } catch (e) {
          if (s.focus === focus)
            popup(
              "<h3>RNL Format 3</h3><p>" +
                esc(t(e.message || "rnlRejected")) +
                "</p>" +
                btn(source ? "source-download" : "export", t("downloadRnl"), query.id),
            )
        }
      } else {
        const r = await shell.request({ ...query, action: "export", mode: "embed" })
        popup(
          "<h3>Laylark Viewer</h3><p>" +
            t("sendLayout") +
            "</p>" +
            btn("export", t("download")) +
            ' <a target="_blank" rel="noopener noreferrer" href="' +
            shell.layoutViewer +
            '">Laylark Viewer ↗</a><p role="status">' +
            t("loading") +
            "</p>",
        )
        shell.mountLayout(dialog, r.data, t)
      }
      return
    }
    if (a === "export") {
      if (platform === "desktop") return shell.request(query)
      return saveExport(query, shell.request)
    }
    const r = await shell.request(query)
    if (a === "file")
      popup(
        "<h3>" +
          esc(v) +
          "</h3>" +
          (platform === "desktop" ? btn("open_file", t("openFile"), v) : "") +
          "<pre>" +
          esc(r.text ?? r.message ?? t("binary")) +
          "</pre>" +
          (r.truncated ? t("truncated") : ""),
      )
    const feedback = launchFeedback(a, r)
    if (feedback) popup(feedback)
    return
  }
  render()
}
narrow.addEventListener("change", () => {
  body.classList.remove("drawer")
  render()
})
const agentModule = platform === "desktop" || panel ? import("./agent.js") : null
pick = await shell.init?.(reload, command)
syncMenu()
$("#startup-status").textContent = t("loadingLibrary")
await reload()

if (agentModule) {
  const { createAgent } = await agentModule
  agent = createAgent({
    platform, version: VIEWER_VERSION, health, render, locate, setSidebar, sidebar: sidebarShown,
    get s() { return s },
    get by() { return by },
    get theme() { return theme },
    set theme(value) { choose("theme", value) },
    get lang() { return lang },
    set lang(value) { choose("lang", value) },
    get graph() { return graph },
    set graph(value) { graph = value },
    revision: () => shell.revision?.() ?? epoch,
    read: (id, file) => shell.request({ action: "file", id, file }),
    reload: () => reload("reload", undefined, true),
    open: (path) => reload("load_path", path, true),
    request: shell.request,
    dismiss: () => { if (dialog.open) dialog.close() },
  })
  Object.defineProperty(window, "toaViewer", { value: agent.api })
  if (panel) {
    shell.listen(agent.api, () => reload("snapshot", undefined, true))
  } else {
    report = await shell.listen(agent.api, health)
    try {
      connection = await shell.bridge("attach")
    } catch (e) {
      error(e)
    }
    status()
  }
  ready = true
  new MutationObserver(changed).observe(body, { attributes: true, attributeFilter: ["aria-busy"] })
  changed()
}
