//! TOA on disk and in git.
//!
//! Every call of git goes through one interface, so that the system's `git` and a compiled-in
//! implementation can stand behind it.

pub mod assemble;
#[cfg(feature = "builtin-git")]
pub mod builtin;
pub mod compare;
pub mod derive;
pub mod fetch;
pub mod find;
pub mod fs;
pub mod git;
pub mod index;
pub mod library;
pub mod needs;
pub(crate) mod proc;
pub mod removal;
pub mod rules;
pub mod run;
pub mod rundir;
pub mod same;
pub mod seal;
pub mod tidy;
pub mod tmp;
pub mod tools;

/// The type specifications, as this crate uses them.
pub use toa_types as types;

static INTERRUPTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the user asked to stop (Ctrl-C): commands that change files check this between
/// steps, undo what they did and stop (docs/toa-commands.md 2.7).
pub fn interrupted() -> bool {
    INTERRUPTED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Note that the user asked to stop; called by the handler of Ctrl-C.
pub fn interrupt() {
    INTERRUPTED.store(true, std::sync::atomic::Ordering::SeqCst);
}
