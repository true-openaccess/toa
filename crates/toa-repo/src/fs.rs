//! Reading an object directory from disk. 0.3 limits neither the size nor the number of files of
//! an object (3.1 item 6). The directory traversals use a work list.

use std::path::Path;

use toa_core::object::{self, Verified};
use toa_core::tree;
use toa_core::Problem;

/// `dir` spelled from `root`, the root of its working directory as git gives it, so that `root`
/// is a prefix of it; `None` when `dir` is not inside `root`. The user may spell a path otherwise
/// than git does: an 8.3 short name or other letter case on Windows, or through a symbolic link
/// (macOS's `/var` is `/private/var`); comparing the two spellings as they are would find
/// nothing inside.
pub fn under(root: &Path, dir: &Path) -> Option<std::path::PathBuf> {
    let from = |rel: &Path| if rel.as_os_str().is_empty() { root.to_path_buf() } else { root.join(rel) };
    if let Ok(rel) = std::path::absolute(dir).ok()?.strip_prefix(root) {
        return Some(from(rel));
    }
    let (r, d) = (std::fs::canonicalize(root).ok()?, std::fs::canonicalize(dir).ok()?);
    d.strip_prefix(&r).ok().map(from)
}

/// Verify an object directory from its files (7.4), then check it as its type asks (`toa-types`:
/// its type file by the field definition, and its type's chapter), read as a sealed object, with no
/// other object to look at: the checks that need other objects are skipped.
pub fn verify_dir_with_type(dir: &Path) -> std::io::Result<Verified> {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let mut v = verify_dir(dir)?;
    if toa_core::problem::has_errors(&v.problems) {
        return Ok(v);
    }
    let Some(m) = v.manifest.clone() else { return Ok(v) };
    let c = read_dir(dir)?;
    let prefix = toa_core::name::prefix_of(&name).unwrap_or("");
    let tf = type_file(prefix, &c.files);
    let o = toa_types::Object { manifest: &m, type_file: tf.as_ref(), files: &c.files };
    v.problems.extend(toa_types::check(prefix, &o, &toa_types::Nothing, toa_types::Checked::Object));
    Ok(v)
}

/// The type file `<prefix>.yaml` among an object's files, read; `None` when it is not there or
/// is not written by the rules (which the common checks report).
pub fn type_file(prefix: &str, files: &[(String, Vec<u8>)]) -> Option<toa_core::manifest::Node> {
    let f = tree::type_file(prefix);
    files.iter().find(|(p, _)| *p == f).and_then(|(_, b)| toa_core::manifest::parse_as(b, &f).ok())
}

/// The members of a directory as read from disk.
#[derive(Debug, Default)]
pub struct DirContents {
    /// Files: path relative to the directory, with `/` between levels, and bytes.
    pub files: Vec<(String, Vec<u8>)>,
    pub dirs: Vec<String>,
    /// Files with the executable bit (never on Windows, which cannot say, 3.1).
    pub executable: Vec<String>,
    /// Problems met while reading: links, names that are not UTF-8.
    pub problems: Vec<Problem>,
}

/// Read every member of an object directory. Links and junctions are reported.
pub fn read_dir(dir: &Path) -> std::io::Result<DirContents> {
    let listing = list(dir)?;
    let mut out = DirContents { dirs: listing.dirs, problems: listing.problems, ..DirContents::default() };
    for (path, _, executable) in listing.files {
        let bytes = read_plain(&dir.join(&path), u64::MAX)?;
        if executable {
            out.executable.push(path.clone());
        }
        out.files.push((path, bytes));
    }
    Ok(out)
}

#[cfg(unix)]
fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(windows)]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_: &std::fs::Metadata) -> bool {
    false
}

/// The members of a directory as listed on disk, without their bytes.
#[derive(Debug, Default)]
struct Listing {
    /// Path, size, whether executable.
    files: Vec<(String, u64, bool)>,
    dirs: Vec<String>,
    problems: Vec<Problem>,
}

fn list(root: &Path) -> std::io::Result<Listing> {
    check_real_dir(root)?;
    let mut out = Listing::default();
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = pending.pop() {
        let entries =
            std::fs::read_dir(&dir).map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?;
        for e in entries {
            let e = e?;
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                out.problems.push(Problem::error("E_TREE_NAME", "3.1", &rel, "a name that is not UTF-8"));
                continue;
            };
            let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            let meta = std::fs::symlink_metadata(e.path())?;
            let ft = meta.file_type();
            if ft.is_symlink() || is_reparse_point(&meta) {
                out.problems.push(Problem::error("E_TREE_KIND", "3.1", &path, "a link has no place in an object"));
            } else if ft.is_dir() {
                out.dirs.push(path.clone());
                pending.push((e.path(), path));
            } else if ft.is_file() {
                out.files.push((path, meta.len(), is_executable(&meta)));
            } else {
                out.problems.push(Problem::error("E_TREE_KIND", "3.1", &path, "only plain files and directories"));
            }
        }
    }
    out.files.sort();
    out.dirs.sort();
    out.problems.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Require the directory itself to be real. Its user-selected parents may be links.
pub fn check_real_dir(path: &Path) -> std::io::Result<()> {
    // A trailing separator or "." must not make symlink_metadata follow the last component.
    let path = path.components().as_path();
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    if !meta.is_dir() || meta.file_type().is_symlink() || is_reparse_point(&meta) {
        return Err(std::io::Error::other(format!("{} is not a real directory", path.display())));
    }
    Ok(())
}

/// Why a file is not opened to be read: a link, not a plain file, or what the system said.
enum NotOpened {
    Link,
    NotPlain,
    Io(std::io::Error),
}

/// Open a file to read without following a link at its last part, and check what was opened by
/// its own handle, never by its path again (code review E8, codex-6): what is read is what was
/// checked, whatever is put at the path in between. On Unix a link is not opened (`O_NOFOLLOW`),
/// and a pipe or a device is opened without waiting, then refused; on Windows the link itself is
/// opened (`FILE_FLAG_OPEN_REPARSE_POINT`) and seen by its attributes. The levels above are as
/// the caller checked them.
fn open_checked(path: &Path) -> Result<(std::fs::File, std::fs::Metadata), NotOpened> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        o.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let f = match o.open(path) {
        Ok(f) => f,
        // why it was not opened, when it is a link or no plain file: else as the system says
        Err(e) => {
            return Err(match std::fs::symlink_metadata(path) {
                Ok(m) if m.file_type().is_symlink() || is_reparse_point(&m) => NotOpened::Link,
                Ok(m) if !m.is_file() => NotOpened::NotPlain,
                _ => NotOpened::Io(e),
            })
        }
    };
    let meta = f.metadata().map_err(NotOpened::Io)?;
    if meta.file_type().is_symlink() || is_reparse_point(&meta) {
        return Err(NotOpened::Link);
    }
    if !meta.is_file() {
        return Err(NotOpened::NotPlain);
    }
    Ok((f, meta))
}

/// Read a plain file of at most `max` bytes: a link is never followed (it is an error, as is
/// anything not a plain file), and the size is looked at before reading, and kept to while reading
/// (6.4, chapter 11); all of it on the file opened (code review E8).
pub fn read_plain(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let (f, meta) = open_checked(path).map_err(|w| match w {
        NotOpened::Link => std::io::Error::other(format!("{} is a link: it is not followed", path.display())),
        NotOpened::NotPlain => std::io::Error::other(format!("{} is not a plain file", path.display())),
        NotOpened::Io(e) => e,
    })?;
    if meta.len() > max {
        return Err(std::io::Error::other(format!(
            "{} is {} bytes; at most {max} are read",
            path.display(),
            meta.len()
        )));
    }
    let mut out = Vec::new();
    f.take(max.saturating_add(1)).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(std::io::Error::other(format!("{} grew while it was read", path.display())));
    }
    Ok(out)
}

/// A file of an object or a draft on this machine: `rel` below `dir`, a path of 3.1 (no `..`, not
/// absolute), no part of the way a link (6.4, chapter 11), a plain file of at most `max` bytes.
/// `Ok(None)` when it is not there; `Err` when it is there and is not read: a link, not a plain
/// file, too large, or unreadable (code review E8).
pub fn read_member(dir: &Path, rel: &str, max: u64) -> std::io::Result<Option<Vec<u8>>> {
    if let Some(why) = toa_core::tree::rel_path_problem(rel) {
        return Err(std::io::Error::other(format!("{rel}: {why}")));
    }
    let mut at = dir.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        let meta = match std::fs::symlink_metadata(&at) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if meta.file_type().is_symlink() || is_reparse_point(&meta) {
            return Err(std::io::Error::other(format!("{} is a link: it is not followed", at.display())));
        }
        if i + 1 < parts.len() && !meta.is_dir() {
            return Ok(None);
        }
    }
    read_plain(&at, max).map(Some)
}

/// Whether `path` is a directory itself, not a link to one (a junction or other reparse point
/// on Windows counts as a link).
pub fn is_real_dir(path: &Path) -> bool {
    check_real_dir(path).is_ok()
}

/// Whether `path` is a plain file itself, not a link to one.
pub fn is_real_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink() && !is_reparse_point(&m))
}

/// Open a plain file to read it as a stream: a link is never followed, and the file opened is the
/// one checked (code review E8).
pub fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    open_checked(path).map(|(f, _)| f).map_err(|w| match w {
        NotOpened::Link | NotOpened::NotPlain => {
            std::io::Error::other(format!("{} is not a plain file: a link is not followed", path.display()))
        }
        NotOpened::Io(e) => e,
    })
}

/// How much of a file is read at a time when it is hashed or searched as a stream: small enough
/// that a buffer for each file costs little (gemini-17), large enough for few reads.
pub(crate) const READ_BUFFER: usize = 64 * 1024;

/// The SHA-256 of a plain file's bytes and its SHA-256 blob id (for the cross-check hash, 2.2),
/// in one pass as a stream; a link is not followed, and a file whose length is not `size` (it
/// changed while read) gives an error.
pub fn sha256_of(path: &Path, size: u64) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    use std::io::Read;
    let mut f = open_checked(path).map(|(f, _)| f).map_err(|w| match w {
        NotOpened::Link | NotOpened::NotPlain => {
            std::io::Error::other(format!("{} is not a plain file", path.display()))
        }
        NotOpened::Io(e) => e,
    })?;
    let mut plain = toa_core::hash::Hasher::new(toa_core::hash::Algorithm::Sha256);
    let mut blob = toa_core::hash::Hasher::new(toa_core::hash::Algorithm::Sha256);
    blob.update(format!("blob {size}\0").as_bytes());
    let mut buf = vec![0u8; READ_BUFFER];
    let mut n_read: u64 = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        n_read += n as u64;
        plain.update(&buf[..n]);
        blob.update(&buf[..n]);
    }
    if n_read != size {
        return Err(std::io::Error::other(format!("{} changed while it was read", path.display())));
    }
    let e = |x: toa_core::hash::HashError| std::io::Error::other(x.to_string());
    Ok((plain.finish().map_err(e)?, blob.finish().map_err(e)?))
}

/// The git blob id (SHA-1) of a file, read as a stream: `size` is from its listing, and a file
/// whose length is not that (it changed while read) gives an error.
pub(crate) fn blob_id_of(path: &Path, size: u64) -> std::io::Result<Vec<u8>> {
    blob_ids(path, size, false).map(|(sha1, _)| sha1)
}

/// The git blob ids of a file in SHA-1 and in SHA-256, as [`blob_id_of`]: both from one reading
/// (the cross-check hash, 2.2; code review E3).
pub(crate) fn blob_ids_of(path: &Path, size: u64) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    blob_ids(path, size, true).map(|(sha1, sha256)| (sha1, sha256.unwrap_or_default()))
}

fn blob_ids(path: &Path, size: u64, sha256: bool) -> std::io::Result<(Vec<u8>, Option<Vec<u8>>)> {
    use std::io::Read;
    use toa_core::hash::{Algorithm, Hasher};
    // a link is never followed (Gemini R8-34)
    let mut f = open_plain(path)?;
    let head = format!("blob {size}\0");
    let mut h = Hasher::new(Algorithm::Sha1);
    h.update(head.as_bytes());
    let mut h2 = sha256.then(|| Hasher::new(Algorithm::Sha256));
    if let Some(h2) = &mut h2 {
        h2.update(head.as_bytes());
    }
    let mut buf = vec![0u8; READ_BUFFER];
    let mut n_read: u64 = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        n_read += n as u64;
        h.update(&buf[..n]);
        if let Some(h2) = &mut h2 {
            h2.update(&buf[..n]);
        }
    }
    if n_read != size {
        return Err(std::io::Error::other(format!("{} changed while it was read", path.display())));
    }
    let e = |x: toa_core::hash::HashError| std::io::Error::other(x.to_string());
    Ok((h.finish().map_err(e)?, h2.map(|h2| h2.finish().map_err(e)).transpose()?))
}

fn python_bytecode(path: &str) -> bool {
    path.split('/').any(|part| part == "__pycache__") || path.ends_with(".pyc") || path.ends_with(".pyo")
}

/// Verify an object directory from its files (7.4). The name is the directory's own name. Each
/// file is hashed as it is read; only the manifest and the type file are held in memory (7.6).
pub fn verify_dir(dir: &Path) -> std::io::Result<Verified> {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let mut l = list(dir)?;
    let prefix = toa_core::name::prefix_of(&name).unwrap_or("");
    let tf = toa_core::tree::type_file(prefix);
    let mut read: Vec<(String, Vec<u8>)> = Vec::new();
    let mut too_large = Vec::new();
    for (p, size, _) in &l.files {
        if p == toa_core::tree::MANIFEST || *p == tf {
            // its size first: one larger than this tool reads is not read (3.2.3 rule 1)
            if *size > toa_core::manifest::MAX_BYTES as u64 {
                too_large.push(Problem::error(
                    "E_MANIFEST_BYTES",
                    "3.2",
                    p,
                    format!("{size} bytes: larger than this tool reads ({} bytes)", toa_core::manifest::MAX_BYTES),
                ));
                continue;
            }
            read.push((p.clone(), read_plain(&dir.join(p), toa_core::manifest::MAX_BYTES as u64)?));
        }
    }
    let mut members = Vec::with_capacity(l.files.len());
    for (p, size, exe) in &l.files {
        let bytes = read.iter().find(|(x, _)| x == p).map(|(_, b)| b.as_slice());
        let (size, id) = match bytes {
            Some(b) => (b.len() as u64, toa_core::hash::blob_id(toa_core::hash::Algorithm::Sha1, b).ok()),
            None => (*size, Some(blob_id_of(&dir.join(p), *size)?)),
        };
        members.push(object::Member { path: p, size, id, executable: *exe, bytes });
    }
    let dirs: Vec<&str> = l.dirs.iter().map(String::as_str).collect();
    let mut v = object::verify_members(&name, &members, &dirs);
    if let Some(problem) = v.problems.iter_mut().find(|p| p.code == "E_NAME_MISMATCH") {
        let ignored: std::collections::BTreeSet<_> =
            crate::git::SystemGit::new().ignored_files(dir).unwrap_or_default().into_iter().collect();
        let mut paths = Vec::new();
        let mut python = false;
        for (path, _, _) in &l.files {
            let bytecode = python_bytecode(path);
            if bytecode || ignored.contains(path) {
                python |= bytecode;
                paths.push(path.as_str());
            }
        }
        if !paths.is_empty() {
            use std::fmt::Write as _;
            paths.sort_unstable();
            let _ = write!(
                problem.message,
                ". Found {} generated or Git-ignored file(s), showing up to 5: {}. \
                 Review these files and remove only unintended generated output.",
                paths.len(),
                paths[..paths.len().min(5)].join(", ")
            );
            if !ignored.is_empty() {
                problem.message.push_str(" Git ignore rules such as .gitignore can hide these files from git status.");
            }
            if python {
                problem.message.push_str(" Run analysis scripts with python -B or set PYTHONDONTWRITEBYTECODE=1.");
            }
        }
    }
    l.problems.extend(too_large);
    if !l.problems.is_empty() {
        let mut p = l.problems;
        p.append(&mut v.problems);
        v.problems = p;
        v.hash = None;
    }
    Ok(v)
}

/// [`verify_dir`] with every file read into memory, as it was done before: kept to test that
/// both give the same.
#[doc(hidden)]
pub fn verify_dir_in_memory(dir: &Path) -> std::io::Result<Verified> {
    let c = read_dir(dir)?;
    Ok(verify_contents(dir, &c))
}

/// Verify a snapshot already read from one directory.
pub fn verify_contents(dir: &Path, c: &DirContents) -> Verified {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let files: Vec<(&str, &[u8])> = c.files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let dirs: Vec<&str> = c.dirs.iter().map(String::as_str).collect();
    let exe: Vec<&str> = c.executable.iter().map(String::as_str).collect();
    let mut v = object::verify_files(name, &files, &dirs, &exe);
    if !c.problems.is_empty() {
        let mut p = c.problems.clone();
        p.append(&mut v.problems);
        v.problems = p;
        v.hash = None;
    }
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn bytecode_matches_exact_path_components_or_extensions() {
        for path in ["sub/__pycache__/module", "module.pyc", "sub/module.pyo"] {
            assert!(super::python_bytecode(path));
        }
        for path in ["__pycache__backup/a", "module.py", "module.pyc.txt"] {
            assert!(!super::python_bytecode(path));
        }
    }

    /// A file below a directory read without following a link on the way (code review E8): a
    /// directory on the way that is a link (a junction on Windows) and a file that is a link are
    /// refused; a file that is not there is `None`.
    #[test]
    fn a_member_read_without_links() {
        let base = std::env::temp_dir().join(format!("toa-fs-member-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (dir, elsewhere) = (base.join("obj"), base.join("elsewhere"));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(dir.join("sub/a.txt"), b"a").unwrap();
        std::fs::write(elsewhere.join("b.txt"), b"b").unwrap();
        assert_eq!(read_member(&dir, "sub/a.txt", 10).unwrap(), Some(b"a".to_vec()));
        assert_eq!(read_member(&dir, "sub/none.txt", 10).unwrap(), None);
        assert_eq!(read_member(&dir, "none/a.txt", 10).unwrap(), None);
        assert!(read_member(&dir, "../elsewhere/b.txt", 10).is_err(), "out of the directory");
        assert!(read_member(&dir, "sub/a.txt", 0).is_err(), "too large");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, dir.join("linked")).unwrap();
        #[cfg(windows)]
        {
            let o = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(dir.join("linked"))
                .arg(&elsewhere)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
        let e = read_member(&dir, "linked/b.txt", 10).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e}");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(elsewhere.join("b.txt"), dir.join("sub/c.txt")).unwrap();
            assert!(read_member(&dir, "sub/c.txt", 10).unwrap_err().to_string().contains("is a link"));
        }
        let _ = std::fs::remove_dir_all(&base);
    }
    use super::*;

    /// An entry file larger than this tool reads is not read: said by its size (3.2.3 rule 1).
    /// A link is never read through.
    #[test]
    fn sizes_first_and_no_links() {
        let d = std::env::temp_dir().join(format!("toa-fs-size-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let o = d.join("ifc_0000000000000000000000000000000000000000");
        std::fs::create_dir_all(&o).unwrap();
        let big = vec![b'#'; toa_core::manifest::MAX_BYTES + 1];
        std::fs::write(o.join("toa.yaml"), &big).unwrap();
        let v = verify_dir(&o).unwrap();
        assert!(v.problems.iter().any(|p| p.code == "E_MANIFEST_BYTES"), "{:?}", v.problems);
        assert!(read_plain(&o.join("toa.yaml"), 10).unwrap_err().to_string().contains("at most 10"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
