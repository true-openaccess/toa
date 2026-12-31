//! The reference tool of TOA: the core `toa` and the type tools `toa-<prefix>`
//! (docs/toa-commands.md). Each is a small executable over this library.

mod args;
mod checking;
pub mod core;
mod export;
mod global;
mod layout;
mod out;
mod runs;
mod sources;
pub mod tool;

// the macros of `out`, as `crate::outln!` and `crate::out_raw!` (codex-r8)
pub(crate) use out::{out_raw, outln};

/// Offline projection for applications. For RNL, destination is the manifest's
/// parent. For layout it must be a fresh, private run directory.
/// Layout previews leave unbound external slots and unmapped external
/// netlists for the viewer to supply. Mode "config" returns the local
/// eval_config and run_dir paths without creating a workspace envelope.
pub fn handoff(
    target: &std::path::Path,
    destination: &std::path::Path,
    workspace: Option<&std::path::Path>,
    mode: &str,
    entry: Option<&str>,
) -> Result<serde_json::Value, String> {
    let mut g = global::Global::default();
    g.offline = true;
    g.no_workspace = true;
    if let Some(path) = workspace {
        g.workspaces.push(path.to_string_lossy().into_owned());
    }
    let target = target.to_str().ok_or("expected UTF-8 path")?.to_owned();
    if mode == "rnl" {
        export::handoff(target, destination, &g)
    } else {
        layout::handoff(target, destination.to_str().ok_or("expected UTF-8 path")?.to_owned(), mode, entry, &g)
    }
}
