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

/// Copy an executable to `dst` without opening a writable file descriptor in this multi-threaded
/// test process. On Linux, another test thread calling `fork()` while `std::fs::copy` holds an
/// `O_WRONLY` descriptor to `dst` causes the child to inherit it briefly, triggering `ETXTBSY`
/// (`Text file busy`) when this thread executes `dst` right afterward.
#[allow(dead_code)]
pub fn copy_exe(src: &Path, dst: &Path) {
    fs::create_dir_all(dst.parent().unwrap()).unwrap();
    #[cfg(unix)]
    {
        use std::process::{Command, Stdio};
        let status = Command::new("cp").arg("--").arg(src).arg(dst).stdin(Stdio::null()).status().expect("cp runs");
        assert!(status.success(), "cp {} {}: {status}", src.display(), dst.display());
    }
    #[cfg(not(unix))]
    {
        fs::copy(src, dst).unwrap();
    }
}

/// Write an executable script to `dst` without opening a writable file descriptor in this
/// multi-threaded test process (prevents Linux `ETXTBSY` races across concurrent test threads).
#[allow(dead_code)]
pub fn write_exe(dst: &Path, bytes: &[u8]) {
    fs::create_dir_all(dst.parent().unwrap()).unwrap();
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("sh")
            .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "_"])
            .arg(dst)
            .stdin(Stdio::piped())
            .spawn()
            .expect("sh runs");
        child.stdin.take().unwrap().write_all(bytes).unwrap();
        let status = child.wait().unwrap();
        assert!(status.success(), "write_exe {}: {status}", dst.display());
    }
    #[cfg(not(unix))]
    {
        fs::write(dst, bytes).unwrap();
    }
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
