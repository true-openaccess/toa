//! The reference tool of TOA: the core `toa` and the type tools `toa-<prefix>`
//! (docs/toa-commands.md). Each is a small executable over this library.

pub mod args;
mod checking;
pub mod core;
pub mod global;
pub mod out;
mod runs;
mod sources;
pub mod tool;
