//! Fetching an object by its name (7.3).
//!
//! Where to look, in order: what is already on the machine (docs/toa-commands.md 2.4), each copy
//! verified from its files before it is used; then the sources the workspace gives, reading the
//! lists of the libraries it includes; then the addresses of those sources and of the source
//! lists beside the objects fetched. Nothing is kept: git fetches into a temporary repository. From a
//! git address the fixed steps of 7.3 are taken: the name first, invalid sources dropped, git
//! called by [`crate::git`], the listing checked before anything is written, the files written
//! into a temporary directory and verified, and only then renamed into place.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::library::{self, Found};
use toa_core::name;
use toa_core::source::{self, Kind, Line, Source};
use toa_core::{object, Problem};

use crate::git::{Depth, Git, GitError};

/// Why fetching failed.
#[derive(Debug)]
pub enum FetchError {
    /// Not a whole object name: nothing was done.
    BadName(String),
    /// No place had it. What was tried, and the hosts the user did not allow.
    NotFound { tried: Vec<String>, denied: Vec<String> },
    /// Writing failed, or git could not run.
    Local(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::BadName(n) => write!(f, "'{n}' is not an object name; nothing was done (7.3)"),
            FetchError::NotFound { tried, denied } => {
                write!(f, "not found")?;
                if !tried.is_empty() {
                    write!(f, "; tried: {}", tried.join("; "))?;
                }
                if !denied.is_empty() {
                    write!(f, "; not allowed to connect to: {} (use --allow-host)", denied.join(", "))?;
                }
                Ok(())
            }
            FetchError::Local(m) => write!(f, "{m}"),
        }
    }
}

/// Where an object is, as [`Fetcher::locate`] finds it without fetching it.
#[derive(Debug, Clone)]
pub enum Located {
    /// On this machine, verified from its files.
    Here(PathBuf),
    /// Not here: the source a fetch would try first, and the objects it depends on as the list
    /// that gave the source caches them (5.1), when it does.
    There { from: String, source: Source, dependencies: Option<Vec<String>> },
}

/// A fetched object: where its verified files are, and where they came from.
#[derive(Debug, Clone)]
pub struct Fetched {
    pub name: String,
    pub path: PathBuf,
    pub from: String,
}

// ------------------------------------------------------------------ writing an object safely

/// Most entries of the listing of an object this tool takes (7.3, step 5: a limit of its own;
/// 0.2 does not limit the files of an object).
const MAX_OBJECT_ENTRIES: usize = 1_000_000;

/// Whether a relative path stays inside the directory it is joined to.
fn stays_inside(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.contains(['\\', ':'])
        && rel.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

/// Verify the files in `tmp` as the object `name`, then rename `tmp` to `parent/name`. On any
/// failure `tmp` is removed completely.
fn place(tmp: &Path, parent: &Path, name: &str) -> Result<PathBuf, Vec<Problem>> {
    let fail = |ps: Vec<Problem>| {
        let _ = std::fs::remove_dir_all(tmp);
        Err(ps)
    };
    let c = match crate::fs::read_dir(tmp) {
        Ok(c) => c,
        Err(e) => return fail(vec![Problem::error("E_FETCH_WRITE", "7.3", name, e.to_string())]),
    };
    let files: Vec<(&str, &[u8])> = c.files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let dirs: Vec<&str> = c.dirs.iter().map(String::as_str).collect();
    // the executable bits as written too (3.1): an object has none
    let exe: Vec<&str> = c.executable.iter().map(String::as_str).collect();
    let mut v = object::verify_files(name, &files, &dirs, &exe);
    v.problems.extend(c.problems);
    if toa_core::problem::has_errors(&v.problems) {
        return fail(v.problems);
    }
    let target = parent.join(name);
    // another copy in place already (another process fetched it too): kept when it verifies,
    // never overwritten (docs/toa-commands.md 2.8)
    let there = |t: &Path| crate::fs::verify_dir(t).is_ok_and(|v| !toa_core::problem::has_errors(&v.problems));
    if std::fs::symlink_metadata(&target).is_ok() {
        if there(&target) {
            let _ = std::fs::remove_dir_all(tmp);
            return Ok(target);
        }
        return fail(vec![Problem::error(
            "E_FETCH_EXISTS",
            "7.3",
            name,
            format!("{} is there and does not verify from its files; it is not overwritten", target.display()),
        )]);
    }
    match std::fs::rename(tmp, &target) {
        Ok(()) => Ok(target),
        Err(_) if there(&target) => {
            let _ = std::fs::remove_dir_all(tmp);
            Ok(target)
        }
        Err(e) => fail(vec![Problem::error("E_FETCH_WRITE", "7.3", name, e.to_string())]),
    }
}

/// Write the object `name` held in a git repository as the tree `tree_id` into `parent/name`,
/// by steps 5 and 6 of 7.3: the listing is read (counted, and stopped beyond what a valid
/// object can have) and every path, mode, size and number checked by 3.1 before anything is
/// written; the files are written as raw bytes into a temporary directory and verified.
pub fn write_from_git(
    git: &dyn Git,
    repo: &Path,
    tree_id: &str,
    name: &str,
    parent: &Path,
) -> Result<PathBuf, Vec<Problem>> {
    let p = |code, m: String| vec![Problem::error(code, "7.3", name, m)];
    if !name::is_object_name(name) {
        return Err(p("E_NAME", "not an object name".into()));
    }
    // step 5
    let listing = match git.list_tree(repo, tree_id, MAX_OBJECT_ENTRIES) {
        Ok(l) => l,
        Err(e) => return Err(p("E_FETCH_LISTING", e.to_string())),
    };
    let listing: Vec<library::Listed> = listing
        .into_iter()
        .map(|mut e| {
            e.path = format!("{name}/{}", e.path);
            e
        })
        .collect();
    let found = Found {
        path: name.to_string(),
        name: name.to_string(),
        tree: tree_id.to_string(),
        members: (0..listing.len()).collect(),
    };
    let problems = library::verify_listing(&found, &listing);
    let shape: Vec<Problem> = problems.into_iter().collect();
    if toa_core::problem::has_errors(&shape) {
        return Err(shape);
    }
    // step 6
    if let Err(e) = std::fs::create_dir_all(parent) {
        return Err(p("E_FETCH_WRITE", e.to_string()));
    }
    let tmp = crate::tmp::name_in(parent).map_err(|e| p("E_FETCH_WRITE", e.to_string()))?;
    let write = || -> Result<(), String> {
        std::fs::create_dir(&tmp).map_err(|e| e.to_string())?;
        for e in &listing {
            let rel = &e.path[name.len() + 1..];
            if !stays_inside(rel) {
                return Err(format!("{rel}: a path that leaves the directory"));
            }
            let target = tmp.join(rel);
            if e.is_tree() {
                std::fs::create_dir_all(&target).map_err(|x| x.to_string())?;
            } else {
                let bytes = git.read_blob(repo, &e.id, u64::MAX).map_err(|x| x.to_string())?;
                if let Some(d) = target.parent() {
                    std::fs::create_dir_all(d).map_err(|x| x.to_string())?;
                }
                std::fs::write(&target, bytes).map_err(|x| x.to_string())?;
            }
        }
        Ok(())
    };
    if let Err(m) = write() {
        let _ = std::fs::remove_dir_all(&tmp);
        crate::tmp::done(parent);
        return Err(p("E_FETCH_WRITE", m));
    }
    let r = place(&tmp, parent, name);
    crate::tmp::done(parent);
    r
}

/// Copy a verified object directory into `parent/name`, verifying the copy.
/// A list beside an object as someone else wrote it, cleaned to what it may hold: its file lines
/// are dropped (a list beside an object holds none, 5.1), and its local sources, of objects and
/// of include lines, which are places in that library, not on this machine; an include line left
/// without sources goes. `None` when it cannot be read (another format, not UTF-8): nothing is
/// written of it. With whether anything was dropped.
fn cleaned_sidecar(bytes: &[u8], name: &str) -> Option<(source::Reading, bool)> {
    let r = source::read(bytes, false, Kind::Sidecar, source::MAX_SIDECAR_LIST, name);
    if r.ignored {
        return None;
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut dropped = !r.warnings.is_empty();
    for l in r.lines {
        match l {
            Line::File(_) => dropped = true,
            Line::Object(mut o) => {
                let n = o.sources.len();
                o.sources.retain(|s| !matches!(s, Source::Local(_)));
                dropped |= o.sources.len() != n;
                lines.push(Line::Object(o));
            }
            Line::Include(mut i) => {
                let n = i.sources.len();
                i.sources.retain(|s| !matches!(s, Source::Local(_)));
                if i.sources.len() != n {
                    dropped = true;
                    if i.sources.is_empty() {
                        continue;
                    }
                }
                lines.push(Line::Include(i));
            }
        }
    }
    Some((source::Reading { lines, ..r }, dropped))
}

/// Write a new file whole: a temporary file beside it, then renamed to it.
fn write_new(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = to.parent().unwrap_or(Path::new("."));
    let tmp = crate::tmp::name_in(dir)?;
    let r = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, to));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    crate::tmp::done(dir);
    r
}

pub(crate) fn copy_dir(from: &Path, name: &str, parent: &Path) -> Result<PathBuf, Vec<Problem>> {
    let c = crate::fs::read_dir(from).map_err(|e| vec![Problem::error("E_FETCH_WRITE", "7.3", name, e.to_string())])?;
    copy_contents(&c, name, parent)
}

/// Write a previously verified snapshot of a local object.
pub(crate) fn copy_contents(c: &crate::fs::DirContents, name: &str, parent: &Path) -> Result<PathBuf, Vec<Problem>> {
    let p = |m: String| vec![Problem::error("E_FETCH_WRITE", "7.3", name, m)];
    std::fs::create_dir_all(parent).map_err(|e| p(e.to_string()))?;
    let tmp = crate::tmp::name_in(parent).map_err(|e| p(e.to_string()))?;
    let write = || -> std::io::Result<()> {
        std::fs::create_dir(&tmp)?;
        for d in &c.dirs {
            std::fs::create_dir_all(tmp.join(d))?;
        }
        for (rel, bytes) in &c.files {
            std::fs::write(tmp.join(rel), bytes)?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(&tmp);
        crate::tmp::done(parent);
        return Err(p(e.to_string()));
    }
    let r = place(&tmp, parent, name);
    crate::tmp::done(parent);
    r
}

// ------------------------------------------------------------------ the workspace list

/// The workspace list (8.1), read leniently.
#[derive(Debug, Default, Clone)]
pub struct Workspace {
    pub file: PathBuf,
    pub lines: Vec<Line>,
    /// The file lines of the workspace list and of the lists it includes from this machine, in
    /// the order the includes are expanded (7.6), each with the directory its `path` is relative
    /// to, and the list it is in.
    pub files: Vec<WorkspaceFile>,
    /// Lists included from this machine that could not be read, and file lines left out.
    pub warnings: Vec<String>,
    /// The hosts the user wrote into their own list: connected to without asking (8.1; the
    /// tool's choice, chapter 11).
    pub own_hosts: BTreeSet<String>,
}

/// The libraries of a workspace list that others can reach: include lines with a `git` address
/// and a local checkout. For each, the directory, the address and the publication branch.
pub(crate) fn reachable_libraries(w: &Workspace) -> Vec<(PathBuf, String, String)> {
    let base = list_base(&w.file);
    let mut out = Vec::new();
    for l in &w.lines {
        let Line::Include(i) = l else { continue };
        let Some(address) = i.sources.iter().find_map(|s| match s {
            Source::Git { git, .. } => Some(git.clone()),
            _ => None,
        }) else {
            continue;
        };
        for s in &i.sources {
            if let Source::Local(p) = s {
                let d = if source::is_absolute_local(p) { PathBuf::from(p) } else { base.join(p) };
                let branch = i.branch.clone().unwrap_or_else(|| crate::library::DEFAULT_BRANCH.to_string());
                out.push((d, address.clone(), branch));
            }
        }
    }
    out
}

/// Where others find the objects of the libraries of a workspace list that have an address and a
/// local checkout: a `git` source with the address and the path of the object in the checkout,
/// without a commit (5.3, step 2). Only the directory is read, never git: whether an object is
/// published there is for the user and git to say (6.3).
pub(crate) fn places_in_checkouts(w: &Workspace) -> BTreeMap<String, Vec<Source>> {
    let mut out: BTreeMap<String, Vec<Source>> = BTreeMap::new();
    for (dir, address, _) in reachable_libraries(w) {
        let Ok(scan) = crate::seal::scan(&dir) else { continue };
        for o in scan.objects {
            let Some(n) = o.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            let Ok(rel) = o.strip_prefix(&dir) else { continue };
            let v = out.entry(n).or_default();
            if !v.iter().any(|s| matches!(s, Source::Git { git, .. } if source::same_address(git, &address))) {
                v.push(Source::Git { git: address.clone(), commit: None, path: Some(crate::seal::shown(rel)) });
            }
        }
    }
    out
}

/// Look for the default workspace list in the current directory only (5.1).
pub fn find_workspace(start: &Path) -> (Option<PathBuf>, Vec<PathBuf>) {
    let file = plain_absolute(start).join(source::WORKSPACE_LIST);
    if !file.is_file() {
        return (None, Vec::new());
    }
    if in_library(&file) {
        return (None, vec![file]);
    }
    (Some(file), Vec::new())
}

/// Whether a file is in a library: its directory, or one above it, holds `library.source.jsonl`
/// (6.1). A list in a library is the library's, whatever its name.
pub(crate) fn in_library(file: &Path) -> bool {
    let abs = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    abs.ancestors().skip(1).any(|d| d.join(source::LIBRARY_LIST).is_file())
}

/// A file line of a list of this machine, with where its `path` is relative to.
#[derive(Debug, Clone)]
pub struct WorkspaceFile {
    pub line: source::FileLine,
    /// The directory of the list that holds it.
    pub dir: PathBuf,
    /// That list.
    pub list: PathBuf,
}

impl WorkspaceFile {
    /// The file of this machine it names, `None` while its path is empty.
    /// Always absolute, so that it names the same file from the run directory as from where the
    /// tool was started (a run directory is of this machine; a record names files by name only).
    pub fn path(&self) -> Option<PathBuf> {
        let p = &self.line.path;
        if p.is_empty() {
            return None;
        }
        let joined = if source::is_absolute_local(p) || Path::new(p).is_absolute() {
            PathBuf::from(p)
        } else {
            self.dir.join(p)
        };
        Some(plain_absolute(&joined))
    }
}

/// A path made absolute without the verbatim prefix `\\?\` of Windows, which users never write.
pub(crate) fn plain_absolute(p: &Path) -> PathBuf {
    let a = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    match a.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => a,
    }
}

/// The directories of this machine a workspace list names: the `local` sources of its include
/// lines (library checkouts and directories of lists) and the directories holding the objects its
/// object lines give by `local` sources. Where objects are looked for first (7.3).
pub fn local_dirs(w: &Workspace) -> Vec<PathBuf> {
    let base = list_base(&w.file);
    let at = |p: &str| if source::is_absolute_local(p) { PathBuf::from(p) } else { base.join(p) };
    let mut out: Vec<PathBuf> = Vec::new();
    for l in &w.lines {
        let dirs: Vec<PathBuf> = match l {
            Line::Include(i) => i
                .sources
                .iter()
                .filter_map(|s| match s {
                    Source::Local(p) => Some(at(p)),
                    _ => None,
                })
                .collect(),
            Line::Object(o) => o
                .sources
                .iter()
                .filter_map(|s| match s {
                    Source::Local(p) => at(p).parent().map(Path::to_path_buf),
                    _ => None,
                })
                .collect(),
            Line::File(_) => Vec::new(),
        };
        for d in dirs {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

/// The directory the `include` and `local` paths of a list on this machine are relative to (5.1):
/// for a list in a library (the library list, its volumes, the list beside an object, any other
/// list in it) the root of the library, the nearest directory at or above the list that holds
/// `library.source.jsonl`; for any other list, the directory of the list. A volume or a list
/// beside an object not yet in a library with a library list: the directory above `library.source/`,
/// or the nearest one holding what a library's root holds (6.1), else its own (code review E1).
pub(crate) fn list_base(file: &Path) -> PathBuf {
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    if !is_others_list(file) {
        return dir;
    }
    // the path as written first, so that what is shown keeps the form the user gave
    let holds = |d: &Path, f: &str| {
        let at = if d.as_os_str().is_empty() { Path::new(".") } else { d };
        at.join(f).is_file()
    };
    if let Some(root) = file.ancestors().skip(1).find(|d| holds(d, source::LIBRARY_LIST)) {
        return root.to_path_buf();
    }
    let abs = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    if let Some(root) = abs.ancestors().skip(1).find(|d| d.join(source::LIBRARY_LIST).is_file()) {
        return root.to_path_buf();
    }
    let in_volumes =
        dir.file_name().and_then(|d| d.to_str()).is_some_and(|d| d.eq_ignore_ascii_case(source::LIBRARY_VOLUMES));
    if in_volumes {
        return dir.parent().map(Path::to_path_buf).unwrap_or_default();
    }
    abs.ancestors()
        .skip(1)
        .find(|d| d.join(".gitattributes").is_file() || d.join(".git").exists())
        .map_or(dir, Path::to_path_buf)
}

/// Whether a list is a library's, by its name: a library list, one of its volumes, or the list
/// beside an object (5.1, 5.2). None of them holds file lines.
pub(crate) fn is_library_list(file: &Path) -> bool {
    // without regard to case: Windows and macOS open `Library.source.jsonl` as the same file
    let leaf = file.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    let in_volumes = file
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|d| d.to_str())
        .is_some_and(|d| d.eq_ignore_ascii_case(source::LIBRARY_VOLUMES));
    let beside = leaf.strip_suffix(source::SUFFIX).is_some_and(name::is_object_name);
    leaf == source::LIBRARY_LIST || in_volumes || beside
}

/// How a list on this machine given by name is read (5.1, 5.2): a library list or a volume as a
/// library's, a list beside an object as one, another list in a library as a library's other
/// lists, the rest as the user's own.
pub fn list_kind_of(file: &Path) -> (Kind, usize) {
    let leaf = file.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    if leaf.strip_suffix(source::SUFFIX).is_some_and(name::is_object_name) {
        (Kind::Sidecar, source::MAX_SIDECAR_LIST)
    } else if is_library_list(file) {
        (Kind::Library, source::MAX_VOLUME)
    } else if in_library(file) {
        (Kind::Other, source::MAX_VOLUME)
    } else {
        (Kind::Local, source::MAX_VOLUME)
    }
}

/// Whether a list is someone else's, not the user's own: a library's by its name, or any list in
/// a library ([`in_library`]). Its hosts are asked, its file lines left out (5.1).
pub fn is_others_list(file: &Path) -> bool {
    is_library_list(file) || in_library(file)
}

/// The file lines of a list of this machine and of the lists it includes from this machine
/// (include lines without `sources`, or with `local` sources), depth first in the order written. A
/// library's lists, and every list one of them includes, hold no file lines: theirs are left out,
/// and the user told (5.1).
/// The file lines of the user's own lists (5.1): the workspace list and the lists it includes on
/// this machine that are no library's; and the hosts of the git sources these lists write, which
/// are the user's own too (2.5). A library's list on the way gives neither.
fn local_files(
    file: &Path,
    depth: usize,
    library: bool,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<WorkspaceFile>,
    hosts: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) {
    let library = library || is_others_list(file);
    let key = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    if depth > source::MAX_INCLUDE_DEPTH || !seen.insert(key) {
        return;
    }
    let bytes = match crate::fs::read_plain(file, source::MAX_VOLUME as u64) {
        Ok(b) => b,
        Err(e) => {
            if depth > 0 {
                warnings.push(format!("{} cannot be read: {e}", file.display()));
            }
            return;
        }
    };
    let dir = list_base(file);
    let r = source::read(&bytes, false, Kind::Local, source::MAX_VOLUME, &file.display().to_string());
    if !library {
        for l in &r.lines {
            let sources = match l {
                Line::Object(o) => &o.sources,
                Line::Include(i) => &i.sources,
                Line::File(_) => continue,
            };
            for s in sources {
                if let Source::Git { git, .. } = s {
                    hosts.extend(source::host_of(git));
                }
            }
        }
    }
    for l in r.lines {
        match l {
            Line::File(f) if library => warnings.push(format!(
                "{}: the file line of {} is left out: a library's list holds none, and this one is not yours (5.1)",
                file.display(),
                f.file
            )),
            Line::File(f) => out.push(WorkspaceFile { line: f, dir: dir.clone(), list: file.to_path_buf() }),
            Line::Include(i) if i.sources.is_empty() => {
                local_files(&dir.join(&i.include), depth + 1, library, seen, out, hosts, warnings);
            }
            Line::Include(i) => {
                // a library's lists hold no file line: only local directories are followed
                if i.sources.iter().any(|s| matches!(s, Source::Git { .. })) {
                    continue;
                }
                for s in &i.sources {
                    if let Source::Local(p) = s {
                        let root = if source::is_absolute_local(p) { PathBuf::from(p) } else { dir.join(p) };
                        local_files(&root.join(&i.include), depth + 1, library, seen, out, hosts, warnings);
                    }
                }
            }
            Line::Object(_) => {}
        }
    }
}

/// The object lines of a list on this machine and of the lists it includes on this machine, each
/// with the directory its local paths are relative to (5.1); include lines that lead elsewhere are
/// not followed, and are given back to be said, as are the lists included that cannot be read.
#[allow(clippy::type_complexity)]
pub fn local_objects(file: &Path) -> (Vec<(source::ObjectLine, PathBuf)>, Vec<String>, Vec<String>) {
    fn walk(
        file: &Path,
        depth: usize,
        seen: &mut BTreeSet<PathBuf>,
        out: &mut Vec<(source::ObjectLine, PathBuf)>,
        elsewhere: &mut Vec<String>,
        unread: &mut Vec<String>,
    ) {
        let key = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
        if depth > source::MAX_INCLUDE_DEPTH || !seen.insert(key) {
            return;
        }
        let bytes = match crate::fs::read_plain(file, source::MAX_VOLUME as u64) {
            Ok(b) => b,
            Err(e) => {
                unread.push(format!("{}: {e}", file.display()));
                return;
            }
        };
        let dir = list_base(file);
        // a library's list on this machine is read as one: its `removed` lines are read (5.2)
        let (kind, limit) = list_kind_of(file);
        let r = source::read(&bytes, false, kind, limit, &file.display().to_string());
        for l in r.lines {
            match l {
                Line::Object(o) if o.removed => {}
                Line::Object(o) => out.push((o, dir.clone())),
                Line::Include(i) if i.sources.is_empty() => {
                    walk(&dir.join(&i.include), depth + 1, seen, out, elsewhere, unread);
                }
                Line::Include(i) => {
                    let mut local = false;
                    for s in &i.sources {
                        if let Source::Local(p) = s {
                            local = true;
                            let root = if source::is_absolute_local(p) { PathBuf::from(p) } else { dir.join(p) };
                            walk(&root.join(&i.include), depth + 1, seen, out, elsewhere, unread);
                        }
                    }
                    if !local {
                        elsewhere.push(i.include.clone());
                    }
                }
                Line::File(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    let mut elsewhere = Vec::new();
    let mut unread = Vec::new();
    walk(file, 0, &mut BTreeSet::new(), &mut out, &mut elsewhere, &mut unread);
    (out, elsewhere, unread)
}

/// A library's list given as a place to look (`-w DIR`): read as the library's, not as the
/// user's own (docs/toa-commands.md 2.1, 2.5; 5.1): it gives objects and the libraries it
/// includes, never file lines, and its hosts are not the user's own: connecting to them is asked
/// as for any other.
pub fn read_library_as_workspace(file: &Path) -> std::io::Result<Workspace> {
    let bytes = crate::fs::read_plain(file, source::MAX_VOLUME as u64)?;
    let (kind, limit) = list_kind_of(file);
    let kind = if kind == Kind::Local { Kind::Other } else { kind };
    let r = source::read(&bytes, false, kind, limit, &file.display().to_string());
    let mut warnings = r.warnings.clone();
    if r.lines.iter().any(|l| matches!(l, Line::File(_))) {
        warnings.push(format!("{}: its file lines are left out: a library's list holds none (5.1)", file.display()));
    }
    let lines = r.lines.into_iter().filter(|l| !matches!(l, Line::File(_))).collect();
    Ok(Workspace { file: file.to_path_buf(), lines, own_hosts: BTreeSet::new(), files: Vec::new(), warnings })
}

pub fn read_workspace(file: &Path) -> std::io::Result<Workspace> {
    let meta = std::fs::metadata(file)?;
    if meta.len() > source::MAX_VOLUME as u64 {
        return Err(std::io::Error::other("the workspace list is larger than 16 MiB"));
    }
    let bytes = crate::fs::read_plain(file, source::MAX_VOLUME as u64)?;
    let r = source::read(&bytes, false, Kind::Local, source::MAX_VOLUME, "");
    let mut files = Vec::new();
    let mut warnings = r.warnings.clone();
    let mut own_hosts = BTreeSet::new();
    local_files(file, 0, false, &mut BTreeSet::new(), &mut files, &mut own_hosts, &mut warnings);
    Ok(Workspace { file: file.to_path_buf(), lines: r.lines, own_hosts, files, warnings })
}

// ------------------------------------------------------------------ the fetcher

/// A place where an object may be: a git source with commit and path, resolved, and the branch
/// of the library it came from, when known.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GitPlace {
    address: String,
    commit: Option<String>,
    path: Option<String>,
    branch: Option<String>,
}

/// Asks the user whether to connect to a host.
pub type Ask<'a> = Box<dyn FnMut(&str) -> bool + 'a>;

/// The objects of a library's list fetched, with their places: shared between the lookups.
type ListRead = std::sync::Arc<BTreeMap<String, Vec<GitPlace>>>;

/// Fetches objects by name (7.3), keeping nothing of its own on the machine
/// (docs/toa-commands.md 1.2): git fetches into a bare repository made in a temporary directory,
/// in the directory the objects are written to (or the system's temporary directory when only
/// lists are read), removed when the fetcher is dropped.
pub struct Fetcher<'a> {
    git: &'a dyn Git,
    /// Where objects already on the machine are found (2.4).
    pub finder: crate::find::Finder,
    /// The workspace lists: the default one and those given. Shared, so that looking through
    /// them while fetching copies none of them (codex-13, gemini-18). Set only by
    /// [`Fetcher::set_lists`], which drops the index made of them (codex-r4).
    lists: std::sync::Arc<Vec<Workspace>>,
    /// Libraries given by address (`-w ADDRESS`): taken as included by the workspace list.
    pub addresses: Vec<String>,
    /// Where the temporary repository goes.
    store_in: PathBuf,
    store: Option<crate::git::TemporaryRepo<'a>>,
    /// Do not connect anywhere.
    pub offline: bool,
    /// Hosts allowed without asking.
    pub allowed: BTreeSet<String>,
    /// Asked before connecting to another host; `None` means not allowed (not interactive).
    pub ask: Option<Ask<'a>>,
    denied: BTreeSet<String>,
    /// Addresses that could not be fetched from, and (address, branch) lists that could not be
    /// fetched, as `address\nbranch`.
    failed: BTreeSet<String>,
    /// Lists of libraries read in this run: (address, branch:list) -> objects with their places.
    /// Shared, so that looking a name up in one copies only that name's places (codex-13).
    lists_read: BTreeMap<(String, String), ListRead>,
    /// Places the source lists beside fetched objects give (7.3: looking further down).
    hints: BTreeMap<String, Vec<GitPlace>>,
    tried: Vec<String>,
    /// What the user should hear of, though nothing failed: file lines left out of lists fetched
    /// from an address (5.1).
    pub warnings: Vec<String>,
    /// The `dependencies` the lines of the workspace lists cache for objects (5.1): they go
    /// when the lists are set anew (codex-s4).
    cached_listed: BTreeMap<String, Vec<String>>,
    /// Those the lists of libraries given by address and the lists beside objects fetched
    /// cache, kept apart from the workspace's, which are taken first (codex-t4).
    cached_more: BTreeMap<String, Vec<String>>,
    /// The `latest` marks of the library lists read: object, and the library (its address).
    marked: Vec<(String, String)>,
    /// Where the marks of each object are in `marked`, to add each once without a search
    /// through all of them.
    marked_at: std::collections::HashMap<String, Vec<usize>>,
    /// The lines of each list of `lists` by object name, made once, the first time they are
    /// needed after the lists are set.
    line_index: Option<std::sync::Arc<Vec<LineIndex>>>,
    /// The latest commits of branches fetched in this run: (address, branch) -> commit. A head is
    /// fetched once (Gemini R8-33).
    heads: BTreeMap<(String, String), String>,
    /// What the user should hear of what was done, such as a whole library fetched (Fable R8-16).
    pub notes: Vec<String>,
}

/// The lines of one list by what they are: the object lines of each name, and the include lines,
/// each in the order of the list.
#[derive(Default)]
struct LineIndex {
    objects: std::collections::HashMap<String, Vec<usize>>,
    includes: Vec<usize>,
}

impl LineIndex {
    fn of(lines: &[Line]) -> LineIndex {
        let mut ix = LineIndex::default();
        for (k, l) in lines.iter().enumerate() {
            match l {
                Line::Object(o) => ix.objects.entry(o.object.clone()).or_default().push(k),
                Line::Include(_) => ix.includes.push(k),
                _ => {}
            }
        }
        ix
    }
}

impl Drop for Fetcher<'_> {
    fn drop(&mut self) {
        self.store.take();
    }
}

impl<'a> Fetcher<'a> {
    /// A fetcher that finds objects on the machine with `finder`, and makes its temporary
    /// repository in `store_in`.
    pub fn new(git: &'a dyn Git, finder: crate::find::Finder, store_in: PathBuf) -> Self {
        Fetcher {
            git,
            finder,
            lists: Default::default(),
            addresses: Vec::new(),
            store_in,
            store: None,
            offline: false,
            allowed: BTreeSet::new(),
            ask: None,
            denied: BTreeSet::new(),
            failed: BTreeSet::new(),
            lists_read: BTreeMap::new(),
            hints: BTreeMap::new(),
            tried: Vec::new(),
            warnings: Vec::new(),
            cached_listed: BTreeMap::new(),
            cached_more: BTreeMap::new(),
            marked: Vec::new(),
            marked_at: std::collections::HashMap::new(),
            line_index: None,
            heads: BTreeMap::new(),
            notes: Vec::new(),
        }
    }

    /// The workspace lists to look through: the default one and those given. What was made of
    /// the lists before is dropped (codex-r4): whatever they are now is what is looked through.
    pub fn set_lists(&mut self, lists: Vec<Workspace>) {
        self.lists = std::sync::Arc::new(lists);
        self.line_index = None;
        // the dependencies the lines of the lists before gave, too (codex-s4); those of the
        // lists of libraries and of the lists beside objects stay, apart (codex-t4)
        self.cached_listed.clear();
    }

    /// The workspace lists looked through.
    pub fn lists(&self) -> &[Workspace] {
        &self.lists
    }

    /// Inspect catalogues even when every requested object was found locally.
    pub fn refresh_latest(&mut self) {
        self.places("");
    }

    /// The `latest` marks of the library lists read so far (5.2): object, library.
    pub fn marked(&self) -> &[(String, String)] {
        &self.marked
    }

    /// One file of an object, read without fetching the object: from the copy on this machine,
    /// else from the commit of the library that lists it, as fetching would find it (7.3).
    pub fn read_file(&mut self, name: &str, rel: &str) -> Option<Vec<u8>> {
        if toa_core::tree::rel_path_problem(rel).is_some() {
            return None;
        }
        if let Some(p) = self.finder.find(name) {
            return crate::fs::read_plain(&p.join(rel), toa_core::manifest::MAX_BYTES as u64).ok();
        }
        let hash = name::split(name).map(|(_, h)| h.to_string())?;
        for place in self.places(name) {
            let (Some(c), Some(path)) = (&place.commit, &place.path) else { continue };
            let Some(store) = self.store.as_ref().map(|s| s.path().to_path_buf()) else { continue };
            // the tree at that path is the object, by its name, before anything of it is read
            // (7.4): a list may point anywhere
            if self.git.object_at(&store, c, path).ok().flatten().as_deref() != Some(hash.as_str()) {
                self.warnings.push(format!("{}: {path} at {c} is not {name}: not read", place.address));
                continue;
            }
            if let Ok(Some(id)) = self.git.object_at(&store, c, &format!("{path}/{rel}")) {
                if let Ok(b) = self.git.read_blob(&store, &id, toa_core::manifest::MAX_BYTES as u64) {
                    return Some(b);
                }
            }
        }
        None
    }

    /// The hosts the user did not allow this time.
    pub fn denied(&self) -> Vec<String> {
        self.denied.iter().cloned().collect()
    }

    /// The objects a list of this machine lists: its object lines, and those of the lists it
    /// includes, expanded as 5.1 says (lists of this machine read here; a library's list fetched
    /// from its address, connecting as fetching does). Each name once, in order.
    pub fn list_objects(&mut self, w: &Workspace) -> Vec<String> {
        let mut out = Vec::new();
        let base = list_base(&w.file);
        self.objects_of(&w.lines, &base, 0, &mut BTreeSet::new(), &mut out, &mut Default::default());
        out
    }

    fn objects_of(
        &mut self,
        lines: &[Line],
        base: &Path,
        depth: usize,
        seen: &mut BTreeSet<PathBuf>,
        out: &mut Vec<String>,
        named: &mut std::collections::HashSet<String>,
    ) {
        let add = |n: &str, out: &mut Vec<String>, named: &mut std::collections::HashSet<String>| {
            if named.insert(n.to_string()) {
                out.push(n.to_string());
            }
        };
        for l in lines {
            match l {
                Line::Object(o) if !o.removed => {
                    if let Some(d) = &o.dependencies {
                        self.cached_listed.entry(o.object.clone()).or_insert_with(|| d.clone());
                    }
                    add(&o.object, out, named)
                }
                Line::Include(i) if depth < source::MAX_INCLUDE_DEPTH => {
                    let mut files: Vec<PathBuf> = Vec::new();
                    if i.sources.is_empty() {
                        files.push(base.join(&i.include));
                    }
                    let mut fetched = false;
                    for s in i.sources.iter().take(source::MAX_SOURCES) {
                        match s {
                            Source::Local(p) => {
                                let root = if source::is_absolute_local(p) { PathBuf::from(p) } else { base.join(p) };
                                files.push(root.join(&i.include));
                            }
                            Source::Git { git, .. } if !fetched => {
                                let b = i.branch.clone().unwrap_or_else(|| crate::library::DEFAULT_BRANCH.into());
                                if let Some(found) = self.list_of(git, &b, &i.include, depth + 1) {
                                    fetched = true;
                                    for n in found.keys() {
                                        add(n, out, named);
                                    }
                                }
                            }
                            Source::Git { .. } => {}
                        }
                    }
                    // a list of this machine, read once
                    for f in files {
                        let key = std::fs::canonicalize(&f).unwrap_or_else(|_| f.clone());
                        if !seen.insert(key) {
                            continue;
                        }
                        let Ok(bytes) = crate::fs::read_plain(&f, source::MAX_VOLUME as u64) else {
                            if !fetched {
                                self.warnings.push(format!("{} cannot be read", f.display()));
                            }
                            continue;
                        };
                        let (kind, limit) = list_kind_of(&f);
                        let kind = if kind == Kind::Local { Kind::Other } else { kind };
                        let r = source::read(&bytes, false, kind, limit, &f.display().to_string());
                        self.objects_of(&r.lines, &list_base(&f), depth + 1, seen, out, named);
                    }
                }
                _ => {}
            }
        }
    }

    /// Where an object is, without fetching it (`toa source`): on this machine (2.4), else the
    /// first source the workspace leads to, reading lists only. Connecting follows the rules of
    /// fetching.
    pub fn locate(&mut self, name: &str) -> Result<Located, FetchError> {
        if !name::is_object_name(name) {
            return Err(FetchError::BadName(name.to_string()));
        }
        self.tried.clear();
        if let Some(p) = self.finder.find(name) {
            return Ok(Located::Here(p));
        }
        let rejected = self.finder.rejected(name);
        self.tried.extend(rejected);
        if let Some(p) = self.places(name).into_iter().next() {
            let source = Source::Git { git: p.address.clone(), commit: p.commit.clone(), path: p.path.clone() };
            return Ok(Located::There {
                from: p.address,
                source,
                // the workspace lists first, as a new `Fetcher` reads them first (codex-t4)
                dependencies: self.cached_listed.get(name).or_else(|| self.cached_more.get(name)).cloned(),
            });
        }
        Err(FetchError::NotFound { tried: self.tried.clone(), denied: self.denied() })
    }

    /// Fetch one object by name. Found on this machine: used where it is, or, with `copy`, copied
    /// into `into` when it is elsewhere (docs/toa-commands.md 3.6). Else fetched into `into`,
    /// with the source list beside it when that can be had. Always verified from its files.
    pub fn fetch(&mut self, name: &str, into: &Path, copy: bool) -> Result<Fetched, FetchError> {
        if !name::is_object_name(name) {
            return Err(FetchError::BadName(name.to_string()));
        }
        self.tried.clear();
        if let Some(p) = self.finder.find(name) {
            return self.from_here(name, &p, into, copy, None);
        }
        let places = self.places(name);
        // at most MAX_SOURCES sources are tried for an object (7.3 step 1)
        for place in places.into_iter().take(source::MAX_SOURCES) {
            if let Some(f) = self.fetch_from(&place, name, into)? {
                return Ok(f);
            }
        }
        Err(FetchError::NotFound { tried: self.tried.clone(), denied: self.denied() })
    }

    /// Use the specified local copy. When the caller already verified a snapshot, write those
    /// very bytes instead of opening the source files again.
    pub fn from_here(
        &mut self,
        name: &str,
        at: &Path,
        into: &Path,
        copy: bool,
        snapshot: Option<&crate::fs::DirContents>,
    ) -> Result<Fetched, FetchError> {
        let path = if copy && !same_dir(at.parent().unwrap_or(Path::new(".")), into) {
            let path = match snapshot {
                Some(c) => copy_contents(c, name, into),
                None => copy_dir(at, name, into),
            }
            .map_err(|ps| FetchError::Local(ps[0].to_string()))?;
            let list = at.with_file_name(format!("{name}{}", source::SUFFIX));
            let to = into.join(format!("{name}{}", source::SUFFIX));
            // read as a plain file, never through a link; cleaned as one fetched is; written
            // whole by a rename, beside nothing that is there already (chapter 11)
            if std::fs::symlink_metadata(&to).is_err() {
                if let Some((r, dropped)) = crate::fs::read_plain(&list, source::MAX_SIDECAR_LIST as u64)
                    .ok()
                    .and_then(|b| cleaned_sidecar(&b, name))
                {
                    if dropped {
                        self.warnings.push(format!(
                                "{}: lines that have no place in a list beside an object (file lines, local sources) are left out of the copy",
                                list.display()
                            ));
                    }
                    let _ = write_new(&to, source::write(&r.lines).as_bytes());
                }
            }
            path
        } else {
            at.to_path_buf()
        };
        Ok(Fetched { name: name.into(), path, from: at.display().to_string() })
    }

    /// The places the workspace gives for a name: the object lines of its lists, the lists of the
    /// libraries they include and of the libraries given by address, then what the source lists
    /// beside the objects fetched so far say (7.3, 8.1).
    fn places(&mut self, name: &str) -> Vec<GitPlace> {
        let mut out = Vec::new();
        let lists = self.lists.clone();
        let index = match &self.line_index {
            Some(i) => i.clone(),
            None => {
                let i = std::sync::Arc::new(lists.iter().map(|w| LineIndex::of(&w.lines)).collect::<Vec<_>>());
                self.line_index = Some(i.clone());
                i
            }
        };
        for (ws, ix) in lists.iter().zip(index.iter()) {
            self.places_in(ws, ix, name, &mut out);
        }
        for a in self.addresses.clone() {
            if let Some(found) = self.list_of(&a, crate::library::DEFAULT_BRANCH, source::LIBRARY_LIST, 0) {
                if let Some(ps) = found.get(name) {
                    out.extend(ps.iter().cloned());
                }
            }
        }
        out.extend(self.hints.get(name).cloned().unwrap_or_default());
        let mut seen = Vec::new();
        out.retain(|p| {
            let k = (p.address.clone(), p.commit.clone(), p.path.clone());
            !seen.contains(&k) && {
                seen.push(k);
                true
            }
        });
        out
    }

    /// Mark `object` latest in `library`, unless a mark of it says that library already, as
    /// `same` compares them.
    fn mark(&mut self, object: &str, library: &str, same: impl Fn(&str, &str) -> bool) {
        let at = self.marked_at.entry(object.to_string()).or_default();
        if at.iter().any(|&k| same(&self.marked[k].1, library)) {
            return;
        }
        at.push(self.marked.len());
        self.marked.push((object.to_string(), library.to_string()));
    }

    fn places_in(&mut self, ws: &Workspace, index: &LineIndex, name: &str, out: &mut Vec<GitPlace>) {
        let mut seen = BTreeSet::new();
        if let Ok(k) = std::fs::canonicalize(&ws.file) {
            seen.insert(k);
        }
        self.places_of(&ws.lines, Some(index), &ws.file, 0, &mut seen, name, out);
    }

    /// The git places of `name` in these lines of a list on this machine, and in the lists they
    /// include: on this machine, by an include line without sources or by `local` sources, read
    /// here; a library's list fetched from its address (5.1).
    /// `index`, when given, is the index of `lines`: only the lines of `name`, and the include
    /// lines, are looked at.
    #[allow(clippy::too_many_arguments)]
    fn places_of(
        &mut self,
        lines: &[Line],
        index: Option<&LineIndex>,
        file: &Path,
        depth: usize,
        seen: &mut BTreeSet<PathBuf>,
        name: &str,
        out: &mut Vec<GitPlace>,
    ) {
        let base = &list_base(file);
        let local_label = if name.is_empty() && is_library_list(file) { Some(crate::seal::shown(base)) } else { None };
        let of_name: Box<dyn Iterator<Item = &Line>> = match index {
            Some(ix) if !name.is_empty() => Box::new(ix.objects.get(name).into_iter().flatten().map(|&k| &lines[k])),
            _ => Box::new(lines.iter()),
        };
        for l in of_name {
            if let Line::Object(o) = l {
                if let Some(library) = &local_label {
                    if o.latest && !o.removed {
                        self.mark(&o.object, library, |a, b| a == b);
                    }
                }
                // an object a library's list marks removed is not looked for there (5.2)
                if o.object != name || o.removed {
                    continue;
                }
                if let Some(d) = &o.dependencies {
                    self.cached_listed.entry(o.object.clone()).or_insert_with(|| d.clone());
                }
                for s in &o.sources {
                    if let Source::Git { git, commit, path } = s {
                        out.push(GitPlace {
                            address: git.clone(),
                            commit: commit.clone(),
                            path: path.clone(),
                            branch: None,
                        })
                    }
                }
            }
        }
        let includes: Box<dyn Iterator<Item = &Line>> = match index {
            Some(ix) => Box::new(ix.includes.iter().map(|&k| &lines[k])),
            None => Box::new(lines.iter()),
        };
        for l in includes {
            let Line::Include(inc) = l else { continue };
            let branch = inc.branch.clone().unwrap_or_else(|| crate::library::DEFAULT_BRANCH.into());
            let mut files: Vec<PathBuf> = Vec::new();
            if inc.sources.is_empty() {
                files.push(base.join(&inc.include));
            }
            for s in inc.sources.iter().take(source::MAX_SOURCES) {
                match s {
                    Source::Git { git, .. } => {
                        if let Some(found) = self.list_of(git, &branch, &inc.include, depth) {
                            if let Some(ps) = found.get(name) {
                                out.extend(ps.iter().cloned());
                            }
                        }
                    }
                    Source::Local(p) => {
                        let root = if source::is_absolute_local(p) { PathBuf::from(p) } else { base.join(p) };
                        files.push(root.join(&inc.include));
                    }
                }
            }
            if depth >= source::MAX_INCLUDE_DEPTH {
                continue;
            }
            // a list of this machine, read once
            for f in files {
                let key = std::fs::canonicalize(&f).unwrap_or_else(|_| f.clone());
                if !seen.insert(key) {
                    continue;
                }
                let Ok(bytes) = crate::fs::read_plain(&f, source::MAX_VOLUME as u64) else { continue };
                let (kind, limit) = list_kind_of(&f);
                let kind = if kind == Kind::Local { Kind::Other } else { kind };
                let r = source::read(&bytes, false, kind, limit, &f.display().to_string());
                self.places_of(&r.lines, None, &f, depth + 1, seen, name, out);
            }
        }
    }

    /// Whether connecting to the host of an address is allowed (2.5, chapter 11): hosts the user
    /// wrote into their own lists or gave, or allowed this time; else asked when there is someone
    /// to ask. The answer is not kept beyond this run.
    fn may_connect(&mut self, address: &str) -> bool {
        if self.offline {
            return false;
        }
        if !self.may_connect_host(address) {
            return false;
        }
        // the address the user's git settings rewrite it to: that host needs the permission too
        match self.git.effective_address(address) {
            Ok(to) if to != address => {
                if source::host_of(&to).is_none() || source::address_problem(&to).is_some() {
                    self.tried
                        .push(format!("{address}: git rewrites it to {to}, which is not an address toa connects to"));
                    return false;
                }
                self.may_connect_host(&to)
            }
            Ok(_) => true,
            Err(e) => {
                self.tried.push(format!("{address}: {e}"));
                false
            }
        }
    }

    fn may_connect_host(&mut self, address: &str) -> bool {
        let Some(host) = source::host_of(address) else { return false };
        let own = self.lists.iter().any(|w| w.own_hosts.contains(&host))
            || self.addresses.iter().any(|a| source::host_of(a).as_deref() == Some(host.as_str()));
        if self.allowed.contains(&host) || own {
            return true;
        }
        if self.denied.contains(&host) {
            return false;
        }
        let yes = self.ask.as_mut().is_some_and(|ask| ask(&host));
        if yes {
            self.allowed.insert(host);
        } else {
            self.denied.insert(host);
        }
        yes
    }

    /// The temporary bare repository git fetches into, made the first time it is needed.
    fn ensure_store(&mut self) -> Result<PathBuf, FetchError> {
        if let Some(s) = &self.store {
            return Ok(s.path().to_path_buf());
        }
        std::fs::create_dir_all(&self.store_in).map_err(|e| FetchError::Local(e.to_string()))?;
        let t = crate::git::TemporaryRepo::new_in(self.git, &self.store_in)
            .map_err(|e| FetchError::Local(e.to_string()))?;
        let p = t.path().to_path_buf();
        self.store = Some(t);
        Ok(p)
    }

    /// The objects of a library's list fetched from an address: the latest commit of the
    /// branch is fetched, and only the list (and the lists it includes from the same library)
    /// read, its size looked at first (7.3).
    fn list_of(&mut self, address: &str, branch: &str, include: &str, depth: usize) -> Option<ListRead> {
        let key = (address.to_string(), format!("{branch}:{include}"));
        if let Some(l) = self.lists_read.get(&key) {
            return Some(l.clone());
        }
        // a list that could not be fetched is not tried again; another branch of the same
        // repository is another library (5.1)
        let failed_key = format!("{address}\n{branch}");
        if depth > source::MAX_INCLUDE_DEPTH
            || source::address_problem(address).is_some()
            || self.failed.contains(address)
            || self.failed.contains(&failed_key)
        {
            return None;
        }
        if !self.may_connect(address) {
            return None;
        }
        let store = self.ensure_store().ok()?;
        let refname = format!("refs/toa/lists/{}", ref_key(address, branch));
        let want = format!("refs/heads/{branch}:{refname}");
        if let Err(e) = self.git.fetch(&store, address, &[&want], Depth::Latest) {
            self.tried.push(format!("the list of {address} ({branch}): {e}"));
            self.failed.insert(failed_key);
            // an address that cannot be reached is remembered as itself (7.3; Fable R8-16)
            if unreachable(&e) {
                self.failed.insert(address.to_string());
            }
            return None;
        }
        let commit = self.git.resolve_commit(&store, &refname).ok()??;
        self.heads.insert((address.to_string(), branch.to_string()), commit.clone());
        let mut out: BTreeMap<String, Vec<GitPlace>> = BTreeMap::new();
        self.read_list(&store, address, branch, &commit, include, depth, &mut out, &mut BTreeSet::new());
        let out = std::sync::Arc::new(out);
        self.lists_read.insert(key, out.clone());
        Some(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_list(
        &mut self,
        store: &Path,
        address: &str,
        branch: &str,
        commit: &str,
        include: &str,
        depth: usize,
        out: &mut BTreeMap<String, Vec<GitPlace>>,
        seen: &mut BTreeSet<String>,
    ) {
        if depth > source::MAX_INCLUDE_DEPTH || !seen.insert(include.to_string()) {
            return;
        }
        let Ok(Some(id)) = self.git.object_at(store, commit, include) else { return };
        let Ok(bytes) = self.git.read_blob(store, &id, source::MAX_VOLUME as u64) else { return };
        let r = source::read(&bytes, false, Kind::Library, source::MAX_VOLUME, include);
        for w in &r.warnings {
            let w = format!("{address}: {w}");
            if !self.warnings.contains(&w) {
                self.warnings.push(w);
            }
        }
        for l in r.lines {
            match l {
                // never kept from a list fetched (5.1)
                Line::File(_) => {}
                Line::Object(o) if !o.removed => {
                    if let Some(d) = &o.dependencies {
                        self.cached_more.entry(o.object.clone()).or_insert_with(|| d.clone());
                    }
                    if o.latest {
                        self.mark(&o.object, address, source::same_address);
                    }
                    for s in o.sources.iter().take(source::MAX_SOURCES) {
                        let place = match s {
                            // a path relative to the library is a place in that library (5.1, 5.3)
                            Source::Local(p) if source::names_path_problem(p).is_none() => GitPlace {
                                address: address.to_string(),
                                commit: Some(commit.to_string()),
                                path: Some(p.clone()),
                                branch: Some(branch.to_string()),
                            },
                            // of this library, it keeps the branch the list was read on (Codex R7-16)
                            Source::Git { git, commit, path } => GitPlace {
                                address: git.clone(),
                                commit: commit.clone(),
                                path: path.clone(),
                                branch: source::same_address(git, address).then(|| branch.to_string()),
                            },
                            Source::Local(_) => continue,
                        };
                        out.entry(o.object.clone()).or_default().push(place);
                    }
                }
                Line::Object(_) => {}
                Line::Include(i) if i.sources.is_empty() => {
                    self.read_list(store, address, branch, commit, &i.include, depth + 1, out, seen)
                }
                Line::Include(i) => {
                    let b = i.branch.clone().unwrap_or_else(|| crate::library::DEFAULT_BRANCH.into());
                    for s in i.sources.iter().take(source::MAX_SOURCES) {
                        if let Source::Git { git, .. } = s {
                            if let Some(more) = self.list_of(git, &b, &i.include, depth + 1) {
                                for (k, v) in more.iter() {
                                    out.entry(k.clone()).or_default().extend(v.iter().cloned());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The source list beside an object at a place, read from the same commit when the place
    /// came from a library list (its latest commit), or from the commit it gives (7.3). Its file
    /// lines are dropped; its places are remembered for looking further down.
    fn sidecar(&mut self, place: &GitPlace, name: &str) -> Option<Vec<u8>> {
        let path = place.path.as_ref()?;
        let store = self.store.as_ref()?.path().to_path_buf();
        // by the path of the source, in its commit, else in the latest commit of the publication
        // branch (7.3)
        let c = match &place.commit {
            Some(c) => c.clone(),
            None => {
                let b = place.branch.clone().unwrap_or_else(|| crate::library::DEFAULT_BRANCH.into());
                self.branch_head(&store, &place.address, &b, Depth::Latest)?
            }
        };
        let id = self.git.object_at(&store, &c, &format!("{path}{}", source::SUFFIX)).ok()??;
        let bytes = self.git.read_blob(&store, &id, source::MAX_SIDECAR_LIST as u64).ok()?;
        let Some((r, dropped)) = cleaned_sidecar(&bytes, name) else {
            self.warnings.push(format!(
                "{address}: the source list beside {name} cannot be read: it is not written",
                address = place.address
            ));
            return None;
        };
        if dropped {
            self.warnings.push(format!(
                "{address}: the source list beside {name} held lines that have no place there (file lines, local sources): they are left out",
                address = place.address
            ));
        }
        for o in source::merged_objects(&r.lines) {
            if let Some(d) = &o.dependencies {
                self.cached_more.entry(o.object.clone()).or_insert_with(|| d.clone());
            }
            for s in o.sources.iter().take(source::MAX_SOURCES) {
                if let Source::Git { git, commit, path } = s {
                    let p = GitPlace { address: git.clone(), commit: commit.clone(), path: path.clone(), branch: None };
                    let v = self.hints.entry(o.object.clone()).or_default();
                    if !v.contains(&p) {
                        v.push(p);
                    }
                }
            }
        }
        Some(source::write(&r.lines).into_bytes())
    }

    /// Try removal-record sources iteratively, once per place for the requested object.
    fn fetch_from(&mut self, place: &GitPlace, name: &str, parent: &Path) -> Result<Option<Fetched>, FetchError> {
        let mut todo = std::collections::VecDeque::from([place.clone()]);
        let mut seen: Vec<GitPlace> = Vec::new();
        while let Some(place) = todo.pop_front() {
            if seen.iter().any(|p| {
                source::same_address(&p.address, &place.address)
                    && p.commit == place.commit
                    && p.path == place.path
                    && p.branch.as_deref().unwrap_or(crate::library::DEFAULT_BRANCH)
                        == place.branch.as_deref().unwrap_or(crate::library::DEFAULT_BRANCH)
            }) {
                continue;
            }
            seen.push(place.clone());
            if let Some(found) = self.fetch_place(&place, name, parent, &mut todo)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// Fetch from one place, and enqueue sources from its removal record.
    fn fetch_place(
        &mut self,
        place: &GitPlace,
        name: &str,
        parent: &Path,
        todo: &mut std::collections::VecDeque<GitPlace>,
    ) -> Result<Option<Fetched>, FetchError> {
        let address = place.address.clone();
        if source::address_problem(&address).is_some() {
            self.tried.push(format!("{address}: not a valid address, not handed to git"));
            return Ok(None);
        }
        if self.failed.contains(&address) {
            self.tried.push(format!("{address}: not reached earlier in this run, not tried again (7.3)"));
            return Ok(None);
        }
        if !self.may_connect(&address) {
            return Ok(None);
        }
        let store = self.ensure_store()?;
        let tree_id = name::split(name).map(|(_, h)| h.to_string()).unwrap_or_default();
        let mut got: Option<(PathBuf, &str)> = None;
        // by name
        match self.git.fetch(&store, &address, &[&tree_id], Depth::AsIs) {
            Ok(()) => match write_from_git(self.git, &store, &tree_id, name, parent) {
                Ok(p) => got = Some((p, "by name")),
                Err(ps) => self.tried.push(format!("{address}: {}", ps[0])),
            },
            Err(e @ (GitError::Missing(_) | GitError::TooOld { .. })) => return Err(FetchError::Local(e.to_string())),
            Err(e) => {
                self.tried.push(format!("{address} by name: {e}"));
                // not reached: no other way to it is tried in this run (7.3)
                if unreachable(&e) {
                    self.failed.insert(address.clone());
                    return Ok(None);
                }
            }
        }
        // the fallbacks of 7.3, in order: the path of the source, in its commit or else in the
        // latest commit of the publication branch; the whole library; a removal record of the
        // object left in the library, by its commit and path
        let branch = place.branch.clone().unwrap_or_else(|| crate::library::DEFAULT_BRANCH.into());
        let mut head: Option<String> = None;
        if got.is_none() {
            if let Some(path) = &place.path {
                let commit = match &place.commit {
                    Some(c) => match self.git.fetch(&store, &address, &[c.as_str()], Depth::Latest) {
                        Ok(()) => Some(c.clone()),
                        Err(e) => {
                            self.tried.push(format!("{address} by commit: {e}"));
                            None
                        }
                    },
                    None => {
                        head = self.branch_head(&store, &address, &branch, Depth::Latest);
                        head.clone()
                    }
                };
                if let Some(c) = commit {
                    got = self.by_path(&store, &address, &c, path, &tree_id, name, parent, "by commit and path");
                }
            }
        }
        if got.is_none() && !self.failed.contains(&address) {
            // the whole library: its history, the object anywhere in it; said, as it may be large
            self.notes.push(format!("{address}: the whole history of the library was fetched to look for {name}"));
            if self.branch_head(&store, &address, &branch, Depth::Whole).is_some() {
                if let Ok(p) = write_from_git(self.git, &store, &tree_id, name, parent) {
                    got = Some((p, "from the whole library"));
                }
            }
        }
        if got.is_none() && !self.failed.contains(&address) {
            let head = head.or_else(|| self.branch_head(&store, &address, &branch, Depth::Latest));
            if let Some(h) = head {
                if let Some(r) = self.removal_of(&store, &h, name) {
                    if !r.commit.is_empty()
                        && !r.path.is_empty()
                        && self.git.fetch(&store, &address, &[r.commit.as_str()], Depth::Latest).is_ok()
                    {
                        got = self.by_path(
                            &store,
                            &address,
                            &r.commit,
                            &r.path,
                            &tree_id,
                            name,
                            parent,
                            "by its removal record",
                        );
                    }
                    // the other places the record gives, as any source: asked and tried in turn
                    // (4.2, 7.3; Codex R7-16)
                    if got.is_none() {
                        for s in &r.sources {
                            if let Source::Git { git, commit, path } = s {
                                todo.push_back(GitPlace {
                                    address: git.clone(),
                                    commit: commit.clone(),
                                    path: path.clone(),
                                    branch: None,
                                });
                            }
                        }
                    }
                }
            }
        }
        let Some((path, how)) = got else { return Ok(None) };
        // the source list beside it, when it can be had (docs/toa-commands.md 3.6)
        if let Some(bytes) = self.sidecar(place, name) {
            let to = parent.join(format!("{name}{}", source::SUFFIX));
            // never over what is there, a link either; written beside and renamed into place
            if std::fs::symlink_metadata(&to).is_err() {
                if let Ok(tmp) = crate::tmp::name_in(parent) {
                    if std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &to)).is_err() {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    crate::tmp::done(parent);
                }
            }
        }
        Ok(Some(Fetched { name: name.into(), path, from: format!("{address} ({how})") }))
    }
}

impl Fetcher<'_> {
    /// The latest commit of a branch of a library, fetched with as much history as `depth` says.
    fn branch_head(&mut self, store: &Path, address: &str, branch: &str, depth: Depth) -> Option<String> {
        let key = (address.to_string(), branch.to_string());
        // fetched once; only the whole history is fetched again, when it is asked for
        if depth != Depth::Whole {
            if let Some(c) = self.heads.get(&key) {
                return Some(c.clone());
            }
        }
        if self.failed.contains(address) {
            return None;
        }
        let refname = format!("refs/toa/lists/{}", ref_key(address, branch));
        let want = format!("refs/heads/{branch}:{refname}");
        if let Err(e) = self.git.fetch(store, address, &[&want], depth) {
            self.tried.push(format!("{address} ({branch}): {e}"));
            if unreachable(&e) {
                self.failed.insert(address.to_string());
            }
            return None;
        }
        let c = self.git.resolve_commit(store, &refname).ok().flatten()?;
        self.heads.insert(key, c.clone());
        Some(c)
    }

    /// The object at `path` in commit `c`, when it is the object, written into `parent`.
    #[allow(clippy::too_many_arguments)]
    fn by_path(
        &mut self,
        store: &Path,
        address: &str,
        c: &str,
        path: &str,
        tree_id: &str,
        name: &str,
        parent: &Path,
        how: &'static str,
    ) -> Option<(PathBuf, &'static str)> {
        match self.git.object_at(store, c, path) {
            Ok(Some(id)) if id == tree_id => match write_from_git(self.git, store, tree_id, name, parent) {
                Ok(p) => return Some((p, how)),
                Err(ps) => self.tried.push(format!("{address}: {}", ps[0])),
            },
            Ok(other) => self.tried.push(format!("{address}: at {path} in {c} is {other:?}, not the object")),
            Err(e) => self.tried.push(format!("{address}: {e}")),
        }
        None
    }

    /// A removal record of the object in the library at `head` (4.2): its commit and path, and
    /// the sources it gives.
    fn removal_of(&mut self, store: &Path, head: &str, name: &str) -> Option<crate::library::Removal> {
        let leaf = format!("{name}{}", toa_core::library::REMOVED_SUFFIX);
        let listing = self.git.list_tree(store, head, crate::library::Limits::default().max_entries).ok()?;
        let e = listing.iter().find(|e| e.is_blob() && e.leaf() == leaf)?;
        let bytes = self.git.read_blob(store, &e.id, toa_core::library::MAX_REMOVAL).ok()?;
        crate::library::read_removal(&bytes, name).ok()
    }
}

/// Whether a failure of git is one of reaching the address at all: a timeout, or a connection, a
/// name or an access that failed, as git and the built-in git word them. What is not found at an
/// address that answers is no such failure: another way to the object is tried there (7.3).
fn unreachable(e: &GitError) -> bool {
    match e {
        GitError::TimedOut(_) => true,
        GitError::Failed { stderr, .. } => {
            let s = stderr.to_ascii_lowercase();
            [
                "could not resolve host",
                "connection refused",
                "failed to connect",
                "connection timed out",
                "could not read from remote repository",
                "transport handshake failed",
                "unable to access",
                "network is unreachable",
                "no route to host",
            ]
            .iter()
            .any(|x| s.contains(x))
        }
        _ => false,
    }
}

/// Whether two paths name the same directory.
fn same_dir(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// One segment for the ref that holds the list of a library and branch: the hash of both, so that
/// any host and any branch name make a ref name git takes, and two branches never nest.
pub(crate) fn ref_key(address: &str, branch: &str) -> String {
    let key = format!("{}\n{branch}", address.trim_end_matches('/'));
    let h = toa_core::hash::digest(toa_core::hash::Algorithm::Sha256, key.as_bytes()).unwrap_or_default();
    toa_core::hash::hex(&h)
}

#[cfg(test)]
#[test]
fn ref_names_of_any_host_and_branch() {
    // a host named con, a long branch, branches that would nest: one segment each, all different
    let a = ref_key("https://con.example.com/lib.git", "main");
    let b = ref_key("https://con.example.com/lib.git", "foo");
    let c = ref_key("https://con.example.com/lib.git", "foo/bar-a-very-long-name-of-a-branch-of-the-library-beyond-64");
    assert!(a.len() == 64 && toa_core::tree::component_problem(&a, false).is_none());
    assert!(a != b && b != c);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone else's list beside an object is cleaned before it is written (review 8, M31):
    /// file lines, and local sources of object and include lines, go; one that cannot be read
    /// is not written at all.
    #[test]
    fn a_sidecar_cleaned() {
        let n = "ckt_0123456789abcdef0123456789abcdef01234567";
        let text = format!(
            "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{n}\", \"sources\": [{{\"local\": \"/tmp/a\"}}, {{\"git\": \"https://example.org/l.git\"}}]}}\n\
             {{\"include\": \"evil.source.jsonl\", \"sources\": [{{\"local\": \"/tmp/a\"}}]}}\n\
             {{\"include\": \"other.source.jsonl\", \"sources\": [{{\"local\": \"/tmp/b\"}}, {{\"git\": \"https://example.org/o.git\"}}]}}\n"
        );
        let (r, dropped) = cleaned_sidecar(text.as_bytes(), n).unwrap();
        assert!(dropped);
        let out = source::write(&r.lines);
        assert!(!out.contains("local") && !out.contains("evil"), "{out}");
        assert!(out.contains("other.source.jsonl") && out.contains("o.git"), "{out}");
        assert!(cleaned_sidecar(b"{\"toa\": \"source/9\"}\n", n).is_none(), "another format: not written");
        assert!(cleaned_sidecar(b"\xff\xfe", n).is_none(), "not UTF-8: not written");
    }

    /// A library's list by its name without regard to case (Windows and macOS open them alike).
    #[test]
    fn library_lists_by_name() {
        for f in [
            "lib/library.source.jsonl",
            "lib/Library.source.jsonl",
            "lib/LIBRARY.SOURCE.JSONL",
            "lib/Library.source/00.source.jsonl",
        ] {
            assert!(is_library_list(Path::new(f)), "{f}");
        }
        assert!(!is_library_list(Path::new("w/workspace.source.jsonl")));
    }

    /// Lists set anew are looked through as they are now, never by what was made of the lists
    /// before (codex-r4, codex-s4, gemini-s2): the index of their lines, which went by where
    /// the lists were in memory, and the dependencies their lines cache. Between one list and
    /// the next the line of the name moves, its address and dependencies change, its
    /// dependencies go, and the name itself goes.
    #[test]
    fn lists_set_anew_are_looked_through() {
        let d = std::env::temp_dir().join(format!("toa-fetch-lists-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let n = format!("doc_{}", "1".repeat(40));
        let m = format!("doc_{}", "3".repeat(40));
        let line = |name: &str, host: &str, deps: Option<&str>| {
            let deps = deps.map(|x| format!(", \"dependencies\": [\"doc_{}\"]", x.repeat(40))).unwrap_or_default();
            format!(
                "{{\"object\": \"{name}\", \"sources\": [{{\"git\": \"https://{host}/x.git\", \"commit\": \"{}\"}}]{deps}}}\n",
                "2".repeat(40)
            )
        };
        let list = |k: usize, lines: &[String]| {
            let f = d.join(format!("{k}.source.jsonl"));
            std::fs::write(&f, format!("{{\"toa\": \"source/2\"}}\n{}", lines.concat())).unwrap();
            read_workspace(&f).unwrap()
        };
        let g = crate::git::SystemGit::new();
        let mut f = Fetcher::new(&g, crate::find::Finder::new(Vec::new(), Vec::new()), d.clone());
        let at = |f: &mut Fetcher, name: &str| match f.locate(name) {
            Ok(Located::There { from, dependencies, .. }) => Some((from, dependencies)),
            _ => None,
        };
        let deps = |x: &str| Some(vec![format!("doc_{}", x.repeat(40))]);
        let a = |h: &str| format!("https://{h}/x.git");
        // the name on the first line, then on the second, then without dependencies, then gone
        f.set_lists(vec![list(0, &[line(&n, "a.example", Some("4"))])]);
        assert_eq!(at(&mut f, &n), Some((a("a.example"), deps("4"))));
        f.set_lists(vec![list(1, &[line(&m, "c.example", None), line(&n, "b.example", Some("5"))])]);
        assert_eq!(at(&mut f, &n), Some((a("b.example"), deps("5"))));
        f.set_lists(vec![list(2, &[line(&n, "a.example", None)])]);
        assert_eq!(at(&mut f, &n), Some((a("a.example"), None)));
        f.set_lists(vec![list(3, &[line(&m, "c.example", Some("6"))])]);
        assert_eq!(at(&mut f, &n), None);
        assert_eq!(at(&mut f, &m), Some((a("c.example"), deps("6"))));
        drop(f);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn paths_stay_inside() {
        assert!(stays_inside("a/b.txt"));
        for bad in ["", "/a", "a/../b", "..", "a\\b", "c:x", "a//b", "./a"] {
            assert!(!stays_inside(bad), "{bad}");
        }
    }
}
