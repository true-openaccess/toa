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
