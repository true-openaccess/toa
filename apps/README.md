# TOA Viewer 0.1.1

[Open online](https://true-openaccess.github.io/toa/viewer/) · [Download desktop or local builds](https://github.com/true-openaccess/toa/releases/tag/viewer-v0.1.1)

Run these commands from the root of the TOA distribution. Each application uses
the same HTML, CSS and ES modules in [viewer-ui](viewer-ui/). The user interface
starts in English. Select **View → 🌐 Language → 中文** for Chinese.

## Application menus

The desktop menu and the browser menu use the same [command table](viewer-ui/commands.js).
In a browser, press Alt or F10 to focus the menu, use the arrow keys to navigate,
Enter to select and Escape to close. Some browsers reserve shortcuts such as
Ctrl+L. Use the corresponding menu item in that case.

* **File** opens sources and offers exports for the selected object. On desktop
  and in the local browser, **Reload** (F5) reads the current input from disk.
  The local server stays bound to the original file or directory.
* **View** controls navigation, tree scope, sorting, theme and language.
  Ctrl+B toggles the sidebar or narrow-screen drawer. Ctrl+F opens it and
  selects the search text. Alt+Left and Alt+Right move through object history.
  Drag the sidebar edge or focus it and use Left and Right to resize it.
  Double-click to restore the default. Embedded views keep changes in memory.
* **Help → Check for Updates** checks the latest 30 GitHub releases only when
  requested. It compares stable Viewer versions and opens the release page on
  request. **Help** also lists load warnings and shortcuts. **About TOA Viewer** shows the
  application version, shell, standard and project links.

## Local browser

```sh
cargo run --release -p toa-viewer-local -- examples/official
```

Pass one sealed object directory, draft, directory of objects or local
`*.source.jsonl`. A directory scan skips hidden directories and links. A selected
list loads its local object rows. A directory can also supply a
`workspace.source.jsonl` or `library.source.jsonl`. Only personal workspace
mappings participate in external file matching. Use trusted local workspaces:
they can point at files outside their own directories. No sources are fetched.

The server binds a random port on 127.0.0.1 and opens the system browser.
The fragment is removed after the browser saves the key in session storage.
Stop the server with Ctrl+C. For automation append `--ticket-file NEW_FILE`
to write the private launch URL to a new file instead of launching the browser.
Keep it private and delete it after use. The API accepts authenticated same-origin
POSTs. File preview uses only a known object and a listed member, up to 128 KiB.

## Desktop

```sh
cargo run --manifest-path apps/desktop/Cargo.toml -- examples/official
cargo run --manifest-path apps/desktop/Cargo.toml -- --serve examples/official
```

The separate Tauri 2 workspace needs the platform WebView and native build
prerequisites. With no argument use the file or folder chooser, or drop a
directory or list. The native window exchanges data over IPC. The second command
runs the same loopback service as the local application.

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

In the local browser or desktop app, select a filename to preview it. Click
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
The loopback API never accepts a destination path.

In a browser, Download requests a JSON file with `showSaveFilePicker` on the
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
* **Laylark** runs the reference layout assembler and export projection.
  Select an entry if several are available. The web mode includes text.
  Binary inputs requiring an HTTPS map need the CLI or embed mode. Embed
  returns the envelope plus its base64 attachments. Native Open uses mixed
  mode when embed is selected so the application receives an envelope file.
  Mixed mode uses local paths and is available only in native shells.
  Inputs needing additional assembly options such as private mounts
  require the CLI.
* Native **Open** looks for an executable in this order. An explicit
  `TOA_RNL_VIEWER` or `TOA_LAYLARK_VIEWER` setting takes priority. Next
  comes the default application for .rnl or .lyk (Windows association,
  macOS LaunchServices or Linux XDG MIME registration and desktop entry).
  Finally the viewer checks PATH for `rnl-viewer` or `laylark-viewer` and
  common per-user Windows installation folders. The selected application
  receives the generated JSON path directly. The default .json handler is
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
cargo build -p toa-viewer-local
cargo test --manifest-path apps/desktop/Cargo.toml
cargo build --manifest-path apps/desktop/Cargo.toml
node apps/web/build.mjs
node --test apps/tests/*.test.mjs
```

Set `TOA_LOCAL` to override the local binary used by the smoke test.
Set `TOA_DESKTOP` to exercise the desktop binary's `--serve` mode instead.
On Windows, inspect associations without starting either application with
`cargo test -p toa-viewer-serve windows_associations -- --ignored --nocapture`.

The CLI never depends on a viewer crate. Native and Wasm handoffs call
the same projection functions in the CLI library without running a command
interpreter or calling a simulator.
