//! Temporary files in the directory being written (docs/toa-commands.md 1.2).
//!
//! A command that writes objects, drafts or run directories makes its temporary entries in the
//! target directory, named `.toa-tmp-<run>-<n>`: never an object name nor a draft name, and on the
//! same file system, so that the finished directory is renamed into place in one step. While it
//! works, the process holds a lock on the file `.toa-tmp-<run>.lock` there. A process killed in
//! between leaves its entries; the next command that writes in that directory tries the lock, and
//! only when it gets it does it remove what is left: never what another process is still writing.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// The prefix of every temporary entry.
pub const PREFIX: &str = ".toa-tmp-";

/// The id of this run: the process and the time it started.
fn run_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        format!("{}-{:x}", std::process::id(), t & 0xffff_ffff_ffff)
    })
}

/// The locks this run holds, by directory, with how many entries there are not done yet.
fn locks() -> &'static Mutex<BTreeMap<PathBuf, (File, usize)>> {
    static L: OnceLock<Mutex<BTreeMap<PathBuf, (File, usize)>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(BTreeMap::new()))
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
pub fn create_private_dir(p: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(p)
}

/// Take this run's lock in `dir` (once), cleaning up what killed runs left there first, and count
/// one more entry not done.
fn hold(dir: &Path) -> std::io::Result<()> {
    let mut l = locks().lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, n)) = l.get_mut(&key(dir)) {
        *n += 1;
        return Ok(());
    }
    clean(dir);
    // made new, then locked; a cleaner that took the free lock in between and removed the file
    // leaves this lock on no name: it is seen, and made again (Codex R7-34)
    let at = lock_path(dir, run_id());
    for _ in 0..3 {
        let f = create_private(&at)?;
        if let Err(e) = f.try_lock() {
            drop(f);
            let _ = std::fs::remove_file(&at);
            return Err(std::io::Error::other(format!("cannot lock {}: {e}", at.display())));
        }
        if std::fs::symlink_metadata(&at).is_ok() {
            l.insert(key(dir), (f, 1));
            return Ok(());
        }
    }
    Err(std::io::Error::other(format!("cannot keep the lock {}: it is removed as it is made", at.display())))
}

/// A fresh name for a temporary entry in `dir`, with this run's lock held there. The entry itself
/// is made by the caller, who calls [`done`] once it is renamed into place or removed.
pub fn name_in(dir: &Path) -> std::io::Result<PathBuf> {
    static N: AtomicU64 = AtomicU64::new(0);
    hold(dir)?;
    Ok(dir.join(format!("{PREFIX}{}-{}", run_id(), N.fetch_add(1, Ordering::SeqCst))))
}

/// One entry of [`name_in`] in `dir` is done: renamed into place or removed. When it was the last
/// one, the lock there is given up and its file removed.
pub fn done(dir: &Path) {
    let mut l = locks().lock().unwrap_or_else(|e| e.into_inner());
    let last = match l.get_mut(&key(dir)) {
        Some((_, n)) => {
            *n = n.saturating_sub(1);
            *n == 0
        }
        None => false,
    };
    if last {
        if let Some((f, _)) = l.remove(&key(dir)) {
            drop(f);
            let _ = std::fs::remove_file(lock_path(dir, run_id()));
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

/// The leftovers of killed runs in `dir`: entries whose run holds no lock any more.
pub fn leftovers(dir: &Path) -> Vec<PathBuf> {
    leftovers_held(dir).0
}

/// As [`leftovers`], and the locks of the ended runs, taken and held for the caller.
fn leftovers_held(dir: &Path) -> (Vec<PathBuf>, Vec<File>) {
    let mut held: Vec<File> = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return (Vec::new(), held) };
    let mut alive: BTreeMap<String, bool> = BTreeMap::new();
    let mut out = Vec::new();
    let mut entries: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.path())))
        .filter(|(n, _)| n.starts_with(PREFIX))
        .collect();
    entries.sort();
    for (n, p) in entries {
        let Some(run) = run_of(&n) else {
            out.push(p);
            continue;
        };
        if run == run_id() {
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
    (out, held)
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
    let (paths, held) = leftovers_held(dir);
    for p in paths {
        remove(&p);
    }
    drop(held);
}

/// Give up every lock of this run and remove the lock files; called once the command is done.
pub fn release_all() {
    let mut l = locks().lock().unwrap_or_else(|e| e.into_inner());
    for (dir, (f, _)) in std::mem::take(&mut *l) {
        drop(f);
        let _ = std::fs::remove_file(lock_path(&dir, run_id()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        release_all();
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
        release_all();
        let _ = std::fs::remove_dir_all(&base);
    }
}
