//! Sealing, freezing and copying out a draft (7.1).
//!
//! Sealing makes drafts objects; freezing copies drafts into objects and leaves the drafts as
//! they are; copying out makes a draft from an object, which stays as it is. Each completes or
//! changes nothing: every file written and every name changed is recorded in a journal, and undone
//! in reverse order when a later step fails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::draft::{self, Named};
use toa_core::history::History;
use toa_core::manifest::{self, Node};
use toa_core::name;
use toa_core::object;
use toa_core::source::{self, IncludeLine, Kind, Line, ObjectLine, Source};
use toa_core::{history, library as lib, tree, Problem};

use crate::fs::{read_dir, DirContents};
use crate::git::{Git, GitError};
use crate::tools::Tools;
use toa_core::schema::Schema;

/// Why an operation stopped. Nothing was changed, or what was changed was restored.
#[derive(Debug)]
pub enum Stop {
    /// Problems with the drafts or objects: nothing was changed.
    Problems(Vec<Problem>),
    /// Reading, writing or renaming failed; what was changed was restored. `restored` is false
    /// when restoring failed too, and the message says what is left.
    Io { message: String, restored: bool },
    /// Git could not run.
    Git(String),
    /// A check could not be done, such as a type tool that crashed, ran over its time or wrote
    /// what its protocol does not say: nothing was changed, and `-f` does not let it pass (3.5).
    Incomplete(String),
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::Problems(p) => write!(f, "{} problem(s); nothing was changed", p.len()),
            Stop::Io { message, restored: true } => write!(f, "{message}; everything was restored"),
            Stop::Io { message, restored: false } => write!(f, "{message}; RESTORING FAILED, see above"),
            Stop::Git(m) => write!(f, "{m}"),
            Stop::Incomplete(m) => write!(f, "{m}; nothing was changed"),
        }
    }
}

fn problem(code: &'static str, path: impl Into<String>, msg: impl Into<String>) -> Problem {
    Problem::error(code, "7.1", path, msg)
}

/// Shown path: `/` between levels.
pub(crate) fn shown(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn io(e: std::io::Error) -> Stop {
    Stop::Io { message: e.to_string(), restored: true }
}

// ------------------------------------------------------------------ journal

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
    fn write_in_existing_dir(&mut self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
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

    fn replace_snapshot(&mut self, path: &Path, before: &[u8], after: &[u8]) -> Result<(), Stop> {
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
    fn mkdir_in_existing_dir(&mut self, path: &Path) -> std::io::Result<()> {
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

// ------------------------------------------------------------------ finding directories

/// The drafts and object directories under a directory, at any depth (6.2). The insides of
/// drafts, objects, notes and stamps directories, and `.git`, are not walked.
#[derive(Debug, Default)]
pub struct Scan {
    pub drafts: Vec<PathBuf>,
    pub objects: Vec<PathBuf>,
}

pub fn scan(root: &Path) -> std::io::Result<Scan> {
    let mut out = Scan::default();
    walk(root, &mut out)?;
    out.drafts.sort();
    out.objects.sort();
    Ok(out)
}

/// Every level, without a limit of depth (6.2), and without recursion: a deep tree cannot run the
/// stack out. Only `.git`, the insides of sidecar directories and toa's own temporary and
/// set-aside directories are left out.
fn walk(root: &Path, out: &mut Scan) -> std::io::Result<()> {
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            let ft = e.file_type()?;
            if !ft.is_dir() || ft.is_symlink() {
                continue;
            }
            let Some(n) = e.file_name().to_str().map(str::to_string) else { continue };
            // nothing in a .notes or .stamps directory is an object or a draft (6.4 item 5)
            if n == ".git"
                || n.ends_with(lib::NOTES_SUFFIX)
                || n.ends_with(lib::STAMPS_SUFFIX)
                || n.starts_with(crate::tmp::PREFIX)
            {
                continue;
            }
            match name::form(&n) {
                name::Form::Draft => out.drafts.push(e.path()),
                name::Form::Object => out.objects.push(e.path()),
                name::Form::Reserved => {}
                name::Form::Other => todo.push(e.path()),
            }
        }
    }
    Ok(())
}

fn leaf(p: &Path) -> String {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string()
}

/// The sidecar files beside a directory that move with it (7.1, step 3.5).
fn sidecars(dir: &Path, name: &str) -> Vec<(PathBuf, String)> {
    let parent = dir.parent().unwrap_or(Path::new("."));
    [lib::NOTES_SUFFIX, source::SUFFIX]
        .iter()
        .map(|s| (parent.join(format!("{name}{s}")), s.to_string()))
        .filter(|(p, _)| std::fs::symlink_metadata(p).is_ok())
        .collect()
}

// ------------------------------------------------------------------ objects on the machine

/// The files of an object, as read and verified.
#[derive(Debug, Clone)]
pub(crate) struct Known {
    pub(crate) path: Option<PathBuf>,
    pub(crate) manifest: Option<Node>,
    /// `history.json`; `None` for an object without `base`, of generation 1.
    pub(crate) history: Option<History>,
}

/// Where objects on the machine are found by name (docs/toa-commands.md 2.4): first directly in
/// the directories given, then at any depth under the other roots; each verified from its files
/// before it is used (7.4).
pub(crate) struct Machine {
    direct: Vec<PathBuf>,
    paths: BTreeMap<String, Vec<PathBuf>>,
    known: BTreeMap<String, Option<Known>>,
    /// Where others find objects published in the reachable libraries of the workspace list.
    pub(crate) places: BTreeMap<String, Vec<Source>>,
}

impl Machine {
    pub(crate) fn new(roots: &[PathBuf]) -> Self {
        Machine::with_direct(&[], roots)
    }

    /// Look directly in `direct` (an object directory named so placed right in it), then at any
    /// depth under `roots`.
    pub(crate) fn with_direct(direct: &[PathBuf], roots: &[PathBuf]) -> Self {
        let mut paths: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for r in roots {
            if let Ok(s) = scan(r) {
                for o in s.objects {
                    paths.entry(leaf(&o)).or_default().push(o);
                }
            }
        }
        Machine { direct: direct.to_vec(), paths, known: BTreeMap::new(), places: BTreeMap::new() }
    }

    pub(crate) fn add(&mut self, name: &str, k: Known) {
        self.known.insert(name.to_string(), Some(k));
    }

    /// The object, verified from its files; `None` when no copy on the machine verifies.
    pub(crate) fn get(&mut self, name: &str) -> Option<Known> {
        if let Some(k) = self.known.get(name) {
            return k.clone();
        }
        let mut found = None;
        // only a name of an object is looked for, and a directory of it, not a link (Gemini R7-91)
        if !name::is_object_name(name) {
            return None;
        }
        let direct = self.direct.iter().map(|d| d.join(name)).filter(|p| crate::fs::is_real_dir(p));
        let candidates: Vec<PathBuf> = direct.chain(self.paths.get(name).cloned().unwrap_or_default()).collect();
        for p in candidates {
            if let Some(k) = known_at(&p) {
                found = Some(k);
                break;
            }
        }
        self.known.insert(name.to_string(), found.clone());
        found
    }
}

/// An object directory read and verified from its files; `None` when it does not verify.
pub(crate) fn known_at(p: &Path) -> Option<Known> {
    let v = crate::fs::verify_dir(p).ok()?;
    if toa_core::problem::has_errors(&v.problems) {
        return None;
    }
    let hist = std::fs::read(p.join(tree::HISTORY)).ok().and_then(|b| history::read(&b).ok());
    Some(Known { path: Some(p.to_path_buf()), manifest: v.manifest, history: hist })
}

/// The objects needed to use an object (5.2): its dependency tree (along `dependencies.toa`,
/// whatever the types) and the object its `base` names, which is not followed further.
pub(crate) fn needed(manifest: Option<&Node>, machine: &mut Machine) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    let Some(m) = manifest else { return order };
    let mut todo: Vec<String> = object::dependencies(m).objects();
    let mut i = 0;
    while i < todo.len() {
        let n = todo[i].clone();
        i += 1;
        if order.contains(&n) {
            continue;
        }
        order.push(n.clone());
        if let Some(k) = machine.get(&n) {
            if let Some(km) = &k.manifest {
                todo.extend(object::dependencies(km).objects());
            }
        }
    }
    if let Some(b) = object::base(m) {
        if !order.contains(&b) {
            order.push(b);
        }
    }
    order
}

/// `dir` spelled as git spells the root of its working directory, so that the paths found under
/// it have `root` as a prefix (an 8.3 short name, other letter case or a symbolic link would not).
fn spelled_as_git(root: Option<&Path>, dir: &Path) -> PathBuf {
    root.and_then(|r| crate::fs::under(r, dir)).unwrap_or_else(|| dir.to_path_buf())
}

/// A path for a local source: relative to `base` when inside it, `/` between levels.
fn local_path(base: &Path, p: &Path) -> String {
    match p.strip_prefix(base) {
        Ok(r) => shown(r),
        Err(_) => shown(p),
    }
}

/// The cached fields of an object line (5.1): `base`, `dependencies`, `license`.
pub(crate) fn cached_line(object: &str, m: Option<&Node>) -> ObjectLine {
    let deps = m.map(|m| object::dependencies(m).objects()).unwrap_or_default();
    ObjectLine {
        object: object.to_string(),
        base: m.and_then(object::base),
        dependencies: (!deps.is_empty()).then_some(deps),
        license: m.and_then(|m| m.get("license")).and_then(Node::as_str).map(str::to_string),
        ..Default::default()
    }
}

/// The source list beside an object (5.2): the object first, without a source, then what it needs
/// with cached fields and the sources known for them. Labels, include lines and the `git` sources
/// of an earlier list are kept; local paths are found again.
fn source_list(
    object: &str,
    manifest: Option<&Node>,
    old: Option<&[u8]>,
    suggested: Option<String>,
    machine: &mut Machine,
    base: &Path,
) -> String {
    let old_lines =
        old.map(|b| source::read(b, false, Kind::Other, source::MAX_SIDECAR_LIST, "").lines).unwrap_or_default();
    let old_objects = source::merged_objects(&old_lines);
    let mut lines = Vec::new();
    let mut first = cached_line(object, manifest);
    first.label = old_objects.iter().find(|o| o.object == object).and_then(|o| o.label.clone()).or(suggested);
    lines.push(Line::Object(first));
    for n in needed(manifest, machine) {
        let prev = old_objects.iter().find(|o| o.object == n);
        let mut sources: Vec<Source> = prev
            .map(|o| o.sources.iter().filter(|s| matches!(s, Source::Git { .. })).cloned().collect())
            .unwrap_or_default();
        // where others find it: the libraries of the workspace list with an address
        for s in machine.places.get(&n).cloned().unwrap_or_default() {
            let Source::Git { git: a, .. } = &s else { continue };
            if !sources.iter().any(|x| matches!(x, Source::Git { git, .. } if source::same_address(git, a))) {
                sources.push(s);
            }
        }
        let k = machine.get(&n);
        if let Some(p) = k.as_ref().and_then(|k| k.path.as_ref()) {
            sources.push(Source::Local(local_path(base, p)));
        }
        let mut line = match &k {
            Some(k) => cached_line(&n, k.manifest.as_ref()),
            None => prev
                .cloned()
                .map(|mut o| {
                    o.sources.clear();
                    o
                })
                .unwrap_or(ObjectLine { object: n.clone(), ..Default::default() }),
        };
        line.label = prev.and_then(|o| o.label.clone());
        line.group = None;
        line.removed = false;
        line.latest = false;
        line.sources = sources;
        lines.push(Line::Object(line));
    }
    for l in &old_lines {
        if let Line::Include(i) = l {
            lines.push(Line::Include(IncludeLine { ..i.clone() }));
        }
    }
    source::write(&lines)
}

// ------------------------------------------------------------------ drafts

/// What sealing did, or would do with `dry_run`.
#[derive(Debug, Default)]
pub struct Sealed {
    /// Draft name, object name, the new path.
    pub objects: Vec<(String, String, PathBuf)>,
    /// Drafts whose object was in their directory already: draft name, object name, its path.
    /// The draft was deleted (7.1, step 3.5).
    pub merged: Vec<(String, String, PathBuf)>,
    /// Other drafts of the directory whose draft names were replaced: the draft's path.
    pub renamed_in: Vec<PathBuf>,
    /// Drafts not changed (7.1): draft name, the object used in its place, where that is. The
    /// draft was deleted.
    pub back: Vec<(String, String, PathBuf)>,
    /// Things the user must be told: drafts skipped, what could not be cleaned up.
    pub notices: Vec<String>,
    /// Warnings, and errors let pass with `-f`.
    pub warnings: Vec<Problem>,
    /// What was not checked this time: what, and why (docs/toa-commands.md 2.6).
    pub unchecked: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct SealOptions {
    pub dry_run: bool,
    /// Directories of the workspace where objects are found at any depth (`-w DIR`, and the
    /// local sources of the workspace lists; docs/toa-commands.md 2.4).
    pub lookup: Vec<PathBuf>,
    /// The workspace lists: the default one and those given (`-w`). None is looked for here.
    pub lists: Vec<PathBuf>,
    /// The drafts to seal, by draft name; with those they name, level by level down. Empty: every
    /// draft under the directory (7.1).
    pub select: Vec<String>,
    /// Let the checks of content pass (3.5, `-f`).
    pub force: bool,
    /// With `dry_run` in [`freeze`]: only the names sealing would give now (7.6), by steps 3.1 and
    /// 3.2 and the hash, without the checks of step 3.3: what assembling a draft for debugging
    /// needs.
    pub names_only: bool,
    /// The type tools, and the field definitions of types other than the standard ones
    /// (docs/toa-commands.md 5.2). Without them, only the built-in field definitions are used, and
    /// no type tool is called.
    pub tools: Option<std::rc::Rc<Tools>>,
}

impl SealOptions {
    fn tools(&self) -> std::rc::Rc<Tools> {
        self.tools.clone().unwrap_or_else(|| std::rc::Rc::new(Tools::in_dirs(Vec::new())))
    }
}

/// A draft as read.
struct Draft {
    path: PathBuf,
    name: String,
    prefix: String,
    contents: DirContents,
    manifest_bytes: Vec<u8>,
    type_bytes: Option<Vec<u8>>,
    /// The places of the manifest that sealing replaces: all, or only `base` for a type whose manifest
    /// must name objects already (`toaSealedManifest`).
    named_sealing: Vec<Named>,
    /// The places of the type file sealing replaces (marked `object`).
    named_type: Vec<Named>,
    /// The places of the type file that must name objects already (marked `sealed`): never
    /// replaced (chapter 9).
    sealed_type: Vec<Named>,
    /// The drafts it names that are sealed with it, first.
    deps: Vec<String>,
    /// Every name at the places sealing replaces, objects and drafts.
    deps_all: Vec<String>,
    /// The field definition of its type, or why there is none (chapter 9).
    def: Result<&'static Schema, String>,
}

impl Draft {
    /// Its manifest names objects only, which must be objects already (`toaSealedManifest`).
    fn sealed_manifest(&self) -> bool {
        self.def.as_ref().is_ok_and(|s| s.sealed_manifest)
    }
}

/// Read a draft: `Err` with the problems that keep it from being read.
fn read_draft(d: &Path, tools: &Tools) -> Result<Draft, Vec<Problem>> {
    let at = shown(d);
    let n = leaf(d);
    let prefix = name::prefix_of(&n).unwrap_or("").to_string();
    let contents = read_dir(d).map_err(|e| vec![problem("E_SEAL_READ", &at, e.to_string())])?;
    let Some((_, mb)) = contents.files.iter().find(|(p, _)| p == tree::MANIFEST) else {
        return Err(vec![problem("E_TREE_NO_MANIFEST", &at, "a draft has a toa.yaml")]);
    };
    let mb = mb.clone();
    let place = |mut p: Problem| {
        p.path = format!("{at}/{}", p.path);
        p
    };
    let manifest = manifest::parse(&mb).map_err(|ps| ps.into_iter().map(place).collect::<Vec<_>>())?;
    let tf = tree::type_file(&prefix);
    let type_bytes = contents.files.iter().find(|(p, _)| *p == tf).map(|(_, b)| b.clone());
    let type_node = match &type_bytes {
        Some(b) => Some(manifest::parse_as(b, &tf).map_err(|ps| ps.into_iter().map(place).collect::<Vec<_>>())?),
        None => None,
    };
    let def = tools.schema(&prefix);
    let named_manifest = object::naming(&manifest);
    let (named_type, sealed_type) = match (&type_node, &def) {
        (Some(t), Ok(s)) => {
            let (o, x): (Vec<_>, Vec<_>) =
                s.marks(t).places.into_iter().partition(|p| p.mark.name == toa_core::schema::NameMark::Object);
            (draft::named_places(&o), draft::named_places(&x))
        }
        _ => (Vec::new(), Vec::new()),
    };
    let sealed_manifest = def.as_ref().is_ok_and(|s| s.sealed_manifest);
    // a manifest that must name objects only does not have its drafts sealed first (7.1)
    let first: Vec<Named> = named_manifest
        .iter()
        .filter(|x| !sealed_manifest || x.path == "base")
        .cloned()
        .chain(named_type.iter().cloned())
        .collect();
    let named_sealing: Vec<Named> =
        named_manifest.iter().filter(|x| !sealed_manifest || x.path == "base").cloned().collect();
    let mut deps: Vec<String> = draft::drafts_in(&first);
    deps.retain(|x| *x != n);
    let deps_all: Vec<String> = named_sealing.iter().chain(named_type.iter()).map(|x| x.text.clone()).collect();
    Ok(Draft {
        path: d.to_path_buf(),
        name: n,
        prefix,
        contents,
        manifest_bytes: mb,
        type_bytes,
        named_sealing,
        named_type,
        sealed_type,
        deps,
        deps_all,
        def,
    })
}

/// A draft prepared as the object it becomes: its files with object names in place of draft
/// names and `history.json` written, checked, and hashed.
struct Prepared {
    files: Vec<(String, Vec<u8>)>,
    manifest_bytes: Vec<u8>,
    type_bytes: Option<Vec<u8>>,
    history_bytes: Option<Vec<u8>>,
    manifest: Node,
    history: Option<History>,
    hash: String,
    /// Warnings, and errors let pass with `-f`.
    notes: Vec<Problem>,
    unchecked: Vec<(String, String)>,
}

/// The checks a field definition makes, without knowing the type (docs/toa-commands.md 5.1,
/// chapter 9): the type file against the definition, the marks, and no draft name outside the
/// places. All hard rules: `-f` does not let them pass.
fn by_marks(d: &Draft, manifest: &Node, type_node: &Node, tf: &str, at: &str, ps: &mut Vec<Problem>) {
    by_definition(&d.prefix, &d.def, manifest, type_node, tf, at, false, ps)
}

/// The checks a field definition makes on a type file (docs/toa-commands.md 5.1): what
/// `verify --types` and `check --types` make too. Hard rules, never let pass. `reading` is for a
/// sealed object read: the fields the definition does not know pass (3.2.4, 6.4 item 4), and a
/// draft name stands where drafts may; a draft is checked as sealing will check it. Every path
/// starts with `at`, the object's directory as shown.
pub fn definition_problems(
    prefix: &str,
    tools: &Tools,
    manifest: &Node,
    type_node: &Node,
    at: &str,
    reading: bool,
) -> Vec<Problem> {
    let mut ps = Vec::new();
    let tf = tree::type_file(prefix);
    by_definition(prefix, &tools.schema(prefix), manifest, type_node, &tf, at, reading, &mut ps);
    for p in &mut ps {
        if !at.is_empty() && !p.path.starts_with(at) {
            p.path = format!("{at}/{}", p.path);
        }
    }
    ps
}

#[allow(clippy::too_many_arguments)]
fn by_definition(
    prefix: &str,
    def: &Result<&'static Schema, String>,
    manifest: &Node,
    type_node: &Node,
    tf: &str,
    at: &str,
    reading: bool,
    ps: &mut Vec<Problem>,
) {
    let s = match def {
        Ok(s) => s,
        Err(_) => {
            // no field definition: no place is known, so a draft name anywhere stops sealing (3.5)
            ps.extend(draft::drafts_outside(type_node, &[], tf));
            return;
        }
    };
    let marks = s.marks(type_node);
    for (pointer, at_) in &marks.conflicts {
        ps.push(Problem::error(
            "E_FIELD_DEFINITION",
            "9",
            format!("{tf}:{}", pointer.trim_start_matches('/')),
            format!(
                "the marks of the field definition of {} conflict on this {}: the definition is at fault, and is not used",
                prefix,
                at_.as_str()
            ),
        ));
    }
    if !marks.conflicts.is_empty() {
        // the definition is at fault and not used: as without one, a draft name anywhere stops
        // sealing (Gemini R7-85)
        ps.extend(draft::drafts_outside(type_node, &[], tf));
        return;
    }
    let named = draft::named_places(&marks.places);
    for n in &named {
        if name::is_draft_name(&n.text) {
            ps.push(problem(
                "E_SEAL_UNKNOWN_DRAFT",
                format!("{at}/{tf}:{}", n.path),
                format!("names the draft {}, which is not sealed with it", n.text),
            ));
        }
    }
    let invalid = if reading { s.validate_reading(type_node) } else { s.validate(type_node) };
    for mut p in draft::drafts_outside(type_node, &named, tf) {
        if invalid.iter().any(|i| p.path.ends_with(i.pointer.trim_start_matches('/'))) {
            p.message
                .push_str("; where an object must already be named (toaName sealed), a draft name stops sealing (7.1)");
        }
        ps.push(p);
    }
    for i in invalid {
        // a field the definition does not know, told apart: a later version may add it (3.2.4)
        let (code, section) = if i.unknown { ("E_FIELD_UNKNOWN", "3.2.4") } else { ("E_TYPE_FIELD", "9") };
        ps.push(Problem::error(
            code,
            section,
            format!("{tf}:{}", i.pointer.trim_start_matches('/')),
            format!("{} (the field definition of {})", i.message, prefix),
        ));
    }
    let deps = object::dependencies(manifest).objects();
    for p in &marks.places {
        let path = format!("{tf}:{}", p.pointer.trim_start_matches('/'));
        if p.mark.dependency && !deps.contains(&p.text) {
            ps.push(Problem::error(
                "E_TYPE_DEPENDENCY",
                "3.5",
                path.clone(),
                format!("{} is named here, so it must also be in dependencies.toa of toa.yaml", p.text),
            ));
        }
        if let Some(allowed) = &p.mark.prefix {
            let pre = name::prefix_of(&p.text).unwrap_or("");
            if !allowed.contains(pre) {
                let all: Vec<&str> = allowed.iter().map(String::as_str).collect();
                ps.push(Problem::error(
                    "E_TYPE_PREFIX",
                    "9",
                    path,
                    format!("names {}, but only {} may be named here", p.text, all.join(", ")),
                ));
            }
        }
    }
}

/// Steps 3.1 to 3.3 of 7.1 on a draft, in memory: names from `map` in place of draft names at the
/// places that name objects, `history.json` written, the checks the core makes. The checks of the
/// type tools are made on the whole batch afterwards ([`type_checks`]). `Err` with the problems.
fn prepare(
    d: &Draft,
    map: &BTreeMap<String, String>,
    machine: &mut Machine,
    force: bool,
    names_only: bool,
) -> Result<Prepared, Vec<Problem>> {
    let at = shown(&d.path);
    let named = |ms: Vec<String>| ms.into_iter().map(|m| problem("E_SEAL_NAME", &at, m)).collect::<Vec<_>>();
    // 3.1: object names in place of draft names, only at the places that name objects
    let manifest_bytes = draft::replace_at(&d.manifest_bytes, &d.named_sealing, map, tree::MANIFEST)
        .map_err(named)?
        .unwrap_or_else(|| d.manifest_bytes.clone());
    let tf = tree::type_file(&d.prefix);
    let type_bytes = match &d.type_bytes {
        Some(b) => Some(draft::replace_at(b, &d.named_type, map, &tf).map_err(named)?.unwrap_or_else(|| b.clone())),
        None => None,
    };
    let parsed = manifest::parse(&manifest_bytes)?;
    let type_node = match &type_bytes {
        Some(b) => Some(manifest::parse_as(b, &tf)?),
        None => None,
    };
    let mut ps: Vec<Problem> = Vec::new();
    let mut unchecked = Vec::new();
    // no draft name is left at the places of the manifest (2.4)
    for n in &object::naming(&parsed) {
        if !name::is_draft_name(&n.text) {
            continue;
        }
        if d.sealed_manifest() && n.path != "base" {
            ps.push(problem(
                "E_SEAL_SEALED_NAME",
                format!("{at}/toa.yaml:{}", n.path),
                format!(
                    "names the draft {}: the manifest of a {} names objects only, which must be objects already \
                     (toaSealedManifest, 7.1); the drafts it names are not sealed for it",
                    n.text, d.prefix
                ),
            ));
        } else {
            ps.push(problem(
                "E_SEAL_UNKNOWN_DRAFT",
                format!("{at}/toa.yaml:{}", n.path),
                format!("names the draft {}, which is not sealed with it", n.text),
            ));
        }
    }
    // nor at a place of the type file that must name an object already (chapter 9)
    for n in d.sealed_type.iter().filter(|n| name::is_draft_name(&n.text)) {
        ps.push(problem(
            "E_SEAL_SEALED_NAME",
            format!("{at}/{tf}:{}", n.path),
            format!("names the draft {}: an object must be named here (toaName: sealed, chapter 9)", n.text),
        ));
    }
    if let Some(t) = &type_node {
        by_marks(d, &parsed, t, &tf, &at, &mut ps);
        if let Err(why) = &d.def {
            unchecked.push((format!("{}: {tf} by its field definition", d.name), why.clone()));
        }
    }
    if !names_only {
        let mut fill: Vec<Problem> = Vec::new();
        for (file, root) in [(tree::MANIFEST, Some(&parsed)), (tf.as_str(), type_node.as_ref())] {
            for x in root.map(draft::to_fill).unwrap_or_default() {
                fill.push(problem(
                    "E_FILL_IN",
                    format!("{file}:{x}"),
                    format!("still {} here: fill it in before sealing", draft::FILL),
                ));
            }
        }
        // a value still to fill in is not also said not to have its form
        ps.retain(|p| p.code != "E_TYPE_FIELD" || !fill.iter().any(|f| f.path == p.path));
        fill.append(&mut ps);
        ps = fill;
    }
    // 3.2: history.json
    let mut lineage: Option<History> = None;
    if let Some(b) = object::base(&parsed).filter(|b| name::is_object_name(b)) {
        match machine.get(&b) {
            Some(parent) => lineage = Some(history::of(&b, parent.history.as_ref())),
            None => ps.push(problem(
                "E_SEAL_BASE",
                &at,
                format!("base, {b}, is not on this machine or does not verify from its files; fetch it first (toa fetch {b})"),
            )),
        }
    }
    let history_bytes = lineage.as_ref().map(history::write);
    let mut files: Vec<(String, Vec<u8>)> = d
        .contents
        .files
        .iter()
        .filter(|(p, _)| p != tree::HISTORY)
        .map(|(p, b)| {
            if p == tree::MANIFEST {
                (p.clone(), manifest_bytes.clone())
            } else if *p == tf {
                (p.clone(), type_bytes.clone().unwrap_or_default())
            } else {
                (p.clone(), b.clone())
            }
        })
        .collect();
    if let Some(h) = &history_bytes {
        files.push((tree::HISTORY.to_string(), h.clone()));
        files.sort();
    }
    // 3.3: check
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let dirs: Vec<&str> = d.contents.dirs.iter().map(String::as_str).collect();
    let exe: Vec<&str> = d.contents.executable.iter().map(String::as_str).collect();
    let v = object::verify_files(&d.name, &refs, &dirs, &exe);
    let fix_paths = |ps: &mut Vec<Problem>| {
        for p in ps.iter_mut() {
            if !p.path.starts_with(&at) {
                p.path = if p.path.is_empty() { at.clone() } else { format!("{at}/{}", p.path) };
            }
            if p.more.object.is_none() {
                p.more.object = Some(d.name.clone());
            }
        }
    };
    if names_only {
        // only what keeps the name from being computed (7.6)
        if v.hash.is_none() {
            ps.extend(d.contents.problems.clone());
            ps.extend(v.problems.into_iter().filter(Problem::is_error));
        }
        fix_paths(&mut ps);
        if toa_core::problem::has_errors(&ps) {
            return Err(ps);
        }
        let Some(hash) = v.hash else {
            return Err(vec![problem("E_HASH", &at, "the hash could not be computed")]);
        };
        return Ok(Prepared {
            files,
            manifest_bytes,
            type_bytes,
            history_bytes,
            manifest: parsed,
            history: lineage,
            hash,
            notes: Vec::new(),
            unchecked,
        });
    }
    ps.extend(d.contents.problems.clone());
    ps.extend(v.problems);
    // larger than every tool must read: a warning (7.1, Annex A.1)
    for (p, b) in &files {
        if (p == tree::MANIFEST || *p == tf || p == tree::HISTORY) && b.len() > manifest::READ_AT_LEAST {
            ps.push(Problem::warning(
                "W_LARGE",
                "7.1",
                p.clone(),
                "larger than 1 MiB, which another tool may not read",
            ));
        }
    }
    if force {
        ps = ps.into_iter().map(Problem::forced).collect();
    }
    fix_paths(&mut ps);
    if toa_core::problem::has_errors(&ps) {
        return Err(ps);
    }
    let Some(hash) = v.hash else {
        return Err(vec![problem("E_HASH", &at, "the hash could not be computed")]);
    };
    Ok(Prepared {
        files,
        manifest_bytes,
        type_bytes,
        history_bytes,
        manifest: parsed,
        history: lineage,
        hash,
        notes: ps,
        unchecked,
    })
}

impl Prepared {
    /// A draft that goes back to its original object (7.1): nothing of it is written.
    fn back(manifest: Node) -> Self {
        Prepared {
            files: Vec::new(),
            manifest_bytes: Vec::new(),
            type_bytes: None,
            history_bytes: None,
            manifest,
            history: None,
            hash: String::new(),
            notes: Vec::new(),
            unchecked: Vec::new(),
        }
    }
}

/// What was not checked: what, and why.
type Unchecked = Vec<(String, String)>;

/// Drafts that cannot be read, by name: where, and why.
type Unread = BTreeMap<String, (PathBuf, Vec<Problem>)>;

fn read_drafts(found: &Scan, tools: &Tools) -> (BTreeMap<String, Draft>, Unread, Vec<Problem>) {
    let mut drafts: BTreeMap<String, Draft> = BTreeMap::new();
    let mut unread: Unread = BTreeMap::new();
    let mut problems = Vec::new();
    for d in &found.drafts {
        let n = leaf(d);
        if let Some(other) = drafts.get(&n).map(|x| x.path.clone()).or_else(|| unread.get(&n).map(|x| x.0.clone())) {
            problems.push(problem(
                "E_SEAL_DUPLICATE",
                shown(d),
                format!("the draft name is also used by {}", shown(&other)),
            ));
            continue;
        }
        match read_draft(d, tools) {
            Ok(x) => {
                drafts.insert(n, x);
            }
            Err(ps) => {
                unread.insert(n, (d.clone(), ps));
            }
        }
    }
    (drafts, unread, problems)
}

/// The drafts to work on: those selected (all when none is), and those they name, level by level
/// down. Problems: a selected draft not there, a named draft not there or not readable.
fn closure(
    select: &[String],
    drafts: &BTreeMap<String, Draft>,
    unread: &Unread,
    dir: &Path,
) -> (BTreeSet<String>, Vec<Problem>) {
    let mut problems = Vec::new();
    let mut todo: Vec<String> = if select.is_empty() {
        for (_, ps) in unread.values() {
            problems.extend(ps.iter().cloned());
        }
        drafts.keys().cloned().collect()
    } else {
        let mut v = Vec::new();
        for s in select {
            let n = leaf(Path::new(s));
            if drafts.contains_key(&n) {
                v.push(n);
            } else if let Some((_, ps)) = unread.get(&n) {
                problems.extend(ps.iter().cloned());
            } else {
                problems.push(problem(
                    "E_SEAL_UNKNOWN_DRAFT",
                    s.clone(),
                    format!("{n} is not a draft directly in {}", shown(dir)),
                ));
            }
        }
        v
    };
    let mut set = BTreeSet::new();
    while let Some(n) = todo.pop() {
        if !set.insert(n.clone()) {
            continue;
        }
        let Some(d) = drafts.get(&n) else { continue };
        for x in &d.deps {
            if drafts.contains_key(x) {
                todo.push(x.clone());
            } else if let Some((_, ps)) = unread.get(x) {
                problems.push(problem(
                    "E_SEAL_UNKNOWN_DRAFT",
                    shown(&d.path),
                    format!("names the draft {x}, which cannot be read"),
                ));
                problems.extend(ps.iter().cloned());
            } else {
                // 7.1: the draft named is not in its directory (sealed elsewhere, its name changed?)
                problems.push(problem(
                    "E_SEAL_UNKNOWN_DRAFT",
                    shown(&d.path),
                    format!(
                        "names the draft {x}, which is not in {} (sealed elsewhere, so that its name changed?)",
                        shown(dir)
                    ),
                ));
            }
        }
    }
    (set, problems)
}

fn topological(drafts: &BTreeMap<String, Draft>, set: &BTreeSet<String>) -> Result<Vec<String>, Vec<String>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Open,
        Done,
    }
    fn visit(
        n: &str,
        drafts: &BTreeMap<String, Draft>,
        marks: &mut BTreeMap<String, Mark>,
        stack: &mut Vec<String>,
        out: &mut Vec<String>,
    ) -> Result<(), Vec<String>> {
        match marks.get(n) {
            Some(Mark::Done) => return Ok(()),
            Some(Mark::Open) => {
                let at = stack.iter().position(|x| x == n).unwrap_or(0);
                let mut c = stack[at..].to_vec();
                c.push(n.to_string());
                return Err(c);
            }
            None => {}
        }
        marks.insert(n.to_string(), Mark::Open);
        stack.push(n.to_string());
        for dep in &drafts[n].deps {
            if drafts.contains_key(dep) {
                visit(dep, drafts, marks, stack, out)?;
            }
        }
        stack.pop();
        marks.insert(n.to_string(), Mark::Done);
        out.push(n.to_string());
        Ok(())
    }
    let mut marks = BTreeMap::new();
    let mut out = Vec::new();
    for n in set {
        visit(n, drafts, &mut marks, &mut Vec::new(), &mut out)?;
    }
    Ok(out)
}

/// The setting all three operations share: the repository, the objects on the machine.
struct Setting {
    root: Option<PathBuf>,
    base: PathBuf,
    machine: Machine,
}

fn setting(git: &dyn Git, dir: &Path, lookup: &[PathBuf], lists: &[PathBuf]) -> Result<(Setting, PathBuf), Stop> {
    let root = git.toplevel(dir).map_err(|e| match e {
        GitError::Missing(_) | GitError::TooOld { .. } => git_unavailable(dir, e),
        _ => Stop::Git(e.to_string()),
    })?;
    let dir = spelled_as_git(root.as_deref(), dir);
    let base = root.clone().unwrap_or_else(|| dir.to_path_buf());
    // 2.4: the directory of the drafts, the current directory, then the workspace
    let mut direct = vec![dir.clone()];
    if let Ok(cwd) = std::env::current_dir() {
        if cwd != dir {
            direct.push(cwd);
        }
    }
    let mut roots: Vec<PathBuf> = lookup.to_vec();
    let ws: Vec<crate::fetch::Workspace> = lists.iter().filter_map(|w| crate::fetch::read_workspace(w).ok()).collect();
    for w in &ws {
        for d in crate::fetch::local_dirs(w) {
            if !roots.contains(&d) {
                roots.push(d);
            }
        }
    }
    let mut machine = Machine::with_direct(&direct, &roots);
    for w in &ws {
        for (n, s) in crate::fetch::places_in_checkouts(w) {
            machine.places.entry(n).or_default().extend(s);
        }
    }
    Ok((Setting { root, base, machine }, dir))
}

/// Step 3.4: the second computation, by git with the settings of the repository, of the directory
/// `path` that holds `files`: on the path the object has, so that the ignore rules and attributes
/// of that path are the ones used.
fn git_pass(
    git: &dyn Git,
    root: Option<&Path>,
    path: &Path,
    hash: &str,
    files: &[(String, Vec<u8>)],
) -> Result<(), Stop> {
    let Some(root) = root else { return Ok(()) };
    git_check(git.tree_of_dir(root, &rel_in(root, path)?), path, hash, files)
}

/// `path` relative to the root of the working directory, `/` between levels.
fn rel_in(root: &Path, path: &Path) -> Result<String, Stop> {
    path.strip_prefix(root).map(shown).map_err(|_| {
        Stop::Problems(vec![problem(
            "E_SEAL_GIT_HASH",
            shown(path),
            format!("not inside the working directory {} that git names", shown(root)),
        )])
    })
}

/// Whether git's tree is the hash of the files.
fn git_check(
    t: Result<crate::git::DirTree, crate::git::GitError>,
    path: &Path,
    hash: &str,
    files: &[(String, Vec<u8>)],
) -> Result<(), Stop> {
    let at = shown(path);
    match t {
        Ok(t) if t.id == hash => Ok(()),
        Ok(t) => {
            let why = differences(&t, files);
            Err(Stop::Problems(vec![problem(
                "E_SEAL_GIT_HASH",
                &at,
                format!("git gives {}, the files give {hash}: {why}", t.id),
            )]))
        }
        Err(e @ (GitError::NeedsGit(_) | GitError::Missing(_) | GitError::TooOld { .. })) => {
            Err(git_unavailable(path, e))
        }
        Err(e) => Err(Stop::Problems(vec![problem(
            "E_SEAL_GIT_HASH",
            &at,
            format!("git could not compute the hash ({e}); are all its files ignored by .gitignore?"),
        )])),
    }
}

fn git_unavailable(path: &Path, why: GitError) -> Stop {
    Stop::Problems(vec![problem(
        "E_SEAL_NO_GIT",
        shown(path),
        format!(
            "the draft is in a git repository, so its hash must be computed a second time by git with the \
             settings of that repository (7.1 step 3.4): {why}; install a supported git or seal outside the repository"
        ),
    )])
}

// ------------------------------------------------------------------ planning

/// What becomes of a draft.
enum Outcome {
    /// A new object.
    New,
    /// The object is in the directory already (7.1, step 3.5): its path.
    Existing(PathBuf),
    /// Another draft of this batch, sealed before it, has the same content (7.1, step 3.5): the
    /// path its object gets.
    Twin(PathBuf),
    /// The draft is its base unchanged (7.1): where that object is.
    Back(PathBuf),
}

/// One draft, prepared, with its object name and what becomes of it.
struct Planned {
    draft: String,
    object: String,
    prepared: Prepared,
    outcome: Outcome,
}

/// Prepare every draft of `order` in turn, putting in the names found so far, and decide what
/// becomes of each. All problems are gathered, so that they are listed at once.
fn plan(
    s: &mut Setting,
    drafts: &BTreeMap<String, Draft>,
    order: &[String],
    existing: &BTreeSet<PathBuf>,
    force: bool,
    names_only: bool,
) -> Result<Vec<Planned>, Vec<Problem>> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    let mut out = Vec::new();
    let mut problems = Vec::new();
    // where the new objects of this batch go
    let mut new_here: BTreeSet<PathBuf> = BTreeSet::new();
    for n in order {
        let d = &drafts[n];
        // a draft that names one that failed is not prepared: its names are not known
        if let Some(x) = d.deps.iter().find(|x| !map.contains_key(*x)) {
            problems.push(Problem::info(
                "I_SEAL_WAITS",
                "7.1",
                shown(&d.path),
                format!("not checked yet: it names {x}, which does not seal as it is"),
            ));
            continue;
        }
        // a draft not changed goes back to its original object before anything is checked: that
        // object was checked when it was sealed (7.1, step 3)
        if let Some((b, bat, manifest)) = original(d, &map, &mut s.machine) {
            map.insert(n.clone(), b.clone());
            out.push(Planned {
                draft: n.clone(),
                object: b,
                prepared: Prepared::back(manifest),
                outcome: Outcome::Back(bat),
            });
            continue;
        }
        let p = match prepare(d, &map, &mut s.machine, force, names_only) {
            Ok(p) => p,
            Err(ps) => {
                problems.extend(ps);
                continue;
            }
        };
        let object = name::object_name(&d.prefix, &p.hash);
        let at = d.path.with_file_name(&object);
        let there = existing.contains(&at)
            || (crate::fs::is_real_dir(&at)
                && crate::fs::verify_dir(&at).is_ok_and(|v| !toa_core::problem::has_errors(&v.problems)));
        let (object, outcome) = if there {
            (object, Outcome::Existing(at))
        } else if new_here.contains(&at) {
            (object, Outcome::Twin(at))
        } else if std::fs::symlink_metadata(&at).is_ok() {
            problems.push(problem(
                "E_SEAL_EXISTS",
                shown(&d.path),
                format!("{} is taken by something that is not this object", shown(&at)),
            ));
            continue;
        } else {
            new_here.insert(at);
            (object, Outcome::New)
        };
        let path = match &outcome {
            Outcome::Existing(p) => Some(p.clone()),
            _ => None,
        };
        s.machine.add(&object, Known { path, manifest: Some(p.manifest.clone()), history: p.history.clone() });
        map.insert(n.clone(), object.clone());
        out.push(Planned { draft: n.clone(), object, prepared: p, outcome });
    }
    if toa_core::problem::has_errors(&problems) {
        Err(problems)
    } else {
        Ok(out)
    }
}

/// The checks of the type tools on the drafts that become new objects (docs/toa-commands.md 5.2):
/// a copy of each, with the names it gets now, in a temporary directory; one call per type, with
/// that directory and `places` as places to find objects. The problems (with the paths of the
/// drafts), and what was not checked.
fn type_checks(
    planned: &[Planned],
    drafts: &BTreeMap<String, Draft>,
    places: &[PathBuf],
    tools: &Tools,
    force: bool,
) -> Result<(Vec<Problem>, Unchecked), Stop> {
    let mut incomplete: Vec<String> = Vec::new();
    let mut by_prefix: BTreeMap<String, Vec<&Planned>> = BTreeMap::new();
    for p in planned.iter().filter(|p| matches!(p.outcome, Outcome::New)) {
        by_prefix.entry(drafts[&p.draft].prefix.clone()).or_default().push(p);
    }
    let mut problems = Vec::new();
    let mut unchecked = Vec::new();
    if by_prefix.is_empty() {
        return Ok((problems, unchecked));
    }
    // every copy of the batch first: a check of one type may look at objects of another
    let tmp = crate::tmp::TempDir::new_in(&std::env::temp_dir()).map_err(io)?;
    for p in planned.iter().filter(|p| matches!(p.outcome, Outcome::New)) {
        let dir = tmp.path().join(&p.object);
        for (f, b) in &p.prepared.files {
            let to = dir.join(f);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            std::fs::write(&to, b).map_err(io)?;
        }
    }
    for (prefix, ps) in &by_prefix {
        let names: Vec<&str> = ps.iter().map(|p| p.draft.as_str()).collect();
        let tool = crate::tools::file_name(prefix);
        let copies: Vec<PathBuf> = ps.iter().map(|p| tmp.path().join(&p.object)).collect();
        let mut w = vec![tmp.path().to_path_buf()];
        w.extend(places.iter().cloned());
        match tools.check(prefix, &w, &copies) {
            Err(why) => unchecked.push((format!("the type check of {} by {tool}", names.join(", ")), why)),
            Ok(c) => {
                for mut x in c.problems {
                    // the copy's path becomes the draft's
                    for p in ps {
                        let copy = shown(&tmp.path().join(&p.object));
                        if x.path.starts_with(&copy) || x.more.object.as_deref() == Some(p.object.as_str()) {
                            x.path = x.path.replacen(&copy, &shown(&drafts[&p.draft].path), 1);
                            x.more.object = Some(p.draft.clone());
                        }
                    }
                    problems.push(if force { x.forced() } else { x });
                }
                unchecked.extend(c.unchecked);
                // not done is not done: no problem `-f` could let pass (3.5)
                if let Some(why) = c.incomplete {
                    incomplete.push(format!("the type check of {} could not be done: {why}", names.join(", ")));
                }
            }
        }
    }
    if !incomplete.is_empty() {
        return Err(Stop::Incomplete(incomplete.join("; ")));
    }
    Ok((problems, unchecked))
}

/// The readable names the type tools suggest for the drafts that become new objects
/// (docs/toa-commands.md 5.2): a copy of each under its draft name (its tag is the short name the
/// type specifications ask of the user), with the copies of [`type_checks`] to find what it
/// names. Draft name to readable name; nothing when no tool is there.
fn suggested_labels(
    planned: &[Planned],
    drafts: &BTreeMap<String, Draft>,
    places: &[PathBuf],
    tools: &Tools,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let new: Vec<&Planned> = planned.iter().filter(|p| matches!(p.outcome, Outcome::New)).collect();
    if new.is_empty() {
        return out;
    }
    let Ok(tmp) = crate::tmp::TempDir::new_in(&std::env::temp_dir()) else { return out };
    let objects = tmp.path().join("objects");
    let named = tmp.path().join("drafts");
    let mut by_prefix: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for p in &new {
        for (dir, n) in [(&objects, &p.object), (&named, &p.draft)] {
            for (f, b) in &p.prepared.files {
                let to = dir.join(n).join(f);
                if to.parent().is_some_and(|d| std::fs::create_dir_all(d).is_err()) || std::fs::write(&to, b).is_err() {
                    return out;
                }
            }
        }
        by_prefix.entry(drafts[&p.draft].prefix.clone()).or_default().push(named.join(&p.draft));
    }
    let mut w = vec![objects];
    w.extend(places.iter().cloned());
    for (prefix, targets) in by_prefix {
        if let Ok(m) = tools.labels(&prefix, &w, &targets) {
            out.extend(m);
        }
    }
    out
}

/// Where the type tools look for the objects the drafts name (5.2): the directory of the drafts,
/// the repository, and the workspace the sealing was given.
fn tool_places(s: &Setting, dir: &Path, opts: &SealOptions) -> Vec<PathBuf> {
    let mut places = vec![dir.to_path_buf()];
    for p in std::iter::once(&s.base).chain(&opts.lists).chain(&opts.lookup) {
        if !places.contains(p) {
            places.push(p.clone());
        }
    }
    places
}

/// Plan, then check by the type tools: what sealing and freezing share. With `names_only`, only
/// the names are computed (7.6), and no type tool is called.
#[allow(clippy::type_complexity)]
fn plan_and_check(
    s: &mut Setting,
    dir: &Path,
    drafts: &BTreeMap<String, Draft>,
    order: &[String],
    existing: &BTreeSet<PathBuf>,
    opts: &SealOptions,
    names_only: bool,
) -> Result<(Vec<Planned>, Vec<Problem>, Vec<(String, String)>), Stop> {
    let planned = plan(s, drafts, order, existing, opts.force, names_only).map_err(Stop::Problems)?;
    let mut warnings: Vec<Problem> = planned.iter().flat_map(|p| p.prepared.notes.clone()).collect();
    let mut unchecked: Vec<(String, String)> = planned.iter().flat_map(|p| p.prepared.unchecked.clone()).collect();
    if !names_only {
        let places = tool_places(s, dir, opts);
        let (ps, u) = type_checks(&planned, drafts, &places, &opts.tools(), opts.force)?;
        unchecked.extend(u);
        if toa_core::problem::has_errors(&ps) {
            return Err(Stop::Problems(ps));
        }
        warnings.extend(ps);
    }
    Ok((planned, warnings, unchecked))
}

/// What [`select`] gives: the drafts and objects found, the drafts read, those that could not be,
/// the drafts chosen, and their order.
type Selected = (Scan, BTreeMap<String, Draft>, Unread, BTreeSet<String>, Vec<String>);

/// Read the drafts placed directly in `dir`, choose those to work on and order them (steps 1 and
/// 2 of 7.1).
fn select(dir: &Path, opts: &SealOptions, check_objects: bool) -> Result<Selected, Stop> {
    let found =
        scan_direct(dir).map_err(|e| Stop::Io { message: format!("reading {}: {e}", shown(dir)), restored: true })?;
    let mut problems = Vec::new();
    if check_objects {
        // step 1: objects whose content does not match their names stop everything
        for o in &found.objects {
            match crate::fs::verify_dir(o) {
                Ok(v) if !toa_core::problem::has_errors(&v.problems) => {}
                Ok(v) => problems.push(problem(
                    "E_SEAL_CHANGED",
                    shown(o),
                    format!(
                        "an object directory whose content does not match its name, or not well-formed ({}); it may be \
                         someone else's object that was changed: make a draft of it or restore it",
                        v.problems.first().map(|p| p.to_string()).unwrap_or_default()
                    ),
                )),
                Err(e) => problems.push(problem("E_SEAL_READ", shown(o), e.to_string())),
            }
        }
    }
    let (drafts, unread, ps) = read_drafts(&found, &opts.tools());
    problems.extend(ps);
    let (set, ps) = closure(&opts.select, &drafts, &unread, dir);
    problems.extend(ps);
    // step 2: order by what they name
    let order = match topological(&drafts, &set) {
        Ok(o) => o,
        Err(cycle) => {
            problems.push(problem(
                "E_SEAL_CYCLE",
                "",
                format!("the drafts name each other in a cycle: {}", cycle.join(" -> ")),
            ));
            Vec::new()
        }
    };
    if !problems.is_empty() {
        return Err(Stop::Problems(problems));
    }
    Ok((found, drafts, unread, set, order))
}

/// The drafts and objects placed directly in `dir`: "the same directory" of 7.1
/// (docs/toa-commands.md 2.3).
pub fn scan_direct(dir: &Path) -> std::io::Result<Scan> {
    let mut out = Scan::default();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let ft = e.file_type()?;
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let Some(n) = e.file_name().to_str().map(str::to_string) else { continue };
        match name::form(&n) {
            name::Form::Draft => out.drafts.push(e.path()),
            name::Form::Object => out.objects.push(e.path()),
            _ => {}
        }
    }
    out.drafts.sort();
    out.objects.sort();
    Ok(out)
}

// ------------------------------------------------------------------ sealing

/// Seal the drafts placed directly in `dir` (7.1): those selected, with the drafts they name, or
/// all.
pub fn seal(git: &dyn Git, dir: &Path, opts: &SealOptions) -> Result<Sealed, Stop> {
    let mut v = seal_dirs(git, &[(dir.to_path_buf(), opts.select.clone())], opts)?;
    Ok(v.remove(0).1)
}

/// One directory of a sealing, planned and checked; nothing written yet.
struct Job {
    s: Setting,
    drafts: BTreeMap<String, Draft>,
    unread: Unread,
    set: BTreeSet<String>,
    planned: Vec<Planned>,
    labels: BTreeMap<String, String>,
    out: Sealed,
}

/// Seal the drafts of several directories as one sealing (7.1, "it completes, or it changes
/// nothing"): every directory is planned and checked before anything is written, and a failure
/// anywhere restores every draft of every directory. `select` of `opts` is replaced by the one
/// given with each directory. The result of each directory, in the order given.
pub fn seal_dirs(
    git: &dyn Git,
    dirs: &[(PathBuf, Vec<String>)],
    opts: &SealOptions,
) -> Result<Vec<(PathBuf, Sealed)>, Stop> {
    let mut jobs = Vec::new();
    let mut problems = Vec::new();
    for (dir, select) in dirs {
        let o = SealOptions { select: select.clone(), ..opts.clone() };
        match seal_plan(git, dir, &o) {
            Ok(j) => jobs.push((dir.clone(), j)),
            Err(Stop::Problems(ps)) => problems.extend(ps),
            Err(e) => return Err(e),
        }
    }
    if !problems.is_empty() {
        return Err(Stop::Problems(problems));
    }
    let mut journal = Journal::new(opts.dry_run);
    for (_, j) in &mut jobs {
        match seal_write(git, j, &mut journal) {
            Ok(()) => {}
            Err(Stop::Problems(ps)) => {
                let failed = journal.undo();
                if !failed.is_empty() {
                    for f in &failed {
                        eprintln!("toa: {f}");
                    }
                    return Err(Stop::Io { message: "sealing stopped".into(), restored: false });
                }
                return Err(Stop::Problems(ps));
            }
            Err(Stop::Io { message, .. }) => return Err(journal.fail(message)),
            Err(Stop::Git(m) | Stop::Incomplete(m)) => return Err(journal.fail(m)),
        }
        if crate::interrupted() {
            return Err(journal.fail("interrupted".into()));
        }
    }
    let notices = journal.finish();
    if let Some((_, j)) = jobs.last_mut() {
        j.out.notices.extend(notices);
    }
    Ok(jobs.into_iter().map(|(d, j)| (d, j.out)).collect())
}

/// Steps 1 to 3.3 of 7.1 for one directory: read, choose, order, prepare and check its drafts.
fn seal_plan(git: &dyn Git, dir: &Path, opts: &SealOptions) -> Result<Job, Stop> {
    let (mut s, dir) = setting(git, dir, &opts.lookup, &opts.lists)?;
    if !opts.dry_run {
        crate::tmp::clean(&dir);
    }
    let (found, drafts, unread, set, order) = select(&dir, opts, true)?;
    let existing: BTreeSet<PathBuf> = found.objects.iter().cloned().collect();
    let (planned, warnings, mut unchecked) = plan_and_check(&mut s, &dir, &drafts, &order, &existing, opts, false)?;
    let places = tool_places(&s, &dir, opts);
    let labels =
        if opts.dry_run { BTreeMap::new() } else { suggested_labels(&planned, &drafts, &places, &opts.tools()) };
    if s.root.is_none() && planned.iter().any(|p| matches!(p.outcome, Outcome::New)) {
        unchecked.push(no_second_pass());
    }
    Ok(Job { s, drafts, unread, set, planned, labels, out: Sealed { warnings, unchecked, ..Sealed::default() } })
}

/// What is said when a draft is not in a git repository (7.1, step 3.4).
fn no_second_pass() -> (String, String) {
    (
        "the second computation of the hash by git (7.1, step 3.4)".into(),
        "not in a git repository: only the files were hashed; verifying before publication and the library check \
         find what it would have found"
            .into(),
    )
}

/// Steps 3.4 to 3.6 of 7.1 for one directory, into `journal`; the caller undoes it on a failure.
fn seal_write(git: &dyn Git, j: &mut Job, journal: &mut Journal) -> Result<(), Stop> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for p in &j.planned {
        let d = &j.drafts[&p.draft];
        seal_one(git, &mut j.s, d, p, j.labels.get(&p.draft).cloned(), journal, &mut j.out)?;
        map.insert(p.draft.clone(), p.object.clone());
        if crate::interrupted() {
            return Err(Stop::Io { message: "interrupted".into(), restored: true });
        }
    }
    // the other drafts of the directory take the new names (7.1), at the places sealing replaces
    for (n, d) in &j.drafts {
        if j.set.contains(n) || !d.deps_all.iter().any(|x| map.contains_key(x)) {
            continue;
        }
        let mut changed = false;
        for (file, named, bytes) in [
            (tree::MANIFEST.to_string(), &d.named_sealing, Some(&d.manifest_bytes)),
            (tree::type_file(&d.prefix), &d.named_type, d.type_bytes.as_ref()),
        ] {
            let Some(bytes) = bytes else { continue };
            match draft::replace_at(bytes, named, &map, &file) {
                Ok(Some(b)) => {
                    journal.replace_snapshot(&d.path.join(&file), bytes, &b)?;
                    changed = true;
                }
                Ok(None) => {}
                Err(ms) => {
                    j.out.notices.push(format!("{}: its names were not replaced: {}", shown(&d.path), ms.join("; ")))
                }
            }
        }
        if changed {
            j.out.renamed_in.push(d.path.clone());
        }
    }
    for (n, (p, _)) in &j.unread {
        if !j.set.contains(n) {
            j.out.notices.push(format!(
                "{}: not read (its manifest or type file is not written by the rules), so its names were not replaced",
                shown(p)
            ));
        }
    }
    Ok(())
}

/// The content of a draft just renamed to its object name is still what was hashed and checked:
/// an editor may have saved a file in the meantime (7.1). The draft is then restored with the
/// user's edits, and nothing is sealed.
fn still_as_checked(at: &Path, draft: &Path) -> Result<(), Stop> {
    let v = crate::fs::verify_dir(at).map_err(io)?;
    match v.problems.iter().find(|p| p.is_error()) {
        None => Ok(()),
        Some(p) => Err(Stop::Problems(vec![problem(
            "E_SEAL_CHANGED",
            shown(draft),
            format!(
                "the draft changed while it was being sealed ({p}); it is left as it is, with the changes, and \
                 nothing is sealed"
            ),
        )])),
    }
}

/// The draft on disk is still what was read: the same files with the same bytes, the same
/// directories. Else `E_SEAL_CHANGED`, the draft left as it is.
fn unchanged_since_read(d: &Draft) -> Result<(), Stop> {
    let now = crate::fs::read_dir(&d.path).map_err(io)?;
    let problems = |p: &Problem| (p.code.to_owned(), p.path.clone(), p.message.clone());
    if now.files == d.contents.files
        && now.dirs == d.contents.dirs
        && now.executable == d.contents.executable
        && now.problems.iter().map(problems).eq(d.contents.problems.iter().map(problems))
    {
        return Ok(());
    }
    Err(changed_draft(&d.path))
}

fn changed_draft(path: &Path) -> Stop {
    Stop::Problems(vec![problem(
        "E_SEAL_CHANGED",
        shown(path),
        "the draft changed after it was read and checked; it is left as it is, with the changes, and nothing is sealed",
    )])
}

/// Step 3.4 for `-n`: git's tree of the files as they would be at `path`, nothing written.
fn git_pass_dry(git: &dyn Git, root: Option<&Path>, path: &Path, p: &Prepared, exe: &[String]) -> Result<(), Stop> {
    let Some(root) = root else { return Ok(()) };
    let files: Vec<(String, Vec<u8>, bool)> =
        p.files.iter().map(|(f, b)| (f.clone(), b.clone(), exe.contains(f))).collect();
    git_check(git.tree_of_files(root, &rel_in(root, path)?, &files), path, &p.hash, &p.files)
}

fn seal_one(
    git: &dyn Git,
    s: &mut Setting,
    d: &Draft,
    planned: &Planned,
    suggested: Option<String>,
    journal: &mut Journal,
    out: &mut Sealed,
) -> Result<(), Stop> {
    let p = &planned.prepared;
    let object_name = planned.object.clone();
    // before anything is written or set aside: the draft on disk is what was read and checked;
    // an edit saved in the meantime is kept, and nothing of it is sealed (7.1)
    if !journal.dry {
        unchanged_since_read(d)?;
    }
    match &planned.outcome {
        // the object is in this directory already, or an earlier draft of this batch becomes it:
        // the draft is deleted, the object kept (step 3.5)
        Outcome::Existing(at) | Outcome::Twin(at) => {
            merge_into(d, at, journal)?;
            out.merged.push((d.name.clone(), object_name.clone(), at.clone()));
            if let Some(k) = known_at(at) {
                s.machine.add(&object_name, k);
            }
            return Ok(());
        }
        // the object its base names, not changed (7.1)
        Outcome::Back(at) => {
            back_into(d, at, &object_name, journal)?;
            out.back.push((d.name.clone(), object_name.clone(), at.clone()));
            return Ok(());
        }
        Outcome::New => {}
    }
    let new_path = d.path.with_file_name(&object_name);
    // write the files that change
    if p.manifest_bytes != d.manifest_bytes {
        journal.write(&d.path.join(tree::MANIFEST), &p.manifest_bytes).map_err(io)?;
    }
    if let (Some(new), Some(old)) = (&p.type_bytes, &d.type_bytes) {
        if new != old {
            journal.write(&d.path.join(tree::type_file(&d.prefix)), new).map_err(io)?;
        }
    }
    let old_history = d.contents.files.iter().find(|(f, _)| f == tree::HISTORY).map(|(_, b)| b.clone());
    match (&p.history_bytes, &old_history) {
        (Some(h), o) if o.as_ref() != Some(h) => journal.write(&d.path.join(tree::HISTORY), h).map_err(io)?,
        (None, Some(_)) => journal.remove(&d.path.join(tree::HISTORY)).map_err(io)?,
        _ => {}
    }
    // 3.5: rename, with the sidecar files
    let mut old_list = None;
    for (side, suffix) in sidecars(&d.path, &d.name) {
        let to = side.with_file_name(format!("{object_name}{suffix}"));
        if suffix == source::SUFFIX {
            old_list = std::fs::read(&side).ok();
        }
        journal.rename(&side, &to).map_err(io)?;
    }
    journal.rename(&d.path, &new_path).map_err(io)?;
    // the content is what was hashed and checked; 3.4: the second computation by git, on the
    // path of the object (with -n, of the files as they would be there)
    if journal.dry {
        git_pass_dry(git, s.root.as_deref(), &new_path, p, &d.contents.executable)?;
    } else {
        still_as_checked(&new_path, &d.path)?;
        git_pass(git, s.root.as_deref(), &new_path, &p.hash, &p.files)?;
    }
    // 3.6: its source list
    s.machine.add(
        &object_name,
        Known { path: Some(new_path.clone()), manifest: Some(p.manifest.clone()), history: p.history.clone() },
    );
    // a label written for the draft in its own list is kept; else the type tool's suggestion
    let own = old_list
        .as_deref()
        .and_then(|b| {
            let lines = source::read(b, false, Kind::Other, source::MAX_SIDECAR_LIST, "").lines;
            source::merged_objects(&lines).into_iter().find(|o| o.object == d.name || o.object == object_name)?.label
        })
        .or(suggested);
    let list = source_list(&object_name, Some(&p.manifest), old_list.as_deref(), own, &mut s.machine, &s.base);
    let list_path = new_path.with_file_name(format!("{object_name}{}", source::SUFFIX));
    journal.write_in_existing_dir(&list_path, list.as_bytes()).map_err(io)?;
    out.objects.push((d.name.clone(), object_name, new_path));
    Ok(())
}

/// A draft whose object is in its directory already (7.1, step 3.5): its notes go into the
/// object's notes (the same name with other content is an error), its source list is deleted,
/// and the draft is deleted. The object's own source list is not rewritten.
fn merge_into(d: &Draft, object: &Path, journal: &mut Journal) -> Result<(), Stop> {
    let at = shown(&d.path);
    let object_name = leaf(object);
    let notes = d.path.with_file_name(format!("{}{}", d.name, lib::NOTES_SUFFIX));
    if crate::fs::is_real_dir(&notes) {
        let target = object.with_file_name(format!("{object_name}{}", lib::NOTES_SUFFIX));
        // every note, at any depth below, by its path in the notes (4.1); one of the same path
        // in the object's notes must be the same bytes, and a link is no note
        let differs = |what: String| Stop::Problems(vec![problem("E_SEAL_NOTES", &at, what)]);
        let mut moves = Vec::new();
        let mut dirs = Vec::new();
        let mut todo: Vec<String> = vec![String::new()];
        while let Some(rel) = todo.pop() {
            let here = if rel.is_empty() { notes.clone() } else { notes.join(&rel) };
            for e in std::fs::read_dir(&here).map_err(io)? {
                let e = e.map_err(io)?;
                let n = e.file_name().to_string_lossy().to_string();
                let r = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
                let (from, to) = (e.path(), target.join(&r));
                if crate::fs::is_real_dir(&from) {
                    if std::fs::symlink_metadata(&to).is_ok() && !crate::fs::is_real_dir(&to) {
                        return Err(differs(format!("the notes {r} are a directory, the object's are not")));
                    }
                    dirs.push(to);
                    todo.push(r);
                } else if crate::fs::is_real_file(&from) {
                    match std::fs::symlink_metadata(&to) {
                        Err(_) => moves.push((from, to)),
                        Ok(_) if crate::fs::is_real_file(&to) => {
                            let limit = lib::MAX_NOTE.max(1);
                            let mine = crate::fs::read_plain(&from, limit).map_err(io)?;
                            if crate::fs::read_plain(&to, limit).map_err(io)? != mine {
                                return Err(differs(format!(
                                    "the note {r} differs from the object's note of that name"
                                )));
                            }
                        }
                        Ok(_) => return Err(differs(format!("the object's note {r} is no plain file"))),
                    }
                } else {
                    return Err(differs(format!("the note {r} is no plain file: a link is no note")));
                }
            }
        }
        journal.mkdir_in_existing_dir(&target).map_err(io)?;
        for d in dirs {
            journal.mkdir(&d).map_err(io)?;
        }
        for (from, to) in moves {
            journal.rename(&from, &to).map_err(io)?;
        }
        journal.set_aside(&notes).map_err(io)?;
    }
    let list = d.path.with_file_name(format!("{}{}", d.name, source::SUFFIX));
    if crate::fs::is_real_file(&list) {
        journal.remove(&list).map_err(io)?;
    }
    journal.set_aside(&d.path).map_err(io)
}

/// The object B a draft is, not changed (7.1): its `base` (after the names of `map` are put in)
/// names B, found on this machine and verified; on a copy, `base` is put back to what B writes
/// (only the characters of the value), or its line `base: B` is removed when B has none; the name
/// this copy would get now is B. `None` when any of this does not hold.
fn original(d: &Draft, map: &BTreeMap<String, String>, machine: &mut Machine) -> Option<(String, PathBuf, Node)> {
    // a draft read with problems (a link, a name that is not UTF-8) is never "not changed": what
    // is in it beyond the files read would be deleted with it (7.1)
    if !d.contents.problems.is_empty() {
        return None;
    }
    // the names put in where sealing puts them: a sealed manifest keeps its other names, so a
    // name of another draft there still stops it (E_SEAL_SEALED_NAME)
    let mb = draft::replace_at(&d.manifest_bytes, &d.named_sealing, map, tree::MANIFEST)
        .ok()?
        .unwrap_or_else(|| d.manifest_bytes.clone());
    let root = manifest::parse(&mb).ok()?;
    let b = object::base(&root).filter(|b| name::is_object_name(b) && name::prefix_of(b) == Some(&d.prefix))?;
    let k = machine.get(&b)?;
    let at = k.path.clone()?;
    let bm = k.manifest.as_ref()?;
    let copy = match object::base(bm) {
        Some(x) => {
            let named: Vec<Named> = object::naming(&root).into_iter().filter(|n| n.path == "base").collect();
            let back: BTreeMap<String, String> = [(b.clone(), x)].into();
            draft::replace_at(&mb, &named, &back, tree::MANIFEST).ok()??
        }
        None => draft::without_base_line(&mb, &root, &b)?,
    };
    let tf = tree::type_file(&d.prefix);
    let type_bytes = match &d.type_bytes {
        Some(t) => Some(draft::replace_at(t, &d.named_type, map, &tf).ok()?.unwrap_or_else(|| t.clone())),
        None => None,
    };
    let mut files: Vec<(String, Vec<u8>)> = d
        .contents
        .files
        .iter()
        .filter(|(p, _)| p != tree::HISTORY)
        .map(|(p, x)| {
            if p == tree::MANIFEST {
                (p.clone(), copy.clone())
            } else if *p == tf {
                (p.clone(), type_bytes.clone().unwrap_or_default())
            } else {
                (p.clone(), x.clone())
            }
        })
        .collect();
    // history.json from B's base is B's own
    if object::base(bm).is_some() {
        files.push((tree::HISTORY.to_string(), std::fs::read(at.join(tree::HISTORY)).ok()?));
        files.sort();
    }
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, x)| (p.as_str(), x.as_slice())).collect();
    let dirs: Vec<&str> = d.contents.dirs.iter().map(String::as_str).collect();
    let exe: Vec<&str> = d.contents.executable.iter().map(String::as_str).collect();
    let hash = object::verify_files(&d.name, &refs, &dirs, &exe).hash?;
    let bm = bm.clone();
    (name::object_name(&d.prefix, &hash) == b).then_some((b, at, bm))
}

/// A draft not changed (7.1): it and its source list are removed and the object `b` at `at` is
/// used. Its notes go into the notes of `b` when `b` is in the same directory; else they are
/// renamed to the notes of `b` and left where they are.
fn back_into(d: &Draft, at: &Path, b: &str, journal: &mut Journal) -> Result<(), Stop> {
    let same = |x: &Path| std::fs::canonicalize(x.parent().unwrap_or(Path::new("."))).ok();
    if same(at).is_some() && same(at) == same(&d.path) {
        return merge_into(d, at, journal);
    }
    let notes = d.path.with_file_name(format!("{}{}", d.name, lib::NOTES_SUFFIX));
    if crate::fs::is_real_dir(&notes) {
        journal.rename(&notes, &d.path.with_file_name(format!("{b}{}", lib::NOTES_SUFFIX))).map_err(io)?;
    }
    let list = d.path.with_file_name(format!("{}{}", d.name, source::SUFFIX));
    if crate::fs::is_real_file(&list) {
        journal.remove(&list).map_err(io)?;
    }
    journal.set_aside(&d.path).map_err(io)
}

/// Why git's tree differs from the files: the paths that differ.
fn differences(t: &crate::git::DirTree, files: &[(String, Vec<u8>)]) -> String {
    if t.files.is_empty() {
        return "often a file ignored by .gitignore, an executable file, or converted line ends".into();
    }
    let mut why = Vec::new();
    let mut in_git = BTreeSet::new();
    for (path, mode, id) in &t.files {
        in_git.insert(path.clone());
        match files.iter().find(|(p, _)| p == path) {
            None => why.push(format!("{path} is only in git's tree")),
            Some((_, b)) => {
                let mine = toa_core::hash::blob_id(toa_core::hash::Algorithm::Sha1, b).map(|i| toa_core::hash::hex(&i));
                if mine.ok().as_deref() != Some(id.as_str()) {
                    why.push(format!("{path} differs (converted line ends? a filter?)"));
                }
            }
        }
        if mode == "100755" {
            why.push(format!("{path} is executable"));
        }
    }
    for (p, _) in files {
        if !in_git.contains(p) {
            why.push(format!("{p} is not in git's tree (ignored by .gitignore?)"));
        }
    }
    if why.is_empty() {
        "the trees differ".into()
    } else {
        why.join("; ")
    }
}

// ------------------------------------------------------------------ freezing

/// What freezing did, or would do with `dry_run`: for each draft, the name of the object frozen
/// from it ("the name sealing it now would give", 7.6), and where it is.
#[derive(Debug, Default)]
pub struct Frozen {
    /// Draft name, object name, the object's path; and whether it was there already.
    pub objects: Vec<(String, String, PathBuf, bool)>,
    /// The drafts not changed (7.1), of those above: the object used is the original one.
    pub back: BTreeSet<String>,
    pub notices: Vec<String>,
    /// Warnings, and errors let pass with `-f`.
    pub warnings: Vec<Problem>,
    /// What was not checked this time: what, and why.
    pub unchecked: Vec<(String, String)>,
}

impl Frozen {
    /// Draft name to object name.
    pub fn map(&self) -> BTreeMap<String, String> {
        self.objects.iter().map(|(d, o, _, _)| (d.clone(), o.clone())).collect()
    }
}

/// Freeze the drafts selected among those placed directly in `dir`, and those they name, level
/// by level down (7.1): each is copied, the copy sealed and put beside the draft; the drafts and
/// their sidecar files stay as they are. With `dry_run`, nothing is written; with `names_only` too,
/// only the names are computed (7.6).
pub fn freeze(git: &dyn Git, dir: &Path, opts: &SealOptions) -> Result<Frozen, Stop> {
    let (mut s, dir) = setting(git, dir, &opts.lookup, &opts.lists)?;
    if !opts.dry_run {
        crate::tmp::clean(&dir);
    }
    let (_, drafts, _, _, order) = select(&dir, opts, false)?;
    let names_only = opts.names_only && opts.dry_run;
    let (planned, warnings, unchecked) =
        plan_and_check(&mut s, &dir, &drafts, &order, &BTreeSet::new(), opts, names_only)?;
    // the readable names suggested, as sealing writes them (5.2)
    let labels = if opts.dry_run {
        BTreeMap::new()
    } else {
        suggested_labels(&planned, &drafts, &tool_places(&s, &dir, opts), &opts.tools())
    };
    let mut journal = Journal::new(opts.dry_run);
    let mut out = Frozen { warnings, unchecked, ..Frozen::default() };
    if !names_only && s.root.is_none() && planned.iter().any(|p| matches!(p.outcome, Outcome::New)) {
        out.unchecked.push(no_second_pass());
    }
    for p in &planned {
        let d = &drafts[&p.draft];
        match freeze_one(git, &mut s, d, p, labels.get(&p.draft).cloned(), names_only, &mut journal, &mut out) {
            Ok(()) => {}
            Err(Stop::Problems(ps)) => {
                let failed = journal.undo();
                if !failed.is_empty() {
                    return Err(Stop::Io { message: failed.join("; "), restored: false });
                }
                return Err(Stop::Problems(ps));
            }
            Err(Stop::Io { message, .. }) => return Err(journal.fail(message)),
            Err(Stop::Git(m) | Stop::Incomplete(m)) => return Err(journal.fail(m)),
        }
        if crate::interrupted() {
            return Err(journal.fail("interrupted".into()));
        }
    }
    for f in journal.finish() {
        out.notices.push(f);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn freeze_one(
    git: &dyn Git,
    s: &mut Setting,
    d: &Draft,
    planned: &Planned,
    suggested: Option<String>,
    names_only: bool,
    journal: &mut Journal,
    out: &mut Frozen,
) -> Result<(), Stop> {
    let p = &planned.prepared;
    let object_name = planned.object.clone();
    match &planned.outcome {
        // the object its base names, not changed (7.1): nothing is copied, that object is used
        Outcome::Back(at) => {
            out.objects.push((d.name.clone(), object_name, at.clone(), true));
            out.back.insert(d.name.clone());
            return Ok(());
        }
        // an earlier draft of this batch becomes the same object
        Outcome::Twin(at) => {
            out.objects.push((d.name.clone(), object_name, at.clone(), true));
            return Ok(());
        }
        // there already (the design did not change): used once it verifies, never overwritten
        Outcome::Existing(at) => {
            return match known_at(at) {
                Some(k) => {
                    s.machine.add(&object_name, k);
                    out.objects.push((d.name.clone(), object_name, at.clone(), true));
                    Ok(())
                }
                None => Err(Stop::Problems(vec![problem(
                    "E_SEAL_CHANGED",
                    shown(at),
                    "the object frozen before is there, but its content does not match its name; it is not overwritten",
                )])),
            };
        }
        Outcome::New => {}
    }
    let target = d.path.with_file_name(&object_name);
    if journal.dry && !names_only {
        git_pass_dry(git, s.root.as_deref(), &target, p, &d.contents.executable)?;
    }
    if !journal.dry {
        // a copy (never a link) of the bytes checked, written in a temporary directory beside the
        // draft and renamed into place; then 3.4, on the path of the object
        let parent = d.path.parent().unwrap_or(Path::new("."));
        let tmp = crate::tmp::name_in(parent).map_err(io)?;
        let mut r = Ok(());
        for (f, b) in &p.files {
            r = journal.write(&tmp.join(f), b).map_err(io);
            if r.is_err() {
                break;
            }
        }
        let r = r
            .and_then(|_| journal.rename(&tmp, &target).map_err(io))
            .and_then(|_| git_pass(git, s.root.as_deref(), &target, &p.hash, &p.files));
        // on a failure the name stays held until the journal has undone what it holds, at the end
        // of the run (Gemini R8-38): no other run takes it for a leftover in between
        if r.is_ok() {
            crate::tmp::done(parent);
        }
        r?;
        s.machine.add(
            &object_name,
            Known { path: Some(target.clone()), manifest: Some(p.manifest.clone()), history: p.history.clone() },
        );
        // a label written for the draft in its own list is kept; else the type tool's suggestion
        let own = std::fs::read(d.path.with_file_name(format!("{}{}", d.name, source::SUFFIX))).ok().and_then(|b| {
            let lines = source::read(&b, false, Kind::Other, source::MAX_SIDECAR_LIST, "").lines;
            source::merged_objects(&lines).into_iter().find(|o| o.object == d.name)?.label
        });
        let list = source_list(&object_name, Some(&p.manifest), None, own.or(suggested), &mut s.machine, &s.base);
        journal
            .write(&target.with_file_name(format!("{object_name}{}", source::SUFFIX)), list.as_bytes())
            .map_err(io)?;
    }
    out.objects.push((d.name.clone(), object_name, target, false));
    Ok(())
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
