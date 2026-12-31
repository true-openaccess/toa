# TOA Viewer 0.1.3

[Open online](https://true-openaccess.github.io/toa/viewer/) · [Download desktop builds](https://github.com/true-openaccess/toa/releases/tag/viewer-v0.1.3)

The desktop application, offline panel and agent bridge use the same
`toa-viewer` executable on Windows, Linux and macOS.

Run these commands from the root of the TOA distribution. Each application uses
the same HTML, CSS and ES modules in [viewer-ui](viewer-ui/). The user interface
defaults to English. Select **View → 🌐 Language → 中文** for Chinese. The
viewer remembers language and theme on this device. Explicit panel options
override the saved choice for that push. Embedded pages use in-memory settings.

For an extracted circuit, **Open source schematic** opens the matching source
circuit in RNL Viewer without drawing extracted parasitics. The viewer checks
direct references first, then referenced layout cells and tops with the same
interface. If several sources match, select a circuit link to inspect it.
The original extracted netlist stays in the file list.

## Application menus

The desktop menu and the browser menu use the same [command table](viewer-ui/commands.js).
In a browser, press Alt or F10 to focus the menu, use the arrow keys to navigate,
Enter to select and Escape to close. Some browsers reserve shortcuts such as
Ctrl+L. Use the corresponding menu item in that case.

* **File** opens sources and offers exports for the selected object.
  On desktop, **Reload** (F5) reads the current input from disk.
* **View** controls navigation, tree scope, sorting, theme and language.
  Ctrl+B toggles the sidebar or narrow-screen drawer. Ctrl+F opens it and
  selects the search text. Alt+Left and Alt+Right move through object history.
  Drag the sidebar edge or focus it and use Left and Right to resize it.
  Double-click to restore the default. Embedded views keep changes in memory.
* **Help → Check for Updates** checks the latest 30 GitHub releases only when
  requested. It compares stable Viewer versions and opens the release page on
  request. **Help** also lists load warnings and shortcuts. **About TOA Viewer** shows the
  application version, shell, standard and project links.

## Desktop

```sh
cargo run --manifest-path apps/desktop/Cargo.toml -- examples/official
```

The separate Tauri 2 workspace needs the platform WebView and native build
prerequisites. With no argument use the file or folder chooser, or drop a
directory or source list. The native window exchanges data over IPC and
starts with no listener.

Both the desktop window and the panel accept a sealed object directory, draft,
directory of objects or local `*.source.jsonl`. The input may be inside a
hidden workspace. Scans skip hidden subdirectories and links. A directory can
also supply a `workspace.source.jsonl` or `library.source.jsonl`. Only personal
workspace mappings participate in external file matching. Use trusted local
workspaces, since they can point outside their own directories. No sources
are fetched.

## Offline panel

The same executable supports a browser panel without a running desktop
window. From the repository root, try the following command with the built
executable on PATH.

```sh
toa-viewer --panel-push --theme light --lang en examples/official
```

The default browser opens a private loopback URL with `?shell=panel`. The
page strips the fragment and keeps the key in session storage. A service
worker caches the interface, and IndexedDB holds the Rust snapshot and up
to 12 MiB of UTF-8 member previews (128 KiB per member). Binary or oversized
files need the desktop app or CLI. Once the page has rendered and saved the
snapshot, the command prints a JSON receipt and exits. Keep the tab open.
Navigation and previews survive an offline reload in that tab. Use the
status bar to change language or theme. Clear site data to erase cached
library content. Use a trusted browser profile with service workers and
IndexedDB enabled.

To open the panel in an agent browser, supply `--url-file NEW_FILE` on the
initial push. The command creates the file exclusively (mode 0600 on Unix)
and waits for the browser. Open its contents in a tab on the same machine
while the command is running. Pass the port and the fragment's `k` value
privately to the agent. Delete the file after use. With `--no-browser` and
no key or URL file, the command reports the location of a temporary private
launch file on stderr. The launch file is removed on exit.

Set `TOA_PANEL_KEY` in the controlling process and substitute the actual
port for `P`. The following commands reuse the open tab.

```sh
toa-viewer --panel-exec --port P state
toa-viewer --panel-exec --port P set-view --arg tab=list --arg preset=flat --json showDuplicates=true
toa-viewer --panel-push --port P examples/official
```

Each command binds only 127.0.0.1 for one exchange. The panel backs off
between checks and authenticates the short-lived listener with HMAC-SHA256
before accepting data. A refresh replaces the snapshot and increments its
revision. Keep the tab active if the browser throttles background timers.

## Desktop agent bridge

Choose **File → Connect to Agent… → Start Bridge**, or launch a connected
window directly. Ordinary launches keep the bridge off. Only share the key
with a trusted agent. It can switch libraries, read and open local members,
start installed viewers and write JSON exports. Prefer `TOA_AGENT_KEY` to
putting a key in shell history.

```sh
toa-viewer --agent-bridge --url-file connection.json examples/official
```

Input is optional. The new private file contains JSON with `url`, `port`
and `key` once the viewer is listening. Delete it after use. Without a file,
the app prints only the address and port. Use the dialog to see an
automatically generated key. Supply `--port P` to request a specific port.
From another terminal with `TOA_AGENT_KEY` set and the actual port in place
of `P`, try these commands. Absolute paths work across working directories.

```sh
toa-viewer --agent-exec --port P health
toa-viewer --agent-exec --port P commands
toa-viewer --agent-exec --port P open --arg path=/path/to/library
toa-viewer --agent-exec --port P list-objects --arg type=ckt --json limit=10
toa-viewer --agent-exec --port P select --arg id=OBJECT_ID
toa-viewer --agent-exec --port P open-file --arg id=OBJECT_ID --arg path=toa.yaml
toa-viewer --agent-exec --port P open-rnl --arg id=CIRCUIT_ID
toa-viewer --agent-exec --port P open-laylark --arg id=LAYOUT_ID
toa-viewer --agent-exec --port P export --arg id=CIRCUIT_ID --arg format=rnl --arg out=/path/to/library.rnl.json
```

The bridge binds only to IPv4 loopback. The bridge and the panel accept
`127.0.0.1` and `localhost` with the bound port. When present, the HTTP
origin must match the exact host and port. Both `GET /agent/health`
and `POST /agent/exec` require `Authorization: Bearer KEY`. The POST body is
JSON such as `{"command":"set-theme","args":{"theme":"dark"}}`. Health bypasses
the command queue. Use **Rotate Key** to invalidate the old key or **Stop
Bridge** to release the port. Closing the window stops the bridge too.

For both command clients, environment keys take precedence over `--key`.
Keys contain 8 to 128 ASCII letters, digits, underscores or hyphens.
`--arg` sets a string, and `--json` sets a JSON value. Timeouts are 1 to 120
seconds. Defaults are 60 for a push, 15 for a panel command and 30 for a
desktop command. The clients print one JSON line. Exit status 0 indicates
success, 1 indicates a connection or command error, and 2 indicates a usage
error.

### Agent API v1

The desktop window and panel expose a frozen `window.toaViewer` with
`version`, `capabilities()`, `commands()`, `state()`, asynchronous
`run(id, args)` and `on("changed", listener)`, which returns an unsubscribe
function. The web demo does not expose this API.

- `health`, `state` and `commands` remain available during native file pickers
  and snapshot loads. Other operations return `busy` during those intervals.
  In-app dialogs do not block desktop commands. Navigation dismisses them.
- `list-objects` accepts type, query, offset and limit. `get-object` accepts
  an id and includes checks, relations, lineage and members. `read-file`
  needs an id and a registered relative path.
- `select` accepts id or clear. `set-view` accepts tab (hierarchy, interface
  or list), preset, scope (children, all or related), sort, showDuplicates,
  query and sidebar. Use `commands` for supported presets and sort keys.
- `focus-mode` accepts normal, start-here, impact-tree or graph and an
  optional id. `history` takes dir (back or forward). `set-lang` accepts en
  or zh and `set-theme` accepts light or dark.
- `reload` rereads the current desktop input. Refresh panels with a new push.
- Desktop `open` accepts a directory or a source list. `open-file` requires a
  registered member. `reveal` shows an object folder. `open-rnl` and
  `open-laylark` report the launch result and handoff path. `export` writes
  directly to the requested JSON path outside the objects, replacing an
  existing file. Use `format=rnl` or `format=laylark`. Select a Laylark
  entry with `entry`. Desktop `open-laylark` always uses `mode=config` for
  Laylark sources and opens GDS files directly. It accepts the older
  `mixed`, `embed` and `web` mode arguments for compatibility. Only
  `export` uses those modes to select an envelope format (default `mixed`).
  Panel sessions have no disk access.
  Native pickers and bridge management remain interactive.

## Static site

```sh
rustup target add wasm32-unknown-unknown wasm32-wasip1
node apps/web/build.mjs
```

Serve `apps/web/dist/` from a static HTTP origin with JavaScript module support.
Append `?embed=1` to hide the menu and retain object navigation. The build script uses Node 22 or newer
and Cargo, with no npm packages. The initial example comes from
`examples/official`. Choose a directory or drop it into the page to replace the
example. The module Worker reads the chosen files locally. It keeps them in
memory and instantiates the Rust snapshot module (`wasm32-unknown-unknown`).
The browser file picker cannot convey empty directories or executable bits.
Large folders must fit in browser and Wasm memory.

Exports instantiate a second Rust module (`wasm32-wasip1`) with a private
in-memory filesystem containing only the selected files and a scratch run.
The small preview1 adapter in [wasi.js](web/wasi.js) implements the calls used
by this build. It has no access to the device filesystem or the network.
Both modules are built by the script. Rebuild both after changing Rust.

## Inspecting objects

The design hierarchy starts with circuits and standalone layouts. **All**
shows two independently collapsible sections with short headings, without
counts or type summaries. **Children** shows a solid tree and **Related**
a dashed purple tree. Each single-section view omits the extra disclosure
row and the other section's objects. A layout bound to a circuit never
becomes a standalone layout when switching scopes.

By default the hierarchy hides repeated rows, including links back to a
parent and links already visible higher up. A node with no remaining rows
has no disclosure triangle. A collapsed section does not reserve its hidden
rows. Enable **⋯ → Show duplicates** to see repeated occurrences and use
their ↗ arrows to find the main occurrence. Select a row to inspect it.
The stack button shows predecessors.
Use **Start here** to pin a dependency root and **Impact tree** to see the
reverse and forward closures. The interface and list views offer in-place
related rows. Search spans the loaded catalog. The workbench takes a stable
snapshot of recent visits when entered.

The snapshot keeps the four check results separate. Strong edges come from
`dependencies.toa`. Schema marks give the type-file locations of named objects.
Evidence references to plans remain references. Type checks that require
unavailable neighbors can be skipped by the type tool. Local modified time
is the newest member mtime. Git times, when available, use the most recent
matching commit in a scan of up to 1,000 commits. These are local observations.
The web application supplies neither. The embed view hides both sort options.

## Files and installed applications

In the desktop app, select a filename to preview it. Click
the arrow beside it or **Open with default application** in the preview to
pass that file to the operating system. This works for any listed regular
member, including .rnl and .lyk sources. Links and directory traversal are
rejected. Only open files you trust. External applications can run or edit
the original file. Windows uses ShellExecuteW, macOS uses open and Linux
uses xdg-open. A successful launch is silent. Errors appear in the viewer.

## Saving an export

**Download** opens the native Save As dialog on desktop, starting in the
library directory with a JSON filter. Choose a file outside the TOA objects.
The RNL exporter computes paths relative to the chosen directory, including
when you save in a sibling folder. Keep it on the same drive as the sources.
The desktop app writes through a temporary file in the destination directory.
The panel supports previews only.

In the web app, Download requests a JSON file with `showSaveFilePicker` on the
click, before generating the export. Browsers without this API use a regular
download. Cancelling the picker is silent. The browser cannot supply the
absolute destination directory to the exporter, so keep the downloaded RNL
manifest beside the original object folders. Laylark exports use the selected
mode. Both platforms report save failures.

## Handoff

* **RNL Format 3** uses the reference exporter's in-place file paths. Keep
  `library.rnl.json` and its referenced files in their relative locations.
  Native **Open** stages the declared sources and manifest in a temporary
  directory. For paths outside the library root use Download.
* **Laylark** opens the assembled `eval-config.json` directly on desktop.
  This bypasses the envelope limits of 8 MiB and 512 files. Select an entry
  when several are available. A cell library without an `@entry` can be
  browsed but has no standalone preview.
* **Download** still produces a Laylark 0.1 envelope. Mixed mode uses local
  paths on desktop. Web mode includes text. Binary inputs requiring an HTTPS
  map need the CLI or embed mode. Embed returns the envelope and its base64
  attachments.
* **Mode B** supports partial previews on desktop and web. An unbound
  `uses.<slot>: external` stays unmounted. Unmapped external netlists are
  omitted while available circuit netlists are included. Bind private
  inputs with the CLI when a complete evaluation requires them.
* **GDS** opens directly from the original file on desktop. For an external
  file, load a workspace with a matching file row in `workspace.source.jsonl`.
  The viewer checks file matches and any declared SHA-256 before opening.
  GDS objects have no envelope download or online launch action.
* Native **Open** looks for an executable in this order. An explicit
  `TOA_RNL_VIEWER` or `TOA_LAYLARK_VIEWER` setting takes priority. Next
  comes the default application for .rnl or .lyk (Windows association,
  macOS LaunchServices or Linux XDG MIME registration and desktop entry).
  Finally the viewer checks PATH for `rnl-viewer` or `laylark-viewer` and
  common per-user Windows installation folders. The selected application
  receives the JSON or GDS path directly. The default .json handler is
  never used. Successful launches are silent. If no program starts, the
  dialog shows the reason, handoff path and **Open containing folder**.
  Remove retained `toa-viewer-*` temporary directories only after use.
  A mixed layout envelope may refer back to its run directory.

### Online viewers

The web shell only contacts a viewer when you choose **Open online**.

* [RNL Viewer](https://rich-netlist.github.io/rnl/viewer/) opens in a new
  tab and reuses it for subsequent selections. This shares the Format 3
  manifest, circuit sources, symbols and package/include search files with
  that viewer. The worker resolves files from the selected library in memory.
  TOA verifies the window, origin, token, capabilities and message size
  before sending the inline manifest. A successful handoff starts no download.
  If the popup is blocked or the transfer fails, choose **Download Format 3**
  and save the manifest alongside the source folders.
* [Laylark Viewer](https://layout-lark.github.io/laylark/viewer/) opens in
  an iframe. This action shares the generated layout workspace and its
  attachments with that online viewer. The parent specifies its origin with
  `?embed=1&origin=...`, checks the frame, origin, token and advertised
  capabilities, then sends `load_envelope` with the 0.1 envelope and binary
  buffers. The online button always uses the embed projection. Download uses
  the selected mode. Hosts must allow this frame in their content policy.

## Brand assets

Run `python apps/icons.py` from the TOA root to refresh the R5 About logos,
favicons and desktop icons. It copies official assets from [brand](../brand/)
and uses the same renderer for the additional 48 and 128 pixel sizes. Both
the originals and the application copies use the default MIT annotation in
[REUSE.toml](../REUSE.toml). Check the originals with
`python scripts/brand/build.py --check --toa-only`.

## Checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test --manifest-path apps/desktop/Cargo.toml
cargo build --manifest-path apps/desktop/Cargo.toml
node apps/web/build.mjs
node --test apps/tests/*.test.mjs
node apps/tests/release-smoke.mjs apps/desktop/target/debug/toa-viewer 0.1.3
```

The optional `apps/tests/panel-browser.mjs BINARY [chrome|msedge]` test needs
`playwright-core` on the Node module path. Viewer CI runs it with Chrome.
On Windows, inspect associations without starting either application with
`cargo test -p toa-viewer-serve windows_associations -- --ignored --nocapture`.

The CLI never depends on a viewer crate. Native and Wasm handoffs call
the same projection functions in the CLI library without running a command
interpreter or calling a simulator.
