import { layoutActions } from "./model.js"
import { esc, t, button as btn } from "./lang.js"
function card(title, body, cls = "") {
  return body ? '<article class="' + cls + '"><h3>' + esc(title) + "</h3>" + body + "</article>" : ""
}
function chip(by, id) {
  const n = by.get(id)
  return n
    ? btn(
        "select",
        '<code class="type-tag t-' + esc(n.kind) + '">' + esc(n.kind) + "</code> " + esc(n.title),
        id,
        "chip",
        id,
      )
    : esc(id)
}
function links(by, ids) {
  return ids.map((id) => chip(by, id)).join(" ")
}
export function sourceSchematics(by, n) {
  const ifc = n.definition?.ifc
  if (n.kind !== "ckt" || n.definition?.form !== "extracted" || !ifc) return []
  const candidates = new Set()
  function add(id) {
    const source = by.get(id)
    if (source?.kind === "ckt" && !source.absent &&
        source.definition?.ifc === ifc && source.definition.form !== "extracted")
      candidates.add(id)
  }
  for (const id of n.references) add(id)
  if (!candidates.size) {
    for (const id of n.references) {
      const layout = by.get(id)
      if (layout?.kind !== "lay" || layout.absent) continue
      for (const group of [layout.definition?.cells, layout.definition?.tops])
        for (const member of Object.values(group || {})) add(member?.ckt)
    }
  }
  return [...candidates].sort()
}

function extractedNotice(by, n, platform) {
  if (n.kind !== "ckt" || n.definition?.form !== "extracted") return ""
  const ids = sourceSchematics(by, n)
  const launch = ids.length === 1 && platform !== "panel"
    ? btn("source-rnl", t("sourceSchematic"), ids[0])
    : ""
  return (
    '<div class="extracted"><span>' + t("extractedNote") + "</span>" +
    launch + (ids.length > 1 ? t("sourceCandidates") : "") + links(by, ids) + "</div>"
  )
}
function fields(by, value, level = 0) {
  if (value == null) return "—"
  if (typeof value !== "object") return chip(by, value)
  if (level >= 4) return "<pre>" + esc(JSON.stringify(value, null, 2)) + "</pre>"
  if (Array.isArray(value) && value.every((x) => typeof x !== "object"))
    return value.map((x) => chip(by, x)).join(", ")
  const rows = Object.entries(value)
  return rows.length
    ? "<dl>" +
        rows
          .map(([k, v]) => "<dt>" + chip(by, k) + "</dt><dd>" + fields(by, v, level + 1) + "</dd>")
          .join("") +
        "</dl>"
    : "—"
}
function badge(key, value) {
  return '<span class="badge ' + value + '">' + t(key) + " · " + t(value) + "</span>"
}
export function details(by, n, platform, graph) {
  if (!n) return "<h2>" + t("empty") + "</h2>"
  const native = platform === "desktop"
  const actions =
    btn("mode", t("here"), "pinned") +
    btn("mode", t("influence"), "impact") +
    btn("graph", t("graph"), "", graph ? "active" : "")
  const title =
    '<div class="headline"><h2><code class="type-tag t-' +
    esc(n.kind) +
    '">' +
    esc(n.kind) +
    "</code> " +
    esc(n.title) +
    "</h2><div>" +
    actions +
    '</div></div><div class="hash">' +
    esc(n.id) +
    "</div>"
  const metadata = card(
    t("catalogInfo"),
    [
      n.meta.group,
      n.meta.latest ? t("latest") : "",
      n.meta.removed ? t("removed") : "",
      ...(n.meta.sources || []),
    ]
      .filter(Boolean)
      .map(esc)
      .join(" · "),
  )
  if (n.absent) return title + "<p>" + t(n.status) + "</p>" + metadata + card(t("up"), links(by, n.parents))
  const checks = Object.entries(n.checks)
    .map(([k, v]) => badge(k, v))
    .join("")
  const diagram = graph
    ? card(
        t("graph"),
        '<div class="graph"><div>' +
          links(by, n.parents) +
          "</div> → <b>" +
          esc(n.title) +
          "</b> → <div>" +
          links(by, n.dependencies) +
          '</div></div><p class="purple">┆ ' +
          t("refs") +
          " " +
          links(by, [...n.references, ...n.incoming]) +
          "</p>",
        "wide",
      )
    : ""
  const diag = n.diagnostics
    .map(
      (d) =>
        '<p class="' +
        d.level +
        '"><b>' +
        esc(d.code) +
        "</b> §" +
        esc(d.section) +
        " " +
        esc(d.path) +
        "<br>" +
        esc(d.message) +
        "</p>",
    )
    .join("")
  const skipped = (n.unchecked || [])
    .map(([key, reason]) => "<p>" + t("unchecked") + " · " + esc(key) + " " + esc(reason) + "</p>")
    .join("")
  const ext = n.external
    .map(
      (e) =>
        "<tr><td>" +
        esc(e.file) +
        "<br>" +
        esc(e.matches.join(", ")) +
        "</td><td>" +
        esc(e.sha256 || t("unpinned")) +
        "</td><td>" +
        t(e.status) +
        (e.tier ? " · " + t("tier") + " " + e.tier : "") +
        " " +
        esc(e.message) +
        "</td></tr>",
    )
    .join("")
  const files = Object.entries(n.files)
    .map(
      ([path, size]) =>
        '<div class="member">' +
        btn("file", esc(path) + " <small>" + size + " B</small>", path, "file") +
        (native ? btn("open_file", "↗", path, "external", t("openFile")) : "") +
        "</div>",
    )
    .join("")
  const rnl = ["ckt", "tbn", "tpl"].includes(n.kind)
  const name = rnl ? "RNL Format 3" : "Laylark 0.1"
  const entries = Object.keys(n.definition?.entries || {})
  const entry =
    entries.length > 1
      ? '<select id="entry">' + entries.map((k) => "<option>" + esc(k) + "</option>").join("") + "</select>"
      : ""
  const layout = layoutActions(n, platform)
  const format = rnl
    ? ""
    : '<select id="format">' +
      (native ? "<option>mixed</option>" : "") +
      "<option>web</option><option>embed</option></select>"
  const download =
    (rnl && platform !== "panel") || layout.save
      ? entry +
        format +
        btn(
          "export",
          t("download") + " · " + name,
          "",
          "primary",
          rnl && platform !== "desktop" ? t("save") : "",
        )
      : ""
  const open =
    (rnl && platform !== "panel") || layout.open
      ? btn(
          native ? "open" : "online",
          t(native ? "launch" : "online") + " " + (rnl ? "RNL Viewer" : "Laylark"),
          "",
          "",
          !native && !rnl ? t("sendLayout") : "",
        )
      : ""
  const times = ["mtime", "git"]
    .filter((k) => n[k] != null)
    .map((k) => t(k) + " " + new Date(n[k] * 1000).toLocaleString())
    .join(" · ")
  const roles = n.roles.map((r) => "<div>" + esc(r.pointer) + " " + chip(by, r.target) + "</div>").join("")
  return (
    title +
    '<div class="checks">' +
    checks +
    "</div><p>" +
    esc(n.manifest?.description) +
    "</p>" +
    extractedNotice(by, n, platform) +
    '<div class="actions">' +
    download +
    open +
    (layout.noEntry ? "<small>" + t("noEntry") + "</small>" : "") +
    (platform === "desktop" ? btn("reveal", t("reveal")) : "") +
    "</div><small>" +
    esc(times) +
    '</small><div class="cards">' +
    (n.kind === "ifc" ? '<article class="wide symbol-card"></article>' : "") +
    diagram +
    card(
      t(n.kind) + " · " + (n.definition ? n.kind : "toa") + ".yaml",
      fields(by, n.definition || n.manifest),
      "wide",
    ) +
    card(t("diagnostics"), diag + skipped || t("none")) +
    card(t("external"), ext ? "<table>" + ext + "</table>" : t("none")) +
    card("dependencies.toa", links(by, n.dependencies)) +
    card(t("up"), links(by, n.parents)) +
    card("references.toa", links(by, n.references)) +
    card("references.file", n.reference_files.map(esc).join(", ")) +
    card(t("incoming"), links(by, n.incoming)) +
    card(t("history"), links(by, [...new Set([n.base, ...n.history].filter(Boolean))])) +
    card(t("next"), links(by, n.next)) +
    metadata +
    card(t("roles"), roles) +
    card(t("files"), files) +
    (n.definition ? card("toa.yaml", fields(by, n.manifest), "wide") : "") +
    "</div>"
  )
}
