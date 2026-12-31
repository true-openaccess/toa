import { layoutActions, lenses } from "./model.js"
import { lang, t } from "./lang.js"

export function sortKeys(platform, embed, by) {
  const keys = ["name", "reuse", "state", "generation", "recent"]
  if (platform !== "web" && !embed) {
    for (const key of ["mtime", "git"]) if ([...by.values()].some((n) => n[key] != null)) keys.push(key)
  }
  return keys
}

const sep = { kind: "separator" }
function group(id, text, items, enabled = true) {
  return { kind: "submenu", id, text, enabled, items: items.filter(Boolean) }
}
function item(id, text, enabled = true, shortcut, checked) {
  const person = ["folder", "list", "exit", "quit", "connect-agent"].includes(id)
  return { kind: "item", id, text, enabled, shortcut, checked, ...(person ? { agent: "person" } : {}) }
}
function radio(action, values, current, label = t, enabled = () => true) {
  return values.map((value) => ({
    ...item(action + ":" + value, label(value), enabled(value), undefined, current === value),
    radio: true,
  }))
}

// One command id is used by menu clicks, native menu events and keyboard dispatch.
export function menuPlan({ platform, embed, mac, s, by, graph, theme, sidebar, loaded }) {
  if (embed || platform === "panel") return []
  const desktop = platform === "desktop",
    web = platform === "web"
  const n = by.get(s.focus),
    present = !!n && !n.absent
  const rnl = present && ["ckt", "tbn", "tpl"].includes(n.kind),
    lay = layoutActions(n, platform)
  const plan = [
    group("file", t("fileMenu"), [
      item("folder", t("openFolderMenu"), true, "Ctrl+O"),
      desktop && item("list", t("openList"), true, "Ctrl+Shift+O"),
      web && item("example", t("openExample")),
      desktop && item("reload", t("reload"), !!loaded, "F5"),
      desktop && item("reveal", t("showDirectory"), present),
      sep,
      item("openRnl", t(web ? "onlineRnl" : "openRnl"), rnl),
      item("saveRnl", t("saveRnl"), rnl),
      item("openLay", t(web ? "onlineLay" : "openLay"), lay.open),
      item("saveLay", t("saveLay"), lay.save),
      desktop && sep,
      desktop && item("connect-agent", t("connectAgent")),
      desktop && item("exit", t("exit")),
    ]),
    group("view", t("viewMenu"), [
      item("back", t("back"), s.cursor > 0, "Alt+Left"),
      item("forward", t("forward"), s.cursor + 1 < s.history.length, "Alt+Right"),
      item("search", t("searchObjects"), true, "Ctrl+F"),
      item("locate", t("locateObject"), !!n, "Ctrl+L"),
      item("collapse", t("collapse"), by.size > 0),
      item("sidebar", t("sidebar"), true, "Ctrl+B", sidebar),
      sep,
      group(
        "navigation",
        t("navigation"),
        Object.entries(lenses).flatMap(([lens, modes], i) => [
          i > 0 && sep,
          ...radio(
            "mode",
            modes,
            s.mode,
            (k) => t(lens) + " · " + t(k),
            (k) => !!n || !["pinned", "impact"].includes(k),
          ),
        ]),
      ),
      group(
        "treeScope",
        t("treeScope"),
        radio("scope", ["sub", "all", "links"], s.scope, (k) => t(k === "all" ? k : k + "Only")),
        s.lens === "hierarchy",
      ),
      ...["showDuplicates", "fold", "only"].map((k) => item(k, t(k), true, undefined, s[k])),
      item("graph", t("localGraph"), present, undefined, graph),
      group("sort", t("menuSort"), radio("sort", sortKeys(platform, embed, by), s.sort)),
      sep,
      group("theme", t("theme"), radio("theme", ["system", "light", "dark"], theme)),
      group(
        "language",
        t("menuLanguage"),
        radio("language", ["en", "zh"], lang, (k) => (k === "en" ? "English" : "中文")),
      ),
    ]),
    group("help", t("helpMenu"), [
      item("warnings", t("warnings")),
      item("shortcuts", t("shortcuts")),
      item("updates", t("updates")),
      sep,
      item("about", t("about")),
    ]),
  ]
  if (desktop && mac)
    plan.unshift(
      group("app", "TOA Viewer", [
        item("appAbout", t("about")),
        sep,
        item("quit", t("quit"), true, "Ctrl+Q"),
      ]),
    )
  return plan
}

export function entries(plan) {
  return plan.flatMap((entry) =>
    entry.items ? [entry, ...entries(entry.items)] : entry.kind === "item" ? [entry] : [],
  )
}

export function keyLabel(key, mac) {
  return mac ? key.replace("Ctrl+", "⌘").replace("Alt+", "⌥").replace("Shift+", "⇧") : key
}

export function shortcut(plan, event, mac = false) {
  if (event.defaultPrevented || event.isComposing || event.repeat || event.getModifierState?.("AltGraph"))
    return
  if (!event.ctrlKey && !event.metaKey && !event.altKey && event.key !== "F5") return
  const target = event.target
  const editing = target?.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target?.tagName)
  if (editing && (event.altKey || (!event.ctrlKey && !event.metaKey))) return
  if (mac ? event.ctrlKey : event.metaKey) return
  const key = event.key.length === 1 ? event.key.toUpperCase() : event.key.replace(/^Arrow/, "")
  const combo =
    (event.ctrlKey || event.metaKey ? "Ctrl+" : "") +
    (event.altKey ? "Alt+" : "") +
    (event.shiftKey ? "Shift+" : "") +
    key
  return entries(plan).find((x) => x.enabled && x.shortcut === combo)?.id
}
