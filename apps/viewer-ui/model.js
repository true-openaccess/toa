// Keep the selected object, occurrence and pinned view root independent.
export const lenses = {
  hierarchy: ["design", "release", "entries", "pinned", "impact"],
  interfaces: ["family", "group", "source"],
  catalog: ["type", "work", "flat"],
}
export const types = ["lib", "ifc", "ckt", "lay", "tbn", "tpl", "evd", "adp", "doc"]
export function typeCounts(by) {
  const counts = new Map()
  for (const n of by.values()) {
    if (!n.absent) counts.set(n.kind, (counts.get(n.kind) || 0) + 1)
  }
  const custom = [...counts.keys()].filter((kind) => !types.includes(kind)).sort()
  return new Map([...types, ...custom].filter((kind) => counts.has(kind)).map((kind) => [kind, counts.get(kind)]))
}

export function initial() {
  return {
    mode: "design",
    lens: "hierarchy",
    last: {},
    scope: "all",
    sort: "name",
    fold: true,
    only: false,
    showDuplicates: false,
    hiddenTypes: new Set(),
    query: "",
    focus: null,
    occurrence: null,
    root: null,
    recent: [],
    frozen: [],
    history: [],
    cursor: -1,
    toggles: new Map(),
    collapsed: false,
  }
}
export function select(s, id, path = null, record = true) {
  s.focus = id
  s.occurrence = path
  if (record && id !== s.history[s.cursor]) {
    s.history.splice(++s.cursor, Infinity, id)
  }
  s.recent = [id, ...s.recent.filter((x) => x !== id)]
}
export function switchView(s, mode) {
  s.mode = mode
  s.lens = Object.keys(lenses).find((k) => lenses[k].includes(mode))
  s.last[s.lens] = mode
  if (["impact", "pinned"].includes(mode)) s.root = s.focus
  s.frozen = s.recent.slice()
  s.collapsed = false
  s.query = ""
}
export function index(snapshot) {
  const by = new Map()
  function ensure(id) {
    if (!by.has(id)) {
      const meta = snapshot.catalog[id] || {}
      by.set(id, {
        id,
        kind: id.split("_")[0],
        meta,
        title: meta.label || id,
        absent: true,
        dependencies: [],
        references: [],
        roles: [],
        external: [],
        history: [],
        parents: [],
        incoming: [],
        next: [],
        children: [],
        related: [],
      })
    }
    return by.get(id)
  }
  for (const o of snapshot.objects) {
    const n = ensure(o.id)
    Object.assign(n, o, { absent: false, title: n.meta.label || o.manifest?.title || o.id })
  }
  for (const id of Object.keys(snapshot.catalog)) ensure(id)
  for (const n of by.values()) {
    for (const id of n.dependencies) {
      const d = ensure(id)
      d.parents.push(n.id)
      d.required = true
    }
    for (const id of n.references) ensure(id).incoming.push(n.id)
    if (n.base) ensure(n.base).next.push(n.id)
    for (const id of n.history) ensure(id)
  }
  for (const n of by.values()) {
    const child = new Set()
    for (const { pointer, target } of n.roles) {
      if (
        n.dependencies.includes(target) &&
        ((/^\/uses\//.test(pointer) && ["lay", "ckt"].includes(n.kind)) ||
          (n.kind === "lib" && pointer.startsWith("/members/")))
      )
        child.add(target)
    }
    if (n.kind === "tpl") for (const id of n.incoming) if (by.get(id).kind === "evd") child.add(id)
    if (["tpl", "evd"].includes(n.kind))
      for (const id of n.dependencies) if (by.get(id).kind === "tbn") child.add(id)
    n.children = [...child]
    n.related = [
      ...new Set(
        [...n.parents, ...n.dependencies, ...n.references, ...n.incoming, ...n.next, n.base].filter(Boolean),
      ),
    ]
    const missing = n.required && !n.meta.sources?.some((s) => s.includes("://"))
    n.issue = n.absent
      ? !!missing
      : n.diagnostics.some((d) => d.level === "error") ||
        n.external.some((f) => f.unpinned || f.status === "failed")
    n.work = n.issue || n.draft
    n.status = n.absent
      ? n.meta.removed
        ? "removed"
        : missing
          ? "missing"
          : "unloaded"
      : n.issue
        ? "attention"
        : n.draft
          ? "draft"
          : "loaded"
    n.generation = n.history.length + 1
  }
  return by
}
export function ordered(by, s) {
  const recent = new Map(s.frozen.map((id, i) => [id, -i]))
  const rank = (n) =>
    ({
      reuse: n.parents.length,
      state: Number(!!n.work),
      generation: n.generation,
      recent: recent.get(n.id) ?? -Infinity,
      mtime: n.mtime,
      git: n.git,
    })[s.sort] ?? -Infinity
  return [...by.values()].sort(
    (a, b) => rank(b) - rank(a) || a.title.localeCompare(b.title) || a.id.localeCompare(b.id),
  )
}

// Assign a single expandable occurrence even in cycles. Roles take
// precedence over back-links, independent of the current expansion state.
export function forest(roots, edges) {
  const home = new Map(roots.map((id) => [id, null]))
  for (const id of home.keys()) for (const next of edges(id)) if (!home.has(next)) home.set(next, id)
  return home
}
export function lineage(by, n) {
  const out = [],
    seen = new Set([n.id])
  for (let p = n.base; p && !seen.has(p); p = by.get(p)?.base) {
    seen.add(p)
    out.push(p)
  }
  return [...new Set([...out, ...n.history])]
}
export function toggle(s, key, fallback) {
  s.toggles.set(key, !(s.toggles.get(key) ?? (!s.collapsed && fallback)))
}
export const open = (s, key, fallback) => s.toggles.get(key) ?? (!s.collapsed && fallback)

// The desktop app can pass a GDS path directly. Only entry points can be assembled.
export function layoutActions(n, platform) {
  const def = n?.kind === "lay" && !n.absent ? n.definition : null
  const laylark = def?.kind === "laylark"
  const noEntry = laylark && !Object.keys(def.entries || {}).length
  const save = laylark && !noEntry && platform !== "panel"
  return { open: save || (platform === "desktop" && def?.kind === "gds"), save, noEntry }
}
