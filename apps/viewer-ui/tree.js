import { t, esc, button as btn } from "./lang.js"
import { ordered, forest, open, lineage, types, typeCounts } from "./model.js"

const unique = (a) => [...new Set(a)]
// A collapsed band is still reachable. Follow expandable edges, but only
// count ordinary related rows as leaves, just as the renderer does.
function promoteRoots(start, candidates, edges, related) {
  const covered = new Set()
  const expanded = new Set()
  function cover(root) {
    const queue = [root]
    for (const id of queue) {
      if (expanded.has(id)) continue
      expanded.add(id)
      covered.add(id)
      for (const x of edges(id)) queue.push(x)
      for (const x of related(id)) covered.add(x)
    }
  }
  for (const id of start) cover(id)
  const missing = candidates.filter((id) => !covered.has(id))
  const children = new Set(missing.flatMap(edges))
  function promote(id) {
    if (covered.has(id)) return
    start.push(id)
    cover(id)
  }
  // Prefer structural parents even when their children sort first.
  for (const id of missing) if (!children.has(id)) promote(id)
  // A disconnected cycle has no parentless member.
  for (const id of missing) promote(id)
}

export function renderTree(by, s) {
  const sorted = ordered(by, s),
    visible = new Set(),
    homes = new Map()
  const query = s.query.toLowerCase().trim()
  const filtering = s.lens === "hierarchy" && !s.query && s.hiddenTypes.size > 0
  const kinds = filtering ? typeCounts(by) : null
  if (filtering && ![...kinds.keys()].some((kind) => !s.hiddenTypes.has(kind)))
    return { html: "", visible, homes, count: 0 }
  const typeShown = (n) => !filtering || (kinds.has(n.kind) && !s.hiddenTypes.has(n.kind))
  const show = (n) => typeShown(n) && (!s.only || n.work)
  const eligible = (n) => show(n) && (!s.fold || !n.next.length || n.parents.length || n.meta.latest)
  const items = sorted.filter(eligible)
  const ids = (ns) => ns.map((n) => n.id)
  const node = (id) => by.get(id)
  const heading = (key, title, count, content, expanded = true, cls = "") => {
    if (!count) return ""
    const on = open(s, key, expanded)
    return (
      '<div class="branch ' +
      cls +
      '">' +
      btn(
        "toggle",
        (on ? "▾ " : "▸ ") + title + (cls ? "" : " <small>" + count + "</small>"),
        key,
        "head " + (expanded ? "default" : ""),
        t("collapse"),
      ) +
      (on ? '<div class="rail">' + content() + "</div>" : "") +
      "</div>"
    )
  }
  function row(n, key, { has = false, stub = false, expanded = false, inline = false, tag = "" } = {}) {
    visible.add(n.id)
    const on = open(s, key, expanded)
    const versions = s.fold && n.base ? lineage(by, n).filter((id) => typeShown(node(id))) : []
    const stack = key + ":versions",
      assoc = key + ":links"
    const focus = n.id === s.focus
    const selected = focus && (!s.occurrence || s.occurrence === key)
    const badge = versions.length
      ? btn("toggle", "⧉" + (versions.length + 1), stack, "pill", t("versions"))
      : n.parents.length > 1
        ? "<small>×" + n.parents.length + "</small>"
        : tag
          ? "<small>" + esc(tag) + "</small>"
          : ""
    const toggle = stub
      ? btn("jump", "↗", n.id, "twist", t("locate"))
      : has
        ? btn("toggle", on ? "▾" : "▸", key, "twist " + (expanded ? "default" : ""))
        : '<span class="twist"></span>'
    return (
      '<div class="row ' +
      (selected ? "selected" : focus ? "echo" : "") +
      '" data-key="' +
      esc(key) +
      '" data-id="' +
      esc(n.id) +
      '">' +
      toggle +
      btn(
        "select",
        '<code class="type-tag t-' +
          esc(n.kind) +
          '">' +
          esc(n.kind) +
          "</code><span>" +
          esc(n.title) +
          "</span>",
        n.id,
        "title",
        n.id + " · " + t(n.status),
      ) +
      badge +
      (inline && n.related.length ? btn("toggle", "┆" + n.related.length, assoc, "purple", t("links")) : "") +
      '<i class="' +
      n.status +
      '" title="' +
      t(n.status) +
      '"></i></div>' +
      (versions.length && open(s, stack, false)
        ? '<div class="rail">' + versions.map((id) => compact(node(id), stack)).join("") + "</div>"
        : "") +
      (inline && open(s, assoc, false)
        ? '<div class="rail related">' + n.related.map((id) => compact(node(id), assoc)).join("") + "</div>"
        : "")
    )
  }
  function compact(n, key) {
    visible.add(n.id)
    return btn(
      "select",
      '<code class="type-tag t-' + esc(n.kind) + '">' + esc(n.kind) + "</code> " + esc(n.title),
      n.id,
      "compact " + (s.focus === n.id ? "echo" : ""),
      key + " · " + n.id,
    )
  }
  const flat = (ns, key) => ns.map((n) => row(n, key + ":" + n.id, { inline: true })).join("")
  function group(key, title, ns, expanded = true) {
    return heading(s.mode + ":" + key, esc(title), ns.length, () => flat(ns, key), expanded)
  }
  let count = 0,
    html = ""
  if (query) {
    const results = sorted.filter((n) =>
      [n.id, n.title, n.manifest?.title, n.meta.group, ...(n.meta.sources || [])]
        .join(" ")
        .toLowerCase()
        .includes(query),
    )
    html = flat(results, "search")
    count = results.length
  } else if (s.lens !== "hierarchy") {
    count = items.length
    if (s.mode === "flat") html = flat(items, "flat")
    else if (s.mode === "work") {
      html =
        group(
          "issues",
          t("issues"),
          sorted.filter((n) => n.issue),
        ) +
        group(
          "drafts",
          t("drafts"),
          sorted.filter((n) => n.draft),
        ) +
        group("recent", t("recent"), s.frozen.map(node).filter(show)) +
        group(
          "newest",
          t("newest"),
          items.filter((n) => n.meta.latest || (n.base && !n.next.length)),
        )
    } else {
      const buckets = new Map(),
        keys = new Map()
      function family(n) {
        if (n.kind === "ifc") return [n.id]
        const targets = n.roles.map((r) => node(r.target)).filter(Boolean)
        const direct = targets.filter((d) => d.kind === "ifc")
        return unique([
          ...ids(direct),
          ...targets
            .filter((d) => d.kind === "ckt")
            .flatMap((d) => d.dependencies.filter((id) => node(id)?.kind === "ifc")),
        ])
      }
      for (const n of items) {
        let groups
        if (s.mode === "family") groups = family(n)
        else if (s.mode === "source") groups = n.meta.sources?.map((p) => (p === n.id ? "." : p)) || []
        else if (s.mode === "group") groups = [n.meta.group].filter(Boolean)
        else groups = [n.kind]
        for (const g of unique(groups.length ? groups : [""])) {
          if (!buckets.has(g)) buckets.set(g, [])
          buckets.get(g).push(n)
          keys.set(g, !g ? t("misc") : s.mode === "family" ? node(g).title : s.mode === "type" ? t(g) : g)
        }
      }
      const order = [...buckets.keys()].sort((a, b) =>
        s.mode === "type" ? types.indexOf(a) - types.indexOf(b) : Number(!a) - Number(!b),
      )
      for (const g of order) {
        const ns = buckets.get(g)
        let title = keys.get(g)
        if (s.mode === "family" && g) {
          ns.sort((a, b) => types.indexOf(a.kind) - types.indexOf(b.kind))
          for (const kind of ["lay", "tbn"])
            if (!ns.some((n) => n.kind === kind)) title += " · " + t(kind === "lay" ? "noLayout" : "noBench")
        }
        html += group(g, title, ns)
      }
    }
  } else {
    const design = s.mode === "design"
    const allowed = new Set(ids(items))
    const sections = s.mode === "impact" ? ["up", "down"] : ["down"]
    for (const direction of sections) {
      const prefix = s.mode + ":" + s.scope + ":" + direction + ":"
      const subs = (n) =>
        unique(design ? n.children : direction === "up" ? n.parents : n.dependencies).filter(
          (id) => show(node(id)),
        )
      const links = (n) => {
        const childSet = new Set(subs(n))
        const a = n.related.filter((id) => !childSet.has(id) && show(node(id)))
        return a.filter(
          (id) =>
            !(
              design &&
              n.kind === "ckt" &&
              node(id).kind === "evd" &&
              node(id).references.some((p) => a.includes(p) && node(p).kind === "tpl")
            ),
        )
      }
      const mount = (n, d) =>
        design &&
        n.kind === "ckt" &&
        ["lay", "tpl", "evd"].includes(d.kind) &&
        d.roles.some((r) => r.target === n.id && /^\/(cells|entries|tops|configs|dut)(\/|$)/.test(r.pointer))
      const edges = (id) => {
        const n = node(id)
        return [
          ...(s.scope === "links" ? [] : subs(n)),
          ...(s.scope === "sub" ? [] : links(n).filter((x) => mount(n, node(x)))),
        ]
      }
      const bound = (n) => n.roles.some((r) => {
        const parent = node(r.target)
        return parent?.kind === "ckt" && typeShown(parent) && mount(parent, n)
      })
      const roots = items.filter((n) => {
        if (s.mode === "release") return n.kind === "lib"
        if (!design) return !n.parents.some((p) => allowed.has(p))
        if ((n.kind !== "ckt" && n.kind !== "lay") || (n.kind === "lay" && bound(n))) return false
        return !n.parents.some(
          (p) => allowed.has(p) && node(p).kind === n.kind && node(p).children.includes(n.id),
        )
      })
      const fixed = ["impact", "pinned"].includes(s.mode)
      const start = fixed ? [s.root].filter((id) => by.has(id)) : ids(roots)
      if (filtering && !fixed)
        promoteRoots(start, ids(items), edges, (id) => s.scope === "sub" ? [] : links(node(id)))
      count += start.length
      const home = forest(start, edges)
      // Prefer the circuit's related section to an incidental layout call.
      if (design && s.scope === "all")
        for (const id of home.keys()) {
          const d = node(id)
          if (d.kind === "lay") {
            const parent = d.roles.find((r) => home.has(r.target) && mount(node(r.target), d))
            if (parent) home.set(id, parent.target)
          }
        }
      const keyOf = (id) => prefix + id
      for (const [id, parent] of home) homes.set(id, { key: keyOf(id), parent: parent && keyOf(parent) })
      function branch(id, depth, relation, ancestors, seenAbove) {
        const n = node(id)
        const key = keyOf(id)
        const expanded = (depth === 0 && start[0] === id) || (depth === 1 && !relation && n.kind === "ckt")
        const children = s.scope === "links" ? [] : subs(n).filter((x) => s.showDuplicates || !ancestors.has(x))
        const related = s.scope === "sub" ? [] : links(n).filter((x) => s.showDuplicates || !seenAbove.has(x))
        const has = children.length + related.length > 0
        let out = row(n, key, { expanded, has, tag: relation ? t(n.kind) : "" })
        if (!has || !open(s, key, expanded)) return out

        // A child sees the open bands of its ancestors, never another child's subtree.
        const nextSeen = new Set(seenAbove)
        if (s.scope !== "all" || open(s, key + ":sub", true))
          for (const x of children) nextSeen.add(x)
        if (s.scope !== "all" || open(s, key + ":links", depth === 0)) {
          for (const x of related) {
            nextSeen.add(x)
            // A repeated leaf can jump to an upper row even if it has no structural home.
            if (s.showDuplicates && !home.has(x) && !seenAbove.has(x) && !homes.has(x))
              homes.set(x, { key: key + ":" + x, parent: key })
          }
        }
        const contents = (xs, rel) =>
          xs.map((x) => {
            if (home.get(x) === id)
              return branch(x, depth + 1, rel, new Set(ancestors).add(x), nextSeen)
            const target = node(x)
            return row(target, key + ":" + x, {
              stub: home.has(x) || seenAbove.has(x),
              tag: rel ? t(target.kind) : "",
            })
          }).join("")
        // A single section uses the node's disclosure directly. Preserve
        // the independent section states for the next visit to All.
        if (s.scope === "sub") return out + '<div class="rail sub">' + contents(children, false) + "</div>"
        if (s.scope === "links")
          return out + '<div class="rail related">' + contents(related, true) + "</div>"
        out += heading(
          key + ":sub",
          "▎" + t("sub"),
          children.length,
          () => contents(children, false),
          true,
          "children",
        )
        out += heading(
          key + ":links",
          "┆" + t("links"),
          related.length,
          () => contents(related, true),
          depth === 0,
          "related",
        )
        return out
      }
      const render = (xs) => xs.map((id) => branch(id, 0, false, new Set([id]), new Set([id]))).join("")
      if (s.mode === "impact")
        html += heading(prefix, direction === "up" ? "↑ " + t("up") : "↓ " + t("down"), home.size, () =>
          render(start),
        )
      else if (design) {
        const layouts = start.filter((id) => node(id).kind === "lay")
        html +=
          render(start.filter((id) => node(id).kind !== "lay")) +
          heading(prefix + "lay", t("alone"), layouts.length, () => render(layouts))
      } else if (s.mode === "entries") {
        for (const k of kinds?.keys() ?? types) {
          const xs = start.filter((id) => node(id).kind === k)
          html += heading(prefix + k, t(k), xs.length, () => render(xs), filtering || k !== "evd")
        }
      } else html += render(start)
      if (!fixed && !filtering && s.scope === "all")
        html += group(
          "other",
          t("other"),
          items.filter((n) => !home.has(n.id) && !visible.has(n.id)),
          !start.length,
        )
    }
  }
  return { html, visible, homes, count }
}
