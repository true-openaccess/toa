use std::collections::VecDeque;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(super) fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !matches!(
            name,
            "and"
                | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "load"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "try"
                | "while"
                | "with"
                | "yield"
                | "False"
                | "None"
                | "True"
        )
}

pub(in crate::layout) fn slot_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub(super) fn private_path(path: &str) -> bool {
    path.split('/').any(|part| part.starts_with('_'))
}

fn git_dir(part: &str) -> bool {
    part.eq_ignore_ascii_case(".git")
}

fn drive_prefixed(path: &str) -> bool {
    matches!(path.as_bytes(), [a, b':', ..] if a.is_ascii_alphabetic())
}

fn normalize(path: &str, base: &str, parents: bool) -> Option<String> {
    if path.is_empty() || path.contains(['\\', '\0']) || drive_prefixed(path) {
        return None;
    }
    let mut parts: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" => return None,
            "." => (),
            ".." if parents => {
                parts.pop()?;
            }
            ".." => return None,
            _ if git_dir(part) || drive_prefixed(part) => return None,
            _ => parts.push(part),
        }
    }
    (!parts.is_empty() && !path.ends_with("/.")).then(|| parts.join("/"))
}

pub(in crate::layout) fn file(path: &str) -> Option<String> {
    path.ends_with(".lyk").then(|| normalize(path, "", false)).flatten()
}

pub(super) fn gds_search_path(path: &str) -> Option<String> {
    normalize(path, "", true)
}

pub(super) fn gds_local_path(path: &str, caller: &str) -> Option<String> {
    let parent = caller.rsplit_once('/').map_or("", |(dir, _)| dir);
    normalize(path, parent, true)
}

pub(super) fn request(path: &str, caller_file: Option<&str>) -> Option<String> {
    if !path.ends_with(".lyk") {
        return None;
    }
    if let Some(rest) = path.strip_prefix('@') {
        let (slot, rel) = rest.split_once('/')?;
        return slot_name(slot).then_some(()).and_then(|()| file(rel)).map(|rel| format!("@{slot}/{rel}"));
    }
    let dir = caller_file.and_then(|f| f.rsplit_once('/')).map_or("", |(dir, _)| dir);
    normalize(path, dir, true).map(|path| format!("./{path}"))
}

fn path_tail<'a>(target: &'a Path, root: &Path) -> Option<&'a Path> {
    if let Ok(tail) = target.strip_prefix(root) {
        return Some(tail);
    }
    // Windows canonicalize returns a verbatim path, while an absolute symlink can use a DOS path.
    #[cfg(windows)]
    {
        let real = root.to_str()?;
        let plain = if let Some(unc) = real.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else {
            real.strip_prefix(r"\\?\")?.to_owned()
        };
        target.strip_prefix(plain).ok()
    }
    #[cfg(not(windows))]
    None
}

pub(super) fn physical(root: &Path, rel: &str) -> Result<PathBuf, String> {
    candidate(root, rel)?.ok_or_else(|| format!("{} / {rel}: file not found", root.display()))
}

// Only a missing component permits trying a different authorized root.
// A link or path violation must never be treated as a search miss.
pub(crate) fn candidate(root: &Path, rel: &str) -> Result<Option<PathBuf>, String> {
    let error = |problem: &str| format!("{} / {rel}: {problem}", root.display());
    let mut pending: VecDeque<_> = Path::new(rel).components().map(|c| c.as_os_str().to_owned()).collect();
    let mut current = root.to_owned();
    // Number of trailing components outside the outermost unresolved link target.
    let mut link_tail = None;
    let mut links = 0;
    while let Some(part) = pending.pop_front() {
        if link_tail == Some(pending.len() + 1) {
            link_tail = None;
        }
        if part == ".." {
            if current == root {
                return Err(error("symbolic link escapes its root"));
            }
            current.pop();
            continue;
        }
        if part == "." {
            continue;
        }
        if git_dir(&part.to_string_lossy()) {
            return Err(error("path crosses a .git directory"));
        }
        // Reject special path components (such as drive-relative Windows paths).
        if !matches!(Path::new(&part).components().next(), Some(Component::Normal(_))) {
            return Err(error("invalid path component"));
        }
        let next = current.join(part);
        let metadata = match fs::symlink_metadata(&next) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return if link_tail.is_some() { Err(error("dangling symbolic link")) } else { Ok(None) }
            }
            Err(e) => return Err(error(&e.to_string())),
        };
        if metadata.is_symlink() {
            link_tail.get_or_insert(pending.len());
            links += 1;
            if links > 64 {
                return Err(error("symbolic link cycle or too many symbolic links"));
            }
            let target = fs::read_link(&next).map_err(|e| error(&e.to_string()))?;
            let tail = if target.is_absolute() {
                root.clone_into(&mut current);
                path_tail(&target, root).ok_or_else(|| error("symbolic link escapes its root"))?
            } else {
                &target
            };
            for part in tail.components().rev() {
                pending.push_front(part.as_os_str().to_owned());
            }
        } else {
            if !pending.is_empty() && !metadata.is_dir() {
                return Err(error("a path component is not a directory"));
            }
            if metadata.is_dir() && !toa_repo::fs::is_real_dir(&next) {
                return Err(error("unexpected directory reparse point"));
            }
            current = next;
        }
    }
    let actual = current.canonicalize().map_err(|e| error(&e.to_string()))?;
    let tail = actual.strip_prefix(root).map_err(|_| error("path escapes its root"))?;
    if tail.components().any(|part| git_dir(&part.as_os_str().to_string_lossy())) {
        return Err(error("path crosses a .git directory"));
    }
    if !actual.is_file() {
        return Err(error("path is not a regular file"));
    }
    Ok(Some(actual))
}
