<!-- SPDX-License-Identifier: MIT -->
# TOA Viewer 0.1.2+ for agents

## Choose the interface

- **Static web app** — [open the example](https://true-openaccess.github.io/toa/viewer/)
  or use [embedded mode](https://true-openaccess.github.io/toa/viewer/?embed=1)
  to hide the menu. Choose or drop a local directory. Processing stays in
  the browser. The web demo has no Agent API.
- **Offline panel** — prefer this for an Agent browser such as T3 Code.
  The desktop executable pushes a Rust snapshot to a loopback page with
  `?shell=panel` and exits after persistence. No background server remains.
- **Desktop** — use the Tauri 2 window for full local browsing, system file
  handlers, associated RNL and Laylark viewers, and native Save As. It opens
  no listening port by default. Enable the bridge only for a trusted agent.

Both local modes use **one** `toa-viewer` executable. Version 0.1.2 removed
the persistent `--serve` mode and separate Linux headless `toa-viewer-local`
package. Supply a sealed object, draft, directory of objects or local
`*.source.jsonl`. Inputs can live inside dot-prefixed worktrees. Scans skip
hidden subdirectories and links. Use trusted workspace mappings since
they can reference other local files. Viewer does not fetch sources.

## Find or install Viewer

From the skill directory, run `node scripts/viewer.mjs which`. The optional
[helper](../scripts/viewer.mjs) needs Node 18+ and no npm packages. It
checks `--version` for a stable Viewer 0.1.2+ in this order.

1. `TOA_VIEWER` pointing to the executable.
2. Windows `%LOCALAPPDATA%\TOA Viewer\toa-viewer.exe`, macOS
   `/Applications/TOA Viewer.app/Contents/MacOS/toa-viewer`, or Linux
   `/usr/bin/toa-viewer`.
3. Portable cache under `%LOCALAPPDATA%\toa-viewer` or
   `$XDG_CACHE_HOME/toa-viewer` (default `$HOME/.cache/toa-viewer`).
4. Absolute directories on `PATH`.

**Get user permission before downloading or installing anything**, including
`push --install`. With approval, run `node scripts/viewer.mjs install` or
pin `--tag viewer-v0.1.2`. The helper checks SHA-256 before placing the
portable Windows executable or Linux AppImage in the cache. It leaves
`PATH` alone. Run `which` again to confirm the active copy.

For manual installation, filter [GitHub releases](https://github.com/true-openaccess/toa/releases)
for published, non-prerelease `viewer-v*` tags. Repository Latest tracks
the CLI. Replace `<VER>` with the numeric version. Verify the exact filename
against the same release's `SHA256SUMS.txt` before running or mounting it.

| Platform | Assets |
| --- | --- |
| Windows x64 | `TOA-Viewer-<VER>-windows-x64-setup.exe`, `TOA-Viewer-<VER>-windows-x64.msi`, `TOA-Viewer-<VER>-windows-x64.exe` |
| Linux x86_64 | `TOA-Viewer-<VER>-linux-x86_64.AppImage`, `TOA-Viewer-<VER>-linux-x86_64.deb` |
| macOS | `TOA-Viewer-<VER>-macos-arm64.dmg`, `TOA-Viewer-<VER>-macos-x86_64.dmg` |

On macOS compare `shasum -a 256 <image>` with the checksum, mount the
verified DMG and drag TOA Viewer to Applications.

## Local connections

Both transports support `127.0.0.1:<port>` and `localhost:<port>`.
Keep the same host and port throughout a session. The Origin must match
the Host. Include `127.0.0.1,localhost` in both `NO_PROXY` and `no_proxy`.
The helper merges these into the child environment.

Use private session files outside repositories. The helper defaults to
`session.json` in its cache. Use separate `--session-file PATH` values for
different windows or tabs. Files contain kind, port, key and URL and use
mode 0600 on Unix. Delete them when finished. Never paste launch URLs,
keys or file contents into chat, logs or arguments. Prefer `TOA_PANEL_KEY`
and `TOA_AGENT_KEY` for direct commands. Clear stale environment keys before
switching sessions. Keys contain 8–128 ASCII letters, digits, underscores
or hyphens. The helper rejects `--key`.

**Windows PowerShell** — the WINDOWS_GUI subsystem avoids a console on
double-click. Direct invocations of `--version`, `--panel-push`,
`--panel-exec` and `--agent-exec` can return asynchronously without stdout.
Prefer the Node helper. Otherwise pipe or redirect stdout to wait for the
result, for example `& $exe --agent-exec --port $port state | Out-String`
or `& $exe --version | Out-Host`. Command clients emit a single JSON line.

### Push a panel

```sh
node scripts/viewer.mjs push --session-file "$PANEL" --no-browser --lang en --theme light "$INPUT"
node scripts/viewer.mjs exec --session-file "$PANEL" list-objects --arg type=ckt --json limit=10
node scripts/viewer.mjs push --session-file "$PANEL" "$INPUT"
```

Start the first command asynchronously. While it waits, open the private
URL from the temporary file named on stderr in the intended browser panel.
Only the file location is printed. The launch file disappears on exit.
The equivalent native command is `toa-viewer --panel-push --url-file NEW_FILE INPUT`.
Without `--no-browser` or a fixed port the helper opens the default browser.
For a new fixed `--port P` follow the same private-file procedure.

The page strips the key fragment and keeps the key in session storage.
Allow Service Workers and IndexedDB. After the receipt, the same tab
survives offline reloads with UTF-8 previews up to 128 KiB per file and
12 MiB total. Clear site data to remove cached content. Keep the tab active
for commands. `--panel-exec` briefly listens on the same port for one exchange.
Another push with the same session reuses the port and key and replaces
the snapshot. For a closed tab, use a fresh session file.

### Connect a desktop window

```sh
node scripts/viewer.mjs bridge --session-file "$DESKTOP" "$INPUT"
node scripts/viewer.mjs exec --session-file "$DESKTOP" state
node scripts/viewer.mjs exec --session-file "$DESKTOP" open --arg "path=$INPUT"
node scripts/viewer.mjs exec --session-file "$DESKTOP" select --arg "id=$ID"
```

The native syntax is `toa-viewer --agent-bridge [--port P] [--key K] [--url-file NEW.json] [INPUT]`.
Omit INPUT to open later. The new private JSON contains the URL, port and
key once listening. The helper saves a session and prints a key-free receipt
including `port`, `url` and `sessionFile`. Check `health` for load completion.

Alternatively, use **File → Connect to Agent… → Start Bridge**. With the
key supplied privately via `TOA_AGENT_KEY`, run
`node scripts/viewer.mjs session save --session-file "$DESKTOP" --port "$PORT" --check`.
Use `toa-viewer --agent-exec --port P health` for a direct check. The
loopback bridge requires Bearer authorization for `GET /agent/health` and
`POST /agent/exec`. Rotate the key to revoke access. Stop the bridge or
close the window to release the port.

## Frozen Agent API v1

In the panel or desktop, `window.toaViewer` exposes `version`, `capabilities()`,
`commands()`, `state()`, asynchronous `run(id, args)` and
`on("changed", listener)` returning an unsubscribe function.
The helper's `exec` uses the saved kind or explicit `--panel` or `--agent`.
Without a session, supply the transport, `--port P` and matching environment
key. Use `--arg K=V` for strings and `--json K=JSON` for typed values.
`--timeout SEC` accepts 1–120 seconds. Defaults are 60 for push, 15 for
panel commands and 30 for desktop commands and bridge startup.

Only native system file dialogs and snapshot loading cause `busy`.
Health, command discovery and state remain available. Desktop in-app
dialogs allow commands, and navigation dismisses them. Native pickers
and bridge management remain interactive. A question mark means optional.

| Command | Arguments and result |
| --- | --- |
| `health` | No arguments. Version, shell and readiness. |
| `commands` | No arguments. Allowed operations, presets, sort keys and capabilities. |
| `state` | No arguments. Revision, object count, selection, view and history. |
| `list-objects` | `type?`, `query?` (ID or title), `offset?` (0), `limit?` (100). Returns total and page. |
| `get-object` | `id`. Checks, relations, lineage and members. |
| `read-file` | `id path`. Registered relative member's text preview if available. |
| `select` | `id` to locate or `clear=true` to clear. |
| `set-view` | Optional `tab` (hierarchy, interface, list), `preset`, `scope` (children, all, related), `sort`, `query`, booleans `showDuplicates` and `sidebar`. |
| `focus-mode` | `mode` (normal, start-here, impact-tree, graph), `id?`. Select an object first for non-normal modes. |
| `history` | `dir` (back or forward). |
| `set-theme` | `theme` (light or dark). |
| `set-lang` | `lang` (en or zh). |
| `reload` | No arguments. Reread the desktop input. Panels require a fresh push. |

Desktop-only operations can access local files. Confirm destinations before
writing. Use absolute input and output paths across working directories.

| Command | Arguments and result |
| --- | --- |
| `open` | `path` to a directory or source list. Loads without a picker. |
| `open-file` (alias `open-file-external`) | `id path`. Open a registered relative member in its default system app. |
| `open-rnl` | `id` of a ckt, tbn or tpl. Launch the associated viewer and return the handoff path. |
| `open-laylark` | `id` of a lay, `entry?`, `mode?` (mixed by default, embed or web). Launch and return the handoff path. |
| `export` | `id format out` with format rnl or laylark. Layout accepts `entry?` and `mode?`. Writes JSON outside objects and replaces an existing destination. |
| `reveal` | `id`. Show the object folder. |
