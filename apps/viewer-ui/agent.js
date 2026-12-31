import { layoutActions, lenses, lineage, select, switchView, types } from "./model.js"
import { sortKeys } from "./commands.js"

const tabs = { hierarchy: "hierarchy", interface: "interfaces", list: "catalog" }
const scopes = { children: "sub", all: "all", related: "links" }
const inverse = (map, value) => Object.keys(map).find((key) => map[key] === value)
const commands = {
  health: "",
  commands: "",
  state: "",
  "list-objects": "type? query? limit? offset?",
  "get-object": "id",
  "read-file": "id path",
  select: "id | clear=true",
  "set-view": "tab? preset? scope? sort? showDuplicates? query? sidebar?",
  "focus-mode": "mode id?",
  history: "dir",
  "set-theme": "theme",
  "set-lang": "lang",
  reload: "",
}
const desktopCommands = {
  open: "path",
  "open-file": "id path",
  "open-file-external": "id path",
  "open-rnl": "id",
  "open-laylark": "id entry? mode?",
  export: "id format out entry? mode?",
  reveal: "id",
}
const personal = ["open-folder", "open-list", "connect-agent"]
const navigation = ["open", "select", "set-view", "focus-mode", "history", "reload"]
const failure = (reason, error) => ({ ok: false, reason, error })
function requireArg(valid, message) {
  if (!valid) throw Error(message)
}
function choice(value, allowed, key) {
  requireArg(allowed.includes(value), "Invalid " + key)
  return value
}

// The agent dispatcher never forwards arbitrary command IDs to the UI or IPC.
export function createAgent(view) {
  const desktop = view.platform === "desktop"
  const available = desktop ? { ...commands, ...desktopCommands } : commands
  const reserved = desktop ? personal : [...personal, ...Object.keys(desktopCommands)]
  const listeners = new Set()
  const describe = () => [
    ...Object.entries(available).map(([id, args]) => ({ id, args, agent: "allowed" })),
    ...reserved.map((id) => ({ id, agent: "person" })),
  ]
  const capabilities = () => ({
    version: 1,
    shell: view.platform,
    tabs: Object.keys(tabs),
    scopes: Object.keys(scopes),
    presets: Object.fromEntries(Object.entries(tabs).map(([tab, lens]) => [tab, [...lenses[lens]]])),
    sorts: sortKeys(view.platform, false, view.by),
    reload: view.platform === "desktop",
  })
  function state() {
    const { s } = view
    return {
      ...view.health(),
      shell: view.platform,
      revision: view.revision(),
      objects: view.by.size,
      focus: s.focus,
      tab: inverse(tabs, s.lens),
      preset: s.mode,
      scope: inverse(scopes, s.scope),
      sort: s.sort,
      showDuplicates: s.showDuplicates,
      query: s.query,
      sidebar: view.sidebar(),
      graph: view.graph,
      root: s.root,
      theme: view.theme,
      lang: view.lang,
      back: s.cursor > 0,
      forward: s.cursor + 1 < s.history.length,
    }
  }
  async function run(id, args = {}) {
    if (desktop && (id === "open-folder" || id === "open-list"))
      return failure("refused", "Use open --arg path=INPUT to load without a picker")
    if (!Object.hasOwn(available, id)) return failure("refused", "Not an agent command")
    if (id === "health") return { ok: true, version: view.version, shell: view.platform, ...view.health() }
    if (id === "commands") return { ok: true, commands: describe(), capabilities: capabilities() }
    if (id === "state") return { ok: true, state: state() }
    if (view.health().busy) return failure("busy", "Viewer is busy")
    const { by, s } = view
    const object = (key) => {
      requireArg(by.has(key), "Unknown object")
      return by.get(key)
    }
    try {
      requireArg(args && typeof args === "object" && !Array.isArray(args), "Expected an argument object")
      if (desktop && navigation.includes(id)) view.dismiss()
      switch (id) {
        case "open":
          requireArg(typeof args.path === "string" && args.path.length, "Expected an input path")
          await view.open(args.path)
          return { ok: true, state: state() }
        case "open-file":
        case "open-file-external": {
          const n = object(args.id)
          requireArg(typeof args.path === "string" && Object.hasOwn(n.files || {}, args.path), "Unknown member")
          await view.request({ action: "open_file", id: n.id, file: args.path })
          return { ok: true, launched: true }
        }
        case "reveal":
          await view.request({ action: "reveal", id: object(args.id).id })
          return { ok: true }
        case "open-rnl":
        case "open-laylark":
        case "export": {
          const n = object(args.id)
          const saving = id === "export"
          const format = saving ? choice(args.format, ["rnl", "laylark"], "format") : id.slice(5)
          const rnl = format === "rnl"
          requireArg(rnl ? ["ckt", "tbn", "tpl"].includes(n.kind) : n.kind === "lay", "Incompatible object type")
          if (saving) requireArg(typeof args.out === "string" && args.out.length, "Expected an output path")
          let mode = "rnl"
          if (!rnl) {
            const layout = layoutActions(n, view.platform)
            requireArg(saving ? layout.save : layout.open, layout.noEntry ? "No @entry in lay.yaml" : "Unsupported layout action")
            const formats = ["mixed", "embed", "web"]
            if (saving) mode = choice(args.mode ?? "mixed", formats, "mode")
            else {
              // Accept older clients' envelope preferences, but always open the native input.
              choice(args.mode ?? "config", ["config", ...formats], "mode")
              mode = "config"
            }
          }
          const result = await view.request({
            action: saving ? "save_path" : "open",
            id: n.id, mode, entry: rnl ? undefined : args.entry, out: saving ? args.out : undefined,
          })
          if (!saving && !result.launched)
            return { ...result, ok: false, reason: "launch", error: result.error || "No associated viewer" }
          return { ok: true, ...result }
        }
        case "list-objects": {
          const { type, query = "", offset = 0, limit = 100 } = args
          if (type !== undefined) choice(type, types, "type")
          requireArg(
            typeof query === "string" &&
              Number.isSafeInteger(limit) &&
              limit > 0 &&
              Number.isSafeInteger(offset) &&
              offset >= 0,
            "Invalid query or pagination",
          )
          const hits = [...by.values()].filter(
            (n) =>
              (!type || n.kind === type) &&
              (n.id + " " + n.title).toLowerCase().includes(query.toLowerCase()),
          )
          const objects = hits.slice(offset, offset + limit).map((n) => ({
            id: n.id,
            type: n.kind,
            title: n.title,
            status: n.status,
          }))
          return { ok: true, total: hits.length, offset, objects }
        }
        case "get-object": {
          const n = object(args.id)
          return { ok: true, object: structuredClone({ ...n, lineage: lineage(by, n) }) }
        }
        case "read-file": {
          const n = object(args.id)
          requireArg(
            typeof args.path === "string" && Object.hasOwn(n.files || {}, args.path),
            "Unknown member",
          )
          const result = await view.read(n.id, args.path)
          return result.text == null
            ? failure("unavailable", result.message || "No text preview")
            : { ok: true, ...result }
        }
        case "select":
          if (args.clear === true) {
            s.focus = s.occurrence = s.root = null
            if (["pinned", "impact"].includes(s.mode)) switchView(s, "design")
            view.graph = false
          } else {
            select(s, object(args.id).id)
            view.locate(s.focus)
          }
          break
        case "set-view": {
          const { tab, preset, scope, sort, query, showDuplicates, sidebar } = args
          const lens = tab === undefined ? undefined : tabs[choice(tab, Object.keys(tabs), "tab")]
          const mode = preset ?? (lens && (s.last[lens] || lenses[lens][0]))
          if (mode !== undefined) choice(mode, lens ? lenses[lens] : Object.values(lenses).flat(), "preset")
          if (scope !== undefined) choice(scope, Object.keys(scopes), "scope")
          if (sort !== undefined) choice(sort, capabilities().sorts, "sort")
          for (const value of [sidebar, showDuplicates])
            requireArg(value === undefined || typeof value === "boolean", "Expected a boolean")
          requireArg(query === undefined || typeof query === "string", "Expected a query string")
          if (mode) switchView(s, mode)
          if (scope) s.scope = scopes[scope]
          if (sort) {
            s.sort = sort
            s.frozen = s.recent.slice()
          }
          if (query !== undefined) s.query = query
          if (showDuplicates !== undefined) {
            s.showDuplicates = showDuplicates
            s.occurrence = null
          }
          if (sidebar !== undefined) view.setSidebar(sidebar)
          break
        }
        case "focus-mode": {
          const mode = choice(args.mode, ["normal", "start-here", "impact-tree", "graph"], "mode")
          if (args.id !== undefined) select(s, object(args.id).id)
          requireArg(mode === "normal" || s.focus, "Select an object first")
          view.graph = mode === "graph"
          if (!view.graph) {
            switchView(s, mode === "normal" ? "design" : mode === "start-here" ? "pinned" : "impact")
            if (mode === "normal") s.root = null
            s.scope = "all"
          }
          break
        }
        case "history": {
          const next = s.cursor + (choice(args.dir, ["back", "forward"], "direction") === "back" ? -1 : 1)
          requireArg(s.history[next], "No history in that direction")
          s.cursor = next
          select(s, s.history[next], null, false)
          break
        }
        case "set-theme":
          view.theme = choice(args.theme, ["light", "dark"], "theme")
          break
        case "set-lang":
          view.lang = choice(args.lang, ["en", "zh"], "language")
          break
        case "reload":
          if (view.platform === "panel")
            return failure("unsupported", "Refresh with --panel-push --port and the panel key")
          requireArg(view.health().loaded, "No library loaded")
          await view.reload()
          break
      }
      view.render()
      return { ok: true, state: state() }
    } catch (error) {
      return failure("invalid", error.message || String(error))
    }
  }
  const api = Object.freeze({
    version: 1,
    capabilities,
    commands: describe,
    state,
    run,
    on(name, fn) {
      requireArg(name === "changed" && typeof fn === "function", "Expected a changed listener")
      listeners.add(fn)
      return () => listeners.delete(fn)
    },
  })
  return {
    api,
    changed() {
      for (const fn of listeners) queueMicrotask(() => fn(state()))
    },
  }
}
