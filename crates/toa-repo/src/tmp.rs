//! Temporary files in the directory being written (docs/toa-commands.md 1.2).
//!
//! A command that writes objects, drafts or run directories makes its temporary entries in the
//! target directory, named `.toa-tmp-<run>-<n>`: never an object name nor a draft name, and on the
//! same file system, so that the finished directory is renamed into place in one step. While it
//! works, the process holds a lock on the file `.toa-tmp-<run>.lock` there. A process killed in
//! between leaves its entries; the next command that writes in that directory tries the lock, and
//! only when it gets it does it remove what is left: never what another process is still writing.
//!
//! `<run>` is the process, the time it started and how many times it took a lock in a directory
//! before: a lock given up is never named again, so another process that took the given-up lock as
//! a leftover's and removes its name never removes a lock this process holds later (code review
//! E6). A lock file is removed before it is given up, so nothing opens it in between.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// The prefix of every temporary entry.
pub(crate) const PREFIX: &str = ".toa-tmp-";

/// The id of this run: the process and the time it started.
fn run_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        format!("{}-{:x}", std::process::id(), t & 0xffff_ffff_ffff)
    })
}

/// A lock this run holds in a directory: its file, the name of the run it gives the entries
/// there, and how many entries there are not done yet.
struct Held {
    file: File,
    run: String,
    entries: usize,
}

/// The locks this run holds, by directory.
fn locks() -> &'static Mutex<BTreeMap<PathBuf, Held>> {
    static L: OnceLock<Mutex<BTreeMap<PathBuf, Held>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// A run name never given before by this process: its id and a count.
fn fresh_run() -> String {
    static K: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", run_id(), K.fetch_add(1, Ordering::SeqCst))
}

/// Whether a run name is this process's.
fn is_this_run(run: &str) -> bool {
    run == run_id() || run.strip_prefix(run_id()).is_some_and(|r| r.starts_with('-'))
}

fn lock_path(dir: &Path, run: &str) -> PathBuf {
    dir.join(format!("{PREFIX}{run}.lock"))
}

/// The key of a directory among the locks: the same directory however it is written.
fn key(dir: &Path) -> PathBuf {
    std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf())
}

/// A new file only this user can read and write (0600 on Unix); an error when it is there.
fn create_private(p: &Path) -> std::io::Result<File> {
    let mut o = File::options();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(p)
}

/// A new directory only this user can enter (0700 on Unix): a temporary directory in the system's
/// temporary directory holds copies of drafts not yet public (chapter 11).
#[cfg_attr(not(unix), allow(unused_mut))]
pub(crate) fn create_private_dir(p: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(p)
}

/// Take a lock of this run in `dir` (once), cleaning up what killed runs left there first, and
/// count one more entry not done. The name of the run its entries take.
fn hold(dir: &Path) -> std::io::Result<String> {
    let mut l = locks().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = l.get_mut(&key(dir)) {
        h.entries += 1;
        return Ok(h.run.clone());
    }
    clean(dir);
    // made new under a name never used, then locked. Another process that opened it in between
    // and took it as a leftover's removes it: this one is left alone (never removed here, it is
    // the other's now), and another name is tried. One that took it and removed the file leaves
    // this lock on no name: it is seen, and made again (Codex R7-34)
    let mut last = None;
    for _ in 0..3 {
        let run = fresh_run();
        let at = lock_path(dir, &run);
        let file = create_private(&at)?;
        if let Err(e) = file.try_lock() {
            last = Some(format!("cannot lock {}: {e}", at.display()));
            continue;
        }
        if std::fs::symlink_metadata(&at).is_ok() {
            l.insert(key(dir), Held { file, run: run.clone(), entries: 1 });
            return Ok(run);
        }
        last = Some(format!("cannot keep the lock {}: it is removed as it is made", at.display()));
    }
    Err(std::io::Error::other(last.unwrap_or_default()))
}

/// A fresh name for a temporary entry in `dir`, with this run's lock held there. The entry itself
/// is made by the caller, who calls [`done`] once it is renamed into place or removed.
pub fn name_in(dir: &Path) -> std::io::Result<PathBuf> {
    static N: AtomicU64 = AtomicU64::new(0);
    let run = hold(dir)?;
    Ok(dir.join(format!("{PREFIX}{run}-{}", N.fetch_add(1, Ordering::SeqCst))))
}

/// Give up a lock: its file removed first, while it is still held, so that no other process opens
/// it in between and takes it as a leftover's; then unlocked.
fn give_up(dir: &Path, h: Held) {
    let _ = std::fs::remove_file(lock_path(dir, &h.run));
    drop(h.file);
}

/// One entry of [`name_in`] in `dir` is done: renamed into place or removed. When it was the last
/// one, the lock there is given up and its file removed.
pub fn done(dir: &Path) {
    let mut l = locks().lock().unwrap_or_else(|e| e.into_inner());
    let last = match l.get_mut(&key(dir)) {
        Some(h) => {
            h.entries = h.entries.saturating_sub(1);
            h.entries == 0
        }
        None => false,
    };
    if last {
        if let Some(h) = l.remove(&key(dir)) {
            give_up(dir, h);
        }
    }
}

/// A temporary directory in `dir`, removed when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new_in(dir: &Path) -> std::io::Result<TempDir> {
        let p = name_in(dir)?;
        if let Err(e) = create_private_dir(&p) {
            done(dir);
            return Err(e);
        }
        Ok(TempDir(p))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove(&self.0);
        if let Some(parent) = self.0.parent() {
            done(parent);
        }
    }
}

/// The run an entry belongs to: `.toa-tmp-<run>-<n>` or `.toa-tmp-<run>.lock`.
fn run_of(name: &str) -> Option<&str> {
    let rest = name.strip_prefix(PREFIX)?;
    if let Some(r) = rest.strip_suffix(".lock") {
        return Some(r);
    }
    let (run, _) = rest.rsplit_once('-')?;
    Some(run)
}

/// The leftovers of killed runs in `dir`: entries whose run holds no lock any more. A directory
/// that cannot be read has none here, and an entry of it that cannot be read is passed over: the
/// others are still said and removed (`toa verify`, cleaning up; codex-t6).
/// [`leftovers_checked`] says why instead.
pub fn leftovers(dir: &Path) -> Vec<PathBuf> {
    leftovers_held(dir, false).map(|(l, _)| l).unwrap_or_default()
}

/// As [`leftovers`], for a caller that must not take a directory it cannot read for one with
/// none (codex-s9): `dir` not there has none; any other error reading it, or an entry of it, is
/// the error. Only the index, putting back what a killed run left, reads this way.
pub(crate) fn leftovers_checked(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    match leftovers_held(dir, true) {
        Ok((l, _)) => Ok(l),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !dir.exists() => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// The entries of `dir` read whose names are temporary, by name: one that cannot be read is
/// passed over, or with `strict` is the error.
fn temporary_entries(
    entries: impl Iterator<Item = std::io::Result<(std::ffi::OsString, PathBuf)>>,
    strict: bool,
) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for e in entries {
        let (n, p) = match e {
            Ok(x) => x,
            Err(e) if strict => return Err(e),
            Err(_) => continue,
        };
        if let Some(n) = n.to_str().filter(|n| n.starts_with(PREFIX)) {
            out.push((n.to_string(), p));
        }
    }
    out.sort();
    Ok(out)
}

/// As [`leftovers`], and the locks of the ended runs, taken and held for the caller; `strict`
/// as [`temporary_entries`] reads.
fn leftovers_held(dir: &Path, strict: bool) -> std::io::Result<(Vec<PathBuf>, Vec<File>)> {
    let mut held: Vec<File> = Vec::new();
    let rd = std::fs::read_dir(dir)?;
    let mut alive: BTreeMap<String, bool> = BTreeMap::new();
    let mut out = Vec::new();
    let entries = temporary_entries(rd.map(|e| e.map(|e| (e.file_name(), e.path()))), strict)?;
    for (n, p) in entries {
        let Some(run) = run_of(&n) else {
            out.push(p);
            continue;
        };
        if is_this_run(run) {
            continue;
        }
        let live = *alive.entry(run.to_string()).or_insert_with(|| {
            match File::options().read(true).write(true).open(lock_path(dir, run)) {
                // the lock is free: its run has ended; it is kept taken while its entries go
                Ok(f) => {
                    if f.try_lock().is_ok() {
                        held.push(f);
                        false
                    } else {
                        true
                    }
                }
                // no lock file: its run ended; one that cannot be opened (another user's) is taken
                // as alive, never removed
                Err(e) => e.kind() != std::io::ErrorKind::NotFound,
            }
        });
        if !live {
            out.push(p);
        }
    }
    Ok((out, held))
}

/// Remove an entry without following a link: a link is removed itself, never what it points to.
fn remove(p: &Path) {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => {
            let _ = std::fs::remove_dir_all(p);
        }
        Ok(_) => {
            let _ = std::fs::remove_file(p).or_else(|_| std::fs::remove_dir(p));
        }
        Err(_) => {}
    }
}

/// Remove the leftovers of killed runs in `dir`, holding the lock of each such run meanwhile, so
/// that the removing and a new taking of a lock never cross (Codex R7-34).
pub fn clean(dir: &Path) {
    let Ok((paths, held)) = leftovers_held(dir, false) else { return };
    for p in paths {
        remove(&p);
    }
    drop(held);
}

/// Give up every lock of this run and remove the lock files; called once the command is done.
pub fn release_all() {
    let mut l = locks().lock().unwrap_or_else(|e| e.into_inner());
    for (dir, h) in std::mem::take(&mut *l) {
        give_up(&dir, h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry of a directory that cannot be read, between two that can (codex-t6): passed
    /// over for `toa verify` and cleaning up, the others kept; the error for the index.
    #[test]
    fn an_entry_not_read_among_others() {
        let read = || {
            vec![
                Ok((std::ffi::OsString::from(".toa-tmp-1-dead-0"), PathBuf::from("a"))),
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
                Ok((std::ffi::OsString::from(".toa-tmp-2-dead-0"), PathBuf::from("b"))),
                Ok((std::ffi::OsString::from("other"), PathBuf::from("c"))),
            ]
            .into_iter()
        };
        let names: Vec<String> = temporary_entries(read(), false).unwrap().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, [".toa-tmp-1-dead-0", ".toa-tmp-2-dead-0"]);
        assert!(temporary_entries(read(), true).is_err());
    }

    #[test]
    fn what_a_killed_run_left_is_cleaned() {
        let base = std::env::temp_dir().join(format!("toa-tmp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // a run that is gone: its entry, and its lock file that nobody holds
        std::fs::create_dir(base.join(".toa-tmp-1-dead-0")).unwrap();
        std::fs::write(base.join(".toa-tmp-1-dead.lock"), b"").unwrap();
        // a run that is alive: its lock is held
        let held = File::create(base.join(".toa-tmp-2-live.lock")).unwrap();
        held.try_lock().unwrap();
        std::fs::create_dir(base.join(".toa-tmp-2-live-0")).unwrap();
        let left = leftovers(&base);
        let names: Vec<String> = left.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, [".toa-tmp-1-dead-0", ".toa-tmp-1-dead.lock"]);
        let t = TempDir::new_in(&base).unwrap();
        assert!(!base.join(".toa-tmp-1-dead-0").exists());
        assert!(base.join(".toa-tmp-2-live-0").exists());
        drop(t);
        drop(held);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The race of code review E6 (gemini-1), step by step: another run opens this run's lock file
    /// to see whether the run is over; this run gives the lock up; the other takes it, so the run
    /// is over for it; this run writes in the directory again; the other removes the lock file it
    /// took. The lock this run holds now must still have its name, or a third run finds no lock
    /// for the entry this run is writing, and removes it as left over.
    #[test]
    fn a_lock_given_up_is_never_named_again() {
        let base = std::env::temp_dir().join(format!("toa-tmp-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let locks = || -> Vec<PathBuf> {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&base)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "lock"))
                .collect();
            v.sort();
            v
        };
        let _first = name_in(&base).unwrap();
        let taken = locks();
        assert_eq!(taken.len(), 1, "{taken:?}");
        let other = File::options().read(true).write(true).open(&taken[0]).unwrap();
        done(&base);
        let _ = other.try_lock();
        let second = name_in(&base).unwrap();
        create_private_dir(&second).unwrap();
        let _ = std::fs::remove_file(&taken[0]);
        drop(other);
        let now = locks();
        assert_eq!(now.len(), 1, "the lock held now keeps its name: {now:?}");
        assert!(!leftovers_held(&base, false).unwrap().0.contains(&second));
        remove(&second);
        done(&base);
        assert!(locks().is_empty(), "given up and removed");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A link left with a temporary name is removed itself; what it points to is not touched.
    #[test]
    fn cleaning_follows_no_link() {
        let base = std::env::temp_dir().join(format!("toa-tmp-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let target = base.join("precious");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("keep.txt"), b"keep").unwrap();
        let link = base.join(".toa-tmp-1-dead-0");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(windows)]
        {
            // a junction needs no privilege
            let o = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
        clean(&base);
        assert!(std::fs::symlink_metadata(&link).is_err(), "the link is removed");
        assert_eq!(std::fs::read(target.join("keep.txt")).unwrap(), b"keep");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// On a shared machine: the temporary directory is this user's alone, and a lock file another
    /// user's run holds, which cannot be opened, counts as alive.
    #[cfg(unix)]
    #[test]
    fn private_and_careful_with_others() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("toa-tmp-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let t = TempDir::new_in(&base).unwrap();
        assert_eq!(std::fs::metadata(t.path()).unwrap().permissions().mode() & 0o777, 0o700);
        drop(t);
        std::fs::create_dir(base.join(".toa-tmp-3-other-0")).unwrap();
        let lock = base.join(".toa-tmp-3-other.lock");
        std::fs::write(&lock, b"").unwrap();
        std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o000)).unwrap();
        // root opens anything: then the test says nothing
        if std::fs::File::options().read(true).write(true).open(&lock).is_err() {
            assert!(leftovers(&base).is_empty(), "{:?}", leftovers(&base));
        }
        std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o600)).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }
}
