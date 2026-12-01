//! Scratch directories owned by tests. Keep a failing test's files for inspection.

use std::fs;
use std::io::ErrorKind;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug)]
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(suite: &str, label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::path::absolute(std::env::temp_dir()).expect("the test temporary directory");
        loop {
            let index = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("{suite}-{label}-{}-{index}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create test scratch directory {}: {e}", dir.display()),
            }
        }
    }
}

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("test scratch retained at {}", self.0.display());
        } else if let Err(e) = remove_scratch(&self.0) {
            if e.kind() != ErrorKind::NotFound {
                panic!("cannot clean test scratch directory {}: {e}", self.0.display());
            }
        }
    }
}

fn remove_scratch(path: &Path) -> std::io::Result<()> {
    // Git can leave read-only pack and loose object files in a test repository.
    #[cfg(windows)]
    clear_readonly(path)?;
    fs::remove_dir_all(path)
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false, reason = "Windows clears only the read-only attribute")]
fn clear_readonly(path: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    let info = fs::symlink_metadata(path)?;
    if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Ok(());
    }
    let mut permissions = info.permissions();
    if permissions.readonly() {
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)?;
    }
    if info.is_dir() {
        for entry in fs::read_dir(path)? {
            clear_readonly(&entry?.path())?;
        }
    }
    Ok(())
}
