//! File system boundaries of a library read in place.
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use toa_core::name;
use toa_repo::{fs as files, tmp};

use super::Result;

pub fn leaf(path: &Path) -> &str {
    path.file_name().and_then(|s| s.to_str()).unwrap_or("")
}

fn safe(path: &Path) -> Result<()> {
    if path.components().any(|c| matches!(c,Component::Normal(n) if n.to_string_lossy().starts_with('.'))) {
        return Err(format!("{}: hidden paths cannot be opened in a library", path.display()));
    }
    if path.parent().is_none() || std::env::home_dir().and_then(|p| p.canonicalize().ok()).as_deref() == Some(path) {
        return Err(format!("{}: cannot expose a filesystem root or home directory", path.display()));
    }
    Ok(())
}

pub fn directory(path: &Path) -> Result<PathBuf> {
    let real = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
    safe(&real)?;
    Ok(real)
}

pub fn relative(base: &Path, path: &Path) -> Result<String> {
    let common = base
        .ancestors()
        .find(|p| path.starts_with(p))
        .ok_or_else(|| format!("{} and {} have no common root", base.display(), path.display()))?;
    if path == common {
        return Err(format!("{}: an RNL directory must name a folder below the common ancestor", path.display()));
    }
    let mut parts = vec![".."; base.strip_prefix(common).unwrap().components().count()];
    for part in path.strip_prefix(common).unwrap().iter() {
        let s = part.to_str().ok_or("paths must be UTF-8")?;
        if s.starts_with('.') || s.contains(['\\', ':']) || s.chars().any(char::is_control) {
            return Err(format!("invalid RNL path component {s:?}"));
        }
        parts.push(s);
    }
    Ok(parts.join("/"))
}

#[cfg(windows)]
fn multiple_links(file: &fs::File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the open file owns the handle and the output is a writable structure.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks > 1)
}

#[cfg(unix)]
fn multiple_links(file: &fs::File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink() > 1)
}

pub fn check_file(path: &Path) -> Result<()> {
    let file = files::open_plain(path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(target_os = "wasi")]
    drop(file);
    #[cfg(any(unix, windows))]
    if multiple_links(&file).map_err(|e| e.to_string())? {
        return Err(format!("{}: cannot establish the origin of a hard link", path.display()));
    }
    Ok(())
}

pub fn member(dir: &Path, rel: &str) -> Result<String> {
    let bytes = files::read_member(dir, rel, super::MAX_BYTES as u64)
        .map_err(|e| format!("{}: {e}", dir.join(rel).display()))?
        .ok_or_else(|| format!("{}: missing file", dir.join(rel).display()))?;
    check_file(&dir.join(rel))?;
    String::from_utf8(bytes).map_err(|e| format!("{}: {e}", dir.join(rel).display()))
}

/// Decide where the manifest will live before computing any relative paths.
/// Resolve the existing prefix even in a dry run, without creating a directory.
pub fn output(path: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let mut parent = path.parent().ok_or("missing output directory")?;
    let mut missing = Vec::new();
    while !parent.try_exists().map_err(|e| e.to_string())? {
        missing.push(parent.file_name().ok_or("invalid output directory")?);
        parent = parent.parent().ok_or("missing output directory")?;
    }
    if !parent.is_dir() {
        return Err(format!("{} is not a directory", parent.display()));
    }
    let mut base = parent.canonicalize().map_err(|e| e.to_string())?;
    base.extend(missing.into_iter().rev());
    safe(&base)?;
    if base
        .ancestors()
        .any(|p| name::is_object_name(leaf(p)) || name::is_draft_name(leaf(p)) || p.join("toa.yaml").is_file())
    {
        return Err(format!("{}: cannot write inside a TOA object or draft", base.display()));
    }
    let file = leaf(&path);
    let lower = file.to_ascii_lowercase();
    if file.is_empty() || lower.ends_with(".source.jsonl") || matches!(lower.as_str(), "library.yaml" | "toa.yaml") {
        return Err(format!("{}: expected a separate manifest file", path.display()));
    }
    let dest = base.join(file);
    if fs::symlink_metadata(&dest).is_ok() {
        // A shared RNL package can live outside every object directory.
        // Protect its source even if its referencing record is malformed.
        if lower.ends_with(".rnl") {
            return Err(format!("cannot overwrite RNL source {}", dest.display()));
        }
        check_file(&dest)?;
    }
    Ok(dest)
}

pub fn write(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = dest.parent().unwrap();
    fs::create_dir_all(dir)?;
    let temp = tmp::name_in(dir)?;
    let mut file = match fs::File::create_new(&temp) {
        Ok(file) => file,
        Err(error) => {
            tmp::done(dir);
            return Err(error);
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if toa_repo::interrupted() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        fs::rename(&temp, dest)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    tmp::done(dir);
    result
}

/// Give duplicate drafts a portable namespace independent of the output path.
/// Grow only the suffixes that are still ambiguous.
pub fn namespaces<'a>(
    objects: impl Iterator<Item = &'a PathBuf>,
) -> Result<std::collections::BTreeMap<PathBuf, String>> {
    use std::collections::BTreeMap;
    let mut names: BTreeMap<_, _> = objects.map(|p| (p.clone(), leaf(p).to_owned())).collect();
    let mut n = 1;
    loop {
        let mut counts = BTreeMap::new();
        for key in names.values() {
            *counts.entry(key.clone()).or_insert(0) += 1;
        }
        let mut changed = false;
        for (p, key) in &mut names {
            if counts[key] > 1 {
                let parent = p.ancestors().nth(n).ok_or("ambiguous object directories")?;
                let name = leaf(parent);
                if name.is_empty() || name.contains([':', '\\']) {
                    return Err(format!("cannot disambiguate {key}"));
                }
                *key = format!("{name}/{key}");
                changed = true;
            }
        }
        if !changed {
            return Ok(names);
        }
        n += 1;
    }
}
