//! Reading an object directory from disk. 0.2 limits neither the size nor the number of files of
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

/// Verify an object directory from its files (7.4), then check what its type specification asks
/// (`toa-types`), with no other object to look at: the checks that need other objects are skipped.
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
    v.problems.extend(toa_types::check(prefix, &o, &toa_types::Nothing));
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

/// Read a plain file of at most `max` bytes: a link is never followed (it is an error, as is
/// anything not a plain file), and the size is looked at before reading, and kept to while reading
/// (6.4, chapter 11).
pub fn read_plain(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || is_reparse_point(&meta) {
        return Err(std::io::Error::other(format!("{} is a link: it is not followed", path.display())));
    }
    if !meta.is_file() {
        return Err(std::io::Error::other(format!("{} is not a plain file", path.display())));
    }
    if meta.len() > max {
        return Err(std::io::Error::other(format!(
            "{} is {} bytes; at most {max} are read",
            path.display(),
            meta.len()
        )));
    }
    let mut out = Vec::new();
    std::fs::File::open(path)?.take(max.saturating_add(1)).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(std::io::Error::other(format!("{} grew while it was read", path.display())));
    }
    Ok(out)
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

/// Open a plain file to read it as a stream: a link is never followed.
pub fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || is_reparse_point(&meta) || !meta.is_file() {
        return Err(std::io::Error::other(format!("{} is not a plain file: a link is not followed", path.display())));
    }
    std::fs::File::open(path)
}

/// The SHA-256 of a plain file's bytes and its SHA-256 blob id (for the cross-check hash, 2.2),
/// in one pass as a stream; a link is not followed, and a file whose length is not `size` (it
/// changed while read) gives an error.
pub fn sha256_of(path: &Path, size: u64) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || is_reparse_point(&meta) || !meta.is_file() {
        return Err(std::io::Error::other(format!("{} is not a plain file", path.display())));
    }
    let mut f = std::fs::File::open(path)?;
    let mut plain = toa_core::hash::Hasher::new(toa_core::hash::Algorithm::Sha256);
    let mut blob = toa_core::hash::Hasher::new(toa_core::hash::Algorithm::Sha256);
    blob.update(format!("blob {size}\0").as_bytes());
    let mut buf = vec![0u8; 1 << 20];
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
pub fn blob_id_of(path: &Path, size: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    // a link is never followed (Gemini R8-34)
    let mut f = open_plain(path)?;
    let mut h = toa_core::hash::Hasher::new(toa_core::hash::Algorithm::Sha1);
    h.update(format!("blob {size}\0").as_bytes());
    let mut buf = vec![0u8; 1 << 20];
    let mut n_read: u64 = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        n_read += n as u64;
        h.update(&buf[..n]);
    }
    if n_read != size {
        return Err(std::io::Error::other(format!("{} changed while it was read", path.display())));
    }
    h.finish().map_err(|e| std::io::Error::other(e.to_string()))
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
