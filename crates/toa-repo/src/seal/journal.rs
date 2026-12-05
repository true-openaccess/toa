//! The journal: every file written and every name changed, undone in reverse order when a later
//! step fails.

use std::path::{Path, PathBuf};

use super::{changed_draft, io, shown, Stop};

/// Write a file whole: a temporary file beside it, renamed into place. A failure leaves what was
/// there as it was.
fn whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let tmp = crate::tmp::name_in(parent)?;
    let r = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    crate::tmp::done(parent);
    r
}

enum Done {
    Wrote { path: PathBuf, old: Option<Vec<u8>> },
    Renamed { from: PathBuf, to: PathBuf },
    MadeDir { path: PathBuf },
}

/// Every change made so far, to be undone when a later step fails.
#[derive(Default)]
pub(crate) struct Journal {
    done: Vec<Done>,
    /// Only compute; change nothing (`--dry-run`).
    pub(crate) dry: bool,
    /// Directories set aside, deleted once everything is done.
    pub(crate) aside: Vec<PathBuf>,
}

impl Journal {
    pub(crate) fn new(dry: bool) -> Self {
        Journal { done: Vec::new(), dry, aside: Vec::new() }
    }

    pub(crate) fn write(&mut self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if self.dry {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            if std::fs::symlink_metadata(parent).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(std::io::Error::other(format!("{} is a link: not written into", shown(parent))));
            }
            self.mkdir(parent)?;
        }
        self.write_in_existing_dir(path, bytes)
    }

    /// Write beside the draft or object, in a directory the user can reach through a link.
    pub(super) fn write_in_existing_dir(&mut self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if self.dry {
            return Ok(());
        }
        let old = match crate::fs::read_plain(path, u64::MAX) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(std::io::Error::other(format!("{}: {e}; not written", shown(path)))),
        };
        self.write_with_old(path, bytes, old)
    }

    fn write_with_old(&mut self, path: &Path, bytes: &[u8], old: Option<Vec<u8>>) -> std::io::Result<()> {
        // written beside it and renamed into place, so that a failure leaves the old file whole;
        // registered once it is in place, so that undoing touches only what was changed
        // (docs/toa-commands.md 2.8)
        whole(path, bytes)?;
        self.done.push(Done::Wrote { path: path.to_path_buf(), old });
        Ok(())
    }

    pub(super) fn replace_snapshot(&mut self, path: &Path, before: &[u8], after: &[u8]) -> Result<(), Stop> {
        if self.dry {
            return Ok(());
        }
        let draft = path.parent().expect("a draft file has a directory");
        crate::fs::check_real_dir(draft).map_err(|_| changed_draft(path))?;
        let old = crate::fs::read_plain(path, u64::MAX).map_err(|_| changed_draft(path))?;
        if old != before {
            return Err(changed_draft(path));
        }
        self.write_with_old(path, after, Some(old)).map_err(io)
    }

    /// Make a directory and those above it that are missing.
    pub(crate) fn mkdir(&mut self, path: &Path) -> std::io::Result<()> {
        if self.dry || path.as_os_str().is_empty() || crate::fs::is_real_dir(path) {
            return Ok(());
        }
        // a link or a file where a directory is to be: never followed, never written through
        // (Gemini R8-38)
        if std::fs::symlink_metadata(path).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} is there and is no directory", shown(path)),
            ));
        }
        if let Some(parent) = path.parent() {
            self.mkdir(parent)?;
        }
        self.mkdir_in_existing_dir(path)
    }

    /// Create an owned directory in a parent that already exists and may be reached through a link.
    pub(super) fn mkdir_in_existing_dir(&mut self, path: &Path) -> std::io::Result<()> {
        if !self.dry && !crate::fs::is_real_dir(path) {
            std::fs::create_dir(path)?;
            self.done.push(Done::MadeDir { path: path.to_path_buf() });
        }
        Ok(())
    }

    pub(crate) fn remove(&mut self, path: &Path) -> std::io::Result<()> {
        if self.dry {
            return Ok(());
        }
        let old = crate::fs::read_plain(path, u64::MAX)?;
        std::fs::remove_file(path)?;
        self.done.push(Done::Wrote { path: path.to_path_buf(), old: Some(old) });
        Ok(())
    }

    pub(crate) fn rename(&mut self, from: &Path, to: &Path) -> std::io::Result<()> {
        if self.dry {
            return Ok(());
        }
        if std::fs::symlink_metadata(to).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} exists already", shown(to)),
            ));
        }
        std::fs::rename(from, to)
            .map_err(|e| std::io::Error::new(e.kind(), format!("renaming {}: {e}", shown(from))))?;
        self.done.push(Done::Renamed { from: from.to_path_buf(), to: to.to_path_buf() });
        Ok(())
    }

    /// Set a directory aside under a temporary name beside it, to be deleted by [`Journal::finish`]
    /// (or put back by [`Journal::undo`]).
    pub(crate) fn set_aside(&mut self, dir: &Path) -> std::io::Result<()> {
        if self.dry {
            return Ok(());
        }
        // the one kind of temporary name, held by this run (1.2): a killed run leaves it to clean
        let parent = dir.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let to = crate::tmp::name_in(parent)?;
        if let Err(e) = self.rename(dir, &to) {
            crate::tmp::done(parent);
            return Err(e);
        }
        self.aside.push(to);
        Ok(())
    }

    /// Delete what was set aside: the point after which nothing is undone.
    pub(crate) fn finish(&mut self) -> Vec<String> {
        let mut failed = Vec::new();
        for d in std::mem::take(&mut self.aside) {
            if let Err(e) = std::fs::remove_dir_all(&d) {
                failed.push(format!("could not delete {}: {e}", shown(&d)));
            }
            crate::tmp::done(d.parent().unwrap_or(Path::new(".")));
        }
        self.done.clear();
        failed
    }

    /// Undo everything, newest first. The messages of what could not be undone.
    pub(crate) fn undo(&mut self) -> Vec<String> {
        let mut failed = Vec::new();
        while let Some(d) = self.done.pop() {
            let r = match &d {
                // put back whole too: a write in place that fails half way would cut it short
                Done::Wrote { path, old: Some(b) } => whole(path, b),
                // a file made that is gone already is undone
                Done::Wrote { path, old: None } => match std::fs::remove_file(path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    other => other,
                },
                Done::Renamed { from, to } => std::fs::rename(to, from),
                Done::MadeDir { path } => std::fs::remove_dir(path),
            };
            if let Err(e) = r {
                let what = match d {
                    Done::Wrote { path, .. } => format!("restore {}", shown(&path)),
                    Done::Renamed { from, to } => format!("rename {} back to {}", shown(&to), shown(&from)),
                    Done::MadeDir { path } => format!("remove the directory {}", shown(&path)),
                };
                failed.push(format!("could not {what}: {e}"));
            }
        }
        for d in std::mem::take(&mut self.aside) {
            crate::tmp::done(d.parent().unwrap_or(Path::new(".")));
        }
        failed
    }

    pub(crate) fn fail(&mut self, message: String) -> Stop {
        let failed = self.undo();
        for f in &failed {
            eprintln!("toa: {f}");
        }
        Stop::Io { message, restored: failed.is_empty() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The journal records a write once it is in place, and undoes a file made that is gone
    /// already (review 8, M26): a failed write is no change to take back.
    #[test]
    fn the_journal_records_what_was_done() {
        let d = std::env::temp_dir().join(format!("toa-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("toa.yaml"), b"old\n").unwrap();
        std::fs::write(d.join("blocker"), b"a file where a directory goes\n").unwrap();
        let mut j = Journal::new(false);
        assert!(j.write(&d.join("blocker/x"), b"x").is_err());
        j.write(&d.join("toa.yaml"), b"new\n").unwrap();
        j.write(&d.join("history.json"), b"{}\n").unwrap();
        std::fs::remove_file(d.join("history.json")).unwrap();
        assert!(j.undo().is_empty(), "nothing failed to be undone");
        assert_eq!(std::fs::read(d.join("toa.yaml")).unwrap(), b"old\n");
        assert_eq!(std::fs::read(d.join("blocker")).unwrap(), b"a file where a directory goes\n");
        let _ = std::fs::remove_dir_all(&d);
    }
}
