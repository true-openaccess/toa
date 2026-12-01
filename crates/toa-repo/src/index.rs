//! `toa index` (docs/toa-commands.md 3.8): read every library the workspace includes, and write
//! the index of `doc/index-format.md` (format 4).
//!
//! - A library on this machine (a `local` source, or `-w DIR`) is read as a directory; one given
//!   by its address is fetched as 3.6 fetches, into a temporary repository that is removed
//!   afterwards, and read from git's listing. No commit is read: the history of a library does
//!   not change what the index says, only what is there now.
//! - **Verified:** from git's listing (7.4) or, on this machine, from the files: each new object's
//!   files are read once for its hash.
//! - **Run again:** the libraries' lists and sidecar files are read again every time; an object's
//!   own files, which its name fixes, only when the object is new (or with `--full`).
//! - **Dates:** each object and each place has the time the index first saw it (`first_seen`):
//!   the start of that run. Kept in the output directory from run to run.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use toa_core::hash::{self, Algorithm};
use toa_core::library::{self as lib, Listed, Sidecar};
use toa_core::source::{self, Kind, Line, Source};
use toa_core::{history, manifest, name, object, tree, Problem};

use crate::git::Git;
use crate::library;

/// The version of the format written (4: no commits, `first_seen`; docs/toa-commands.md 3.8).
pub const FORMAT: u64 = 4;
/// Bumped whenever `state.json` keeps more of a library, or keeps it otherwise.
const KEPT: u64 = 12;
/// Notes at most this large are written into the index as they are.
pub const MAX_INLINE_NOTE: u64 = 64 * 1024;
/// The files of the index in its directory; other files there are not touched.
const ENTRIES: &[&str] = &["index.json", "libraries", "objects", "problems.jsonl", "state.json"];

/// Asked before connecting to a host the user did not write (2.5); `false` is not allowed.
pub type Ask<'a> = Box<dyn FnMut(&str) -> bool + 'a>;

/// What to index, and how.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The workspace lists: their include lines with sources are the libraries.
    pub lists: Vec<PathBuf>,
    /// Libraries given as directories of this machine (`-w DIR`).
    pub dirs: Vec<PathBuf>,
    /// Libraries given by address (`-w ADDRESS`).
    pub addresses: Vec<String>,
    /// The directory the index is written into.
    pub out: PathBuf,
    pub full: bool,
    pub follow_includes: bool,
    pub offline: bool,
    /// Hosts allowed besides those written in the workspace lists.
    pub allowed: BTreeSet<String>,
    /// The tool, for `index.json`.
    pub tool: String,
    /// Where the temporary repository goes: the system's temporary directory.
    pub store_in: PathBuf,
    /// The start of the run, seconds since 1970 (`first_seen`); `None` for now.
    pub now: Option<i64>,
}

/// What reading one library gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryRun {
    pub key: String,
    pub address: Option<String>,
    pub ok: bool,
    pub objects: usize,
    /// Objects not there the last time.
    pub new: usize,
    /// Objects there the last time and gone.
    pub gone: usize,
    /// Why it could not be read.
    pub why: Option<String>,
    /// The host that was not allowed.
    pub host: Option<String>,
}

/// What the run did.
#[derive(Debug, Default)]
pub struct Outcome {
    pub libraries: Vec<LibraryRun>,
    pub objects: usize,
    pub valid: usize,
    pub problems: Vec<Value>,
    /// Why the dates of the last run were not read (`state.json` there and not readable): the
    /// times first seen start again from this run.
    pub dates_lost: Option<String>,
}

impl Outcome {
    /// The libraries that could not be read this time.
    pub fn unreadable(&self) -> Vec<&LibraryRun> {
        self.libraries.iter().filter(|l| !l.ok).collect()
    }
}

// ------------------------------------------------------------------ what one library holds

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Note {
    file: String,
    size: u64,
    text: Option<String>,
}

/// A file of the timestamp proofs beside a copy (4.3): only its path, kind and size; the proof is
/// not checked, and what the directory holds is not restricted.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Stamp {
    /// Relative to the `.stamps/` directory, `/` between levels.
    file: String,
    /// A hint guessed from the extension of its name: `opentimestamps` (`.ots`), `rfc3161`
    /// (`.tsr`), else `other`.
    kind: String,
    size: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Loc {
    name: String,
    path: String,
    first_seen: String,
    notes: Vec<Note>,
    stamps: Vec<Stamp>,
    source_list: Option<String>,
    /// The `label` of the object's line: in the library list or its volumes first, else in the
    /// source list beside it (only shown, never used to find anything; 5.1).
    label: Option<String>,
    /// Whether the library list (or a volume) marks the object `latest` (5.2).
    latest: bool,
    problems: Vec<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Removal {
    name: String,
    path: String,
    first_seen: String,
    valid: bool,
    /// Its history and base were compared with the object itself, or with a record confirmed so
    /// before: only then is its history verified (4.2, 8.3); else it is declared.
    #[serde(default)]
    confirmed: bool,
    record: Value,
    history: Vec<String>,
    base: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct FileRow {
    path: String,
    size: u64,
    blob: String,
    sha256: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct Reference {
    name: String,
    at: String,
    /// `dependency` (`dependencies.toa`) or `reference` (`references.toa`), 3.3.
    kind: String,
}

/// What reading an object's files gives; fixed by its name.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Analysis {
    sha256: Option<String>,
    manifest: Option<Value>,
    /// The type file `<prefix>.yaml`, as JSON (3.5).
    type_file: Option<Value>,
    /// The title to show: `title` (3.2.1).
    title: Option<String>,
    /// The objects of `dependencies.toa` and `references.toa`.
    references: Vec<Reference>,
    /// `base`, when there is one (3.4).
    base: Vec<String>,
    history: Vec<String>,
    /// The generation: the length of the history plus one (3.4).
    generation: u64,
    files: Vec<FileRow>,
}

/// One library as read, kept in `state.json` for the next run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct LibData {
    key: String,
    #[serde(default)]
    local: bool,
    groups: Vec<String>,
    address: Option<String>,
    branch: String,
    readable: bool,
    library_yaml: Option<Value>,
    includes: Vec<Value>,
    problems: Vec<Value>,
    locations: Vec<Loc>,
    removals: Vec<Removal>,
    analysis: BTreeMap<String, Analysis>,
    /// Objects there the last time and gone now: each with the path of its removal record here.
    #[serde(default)]
    gone: Vec<(String, Option<String>)>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(rename = "toa-index")]
    format: u64,
    /// What this tool keeps of each library; a previous run that kept less is not reused.
    #[serde(default)]
    kept: u64,
    libraries: BTreeMap<String, LibData>,
    /// Each object name, and when the index first saw it.
    #[serde(default)]
    seen: BTreeMap<String, String>,
}

/// A problem as the index writes it: as a `diag` record (docs/toa-commands.md 2.6), the section
/// of the standard under `spec`.
fn pv(p: &Problem) -> Value {
    let mut v = serde_json::to_value(p).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        let s = m.remove("section").unwrap_or(Value::Null);
        m.insert("spec".into(), s);
    }
    v
}

fn is_error(v: &Value) -> bool {
    v["level"] == "error"
}

// ------------------------------------------------------------------ which libraries

/// A library to read: from an include line of a workspace list (or of a library list), or given.
#[derive(Debug, Clone)]
struct Spec {
    key: String,
    group: Option<String>,
    address: Option<String>,
    local: Option<PathBuf>,
    branch: String,
    depth: usize,
}

/// A file-name-safe key from an address: its host and path, other characters made `-`.
fn key_of_address(a: &str) -> String {
    let rest = a.split_once("://").map_or(a, |(_, r)| r);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    let mut k: String = rest
        .trim_end_matches('/')
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    k = k.trim_matches('-').to_string();
    if k.is_empty() {
        "library".into()
    } else {
        k.chars().take(64).collect()
    }
}

fn specs_of(lines: &[Line], base: &Path, parent: Option<&Spec>) -> Vec<Spec> {
    let mut out = Vec::new();
    for l in lines {
        let Line::Include(inc) = l else { continue };
        if inc.sources.is_empty() {
            continue;
        }
        let address = inc.sources.iter().find_map(|s| match s {
            Source::Git { git, .. } => Some(git.clone()),
            _ => None,
        });
        // a local checkout only for the user's own list (5.3: in a library's list a local path
        // is a place inside that library)
        let local = if parent.is_none() {
            inc.sources.iter().find_map(|s| match s {
                Source::Local(p) => Some(if source::is_absolute_local(p) { PathBuf::from(p) } else { base.join(p) }),
                _ => None,
            })
        } else {
            None
        };
        if address.is_none() && local.is_none() {
            continue;
        }
        let group = inc.group.clone();
        let own = group.clone().unwrap_or_else(|| key_of_address(address.as_deref().unwrap_or("library")));
        let key = match parent {
            Some(p) => format!("{}/{own}", p.key),
            None => own,
        };
        out.push(Spec {
            key,
            group,
            address,
            local,
            branch: inc.branch.clone().unwrap_or_else(|| library::DEFAULT_BRANCH.into()),
            depth: parent.map_or(0, |p| p.depth + 1),
        });
    }
    out
}

/// Where a library's files are read from.
enum Src {
    /// A directory of this machine.
    Dir(PathBuf),
    /// The temporary repository, at the head of the publication branch.
    Git { repo: PathBuf, commit: String },
}

/// Why a library could not be read: the reason, and the host not allowed.
struct Unreadable {
    why: String,
    host: Option<String>,
}

struct Indexer<'a, 'b> {
    git: &'a dyn Git,
    opts: &'a Options,
    own_hosts: BTreeSet<String>,
    ask: Option<Ask<'b>>,
    denied: BTreeSet<String>,
    store: Option<crate::git::TemporaryRepo<'a>>,
    now: String,
    out: Outcome,
}

impl Indexer<'_, '_> {
    fn may_connect(&mut self, address: &str) -> Result<(), Unreadable> {
        if self.opts.offline {
            return Err(Unreadable { why: "offline".into(), host: None });
        }
        let Some(host) = source::host_of(address) else {
            return Err(Unreadable { why: format!("{address}: no host"), host: None });
        };
        if self.opts.allowed.contains(&host) || self.own_hosts.contains(&host) {
            return Ok(());
        }
        if !self.denied.contains(&host) && self.ask.as_mut().is_some_and(|a| a(&host)) {
            self.own_hosts.insert(host);
            return Ok(());
        }
        self.denied.insert(host.clone());
        Err(Unreadable {
            why: format!("not allowed to connect to {host} (--allow-host {host}, or -y)"),
            host: Some(host),
        })
    }

    fn open(&mut self, spec: &Spec) -> Result<Src, Unreadable> {
        if let Some(dir) = spec.local.as_ref().filter(|d| d.is_dir()) {
            return Ok(Src::Dir(dir.clone()));
        }
        let Some(address) = spec.address.clone() else {
            // the index is for others to read: the library by its key, never a path of this
            // machine (Fable r7-33)
            return Err(Unreadable {
                why: format!("the directory of the library {} is not there, and it has no git address", spec.key),
                host: None,
            });
        };
        if let Some(w) = source::address_problem(&address) {
            return Err(Unreadable { why: format!("{address}: {w}"), host: None });
        }
        self.may_connect(&address)?;
        // the address the user's git settings rewrite it to: its host needs the permission too
        let to = self.git.effective_address(&address).map_err(|e| Unreadable { why: e.to_string(), host: None })?;
        if to != address {
            if source::address_problem(&to).is_some() {
                return Err(Unreadable {
                    why: format!("{address}: git rewrites it to {to}, not an address toa connects to"),
                    host: None,
                });
            }
            self.may_connect(&to)?;
        }
        if self.store.is_none() {
            let fail = |e: String| Unreadable { why: e, host: None };
            std::fs::create_dir_all(&self.opts.store_in).map_err(|e| fail(e.to_string()))?;
            self.store = Some(
                crate::git::TemporaryRepo::new_in(self.git, &self.opts.store_in).map_err(|e| fail(e.to_string()))?,
            );
        }
        let repo = self.store.as_ref().map(|t| t.path().to_path_buf()).unwrap_or_default();
        let refname = format!("refs/toa/index/{}", crate::fetch::ref_key(&address, &spec.branch));
        let want = format!("refs/heads/{}:{refname}", spec.branch);
        self.git
            .fetch(&repo, &address, &[&want], crate::git::Depth::Latest)
            .map_err(|e| Unreadable { why: format!("{address}: {e}"), host: None })?;
        match self.git.resolve_commit(&repo, &refname) {
            Ok(Some(commit)) => Ok(Src::Git { repo, commit }),
            _ => Err(Unreadable { why: format!("{address}: the branch {} is not there", spec.branch), host: None }),
        }
    }

    fn read_blob(&self, src: &Src, e: &Listed, max: u64) -> Option<Vec<u8>> {
        match src {
            Src::Dir(root) => library::read_in(root, e, max),
            Src::Git { repo, .. } => self.git.read_blob(repo, &e.id, max).ok(),
        }
    }

    /// Read one library, reusing the objects the previous run read in it.
    fn read(&mut self, spec: &Spec, prev: Option<&LibData>) -> LibData {
        let mut d = LibData {
            key: spec.key.clone(),
            groups: spec.group.iter().cloned().collect(),
            address: spec.address.clone(),
            branch: spec.branch.clone(),
            ..Default::default()
        };
        let src = match self.open(spec) {
            Ok(s) => s,
            Err(u) => {
                let mut keep = prev.cloned().unwrap_or(d);
                keep.readable = false;
                let mut p =
                    json!({"level": "error", "code": "E_INDEX_LIBRARY", "spec": "8.3", "path": "", "message": u.why});
                if let Some(h) = &u.host {
                    p["host"] = h.clone().into();
                }
                keep.problems = vec![p];
                self.out.libraries.push(LibraryRun {
                    key: spec.key.clone(),
                    address: spec.address.clone(),
                    ok: false,
                    objects: keep.locations.len(),
                    why: Some(u.why),
                    host: u.host,
                    ..Default::default()
                });
                return keep;
            }
        };
        d.readable = true;
        d.local = matches!(src, Src::Dir(_));
        let limits = library::Limits::default();
        // the analyses of the copies that verified last time only: a broken copy's analysis is
        // not taken again once the copy is mended, so a run and a run with --full give the same
        let reuse: BTreeMap<String, Analysis> = match prev {
            Some(p) if !self.opts.full && p.local == d.local => p
                .analysis
                .iter()
                .filter(|(n, _)| p.locations.iter().any(|l| &l.name == *n && !l.problems.iter().any(is_error)))
                .map(|(n, a)| (n.clone(), a.clone()))
                .collect(),
            _ => BTreeMap::new(),
        };
        let (listing, check) = match &src {
            Src::Dir(root) => match library::check_dir_listed(root, None, &limits, &library::Known::new()) {
                Ok((r, l)) => (Ok(l), r.problems),
                Err(e) => (Err(e), Vec::new()),
            },
            Src::Git { repo, commit } => {
                let l = self.git.list_tree(repo, commit, limits.max_entries).map_err(|e| e.to_string());
                let c = library::check(self.git, repo, commit, None, &limits)
                    .map(|r| r.problems)
                    .unwrap_or_else(|e| vec![Problem::error("E_INDEX_LIBRARY", "8.3", "", e.to_string())]);
                (l, c)
            }
        };
        let listing = match listing {
            Ok(l) => l,
            Err(e) => {
                // what was read last time is kept, marked as not read this time (docs/toa-commands.md
                // 3.8): its objects keep their places and the times first seen
                let p = json!({"level": "error", "code": "E_LIB_LISTING", "spec": "6.4", "path": "", "message": e});
                let mut keep = prev.cloned().unwrap_or(d);
                keep.readable = false;
                keep.problems = vec![p];
                self.out.libraries.push(LibraryRun {
                    key: spec.key.clone(),
                    address: spec.address.clone(),
                    objects: keep.locations.len(),
                    why: Some(e),
                    ..Default::default()
                });
                return keep;
            }
        };
        let found = lib::objects(&listing);
        let by_path: BTreeMap<&str, &Listed> = listing.iter().map(|e| (e.path.as_str(), e)).collect();
        let (labels, marked) = self.list_lines(&src, &by_path);
        let inside =
            |path: &str, o: &str| path == o || (path.starts_with(o) && path.as_bytes().get(o.len()) == Some(&b'/'));
        let seen_before = |name: &str, path: &str| -> Option<String> {
            prev?.locations.iter().find(|l| l.name == name && l.path == path).map(|l| l.first_seen.clone())
        };

        let mut analysed_good: BTreeSet<String> = BTreeSet::new();
        // problems: per object copy, or of the library
        for p in &check {
            if !found.iter().any(|f| inside(&p.path, &f.path)) {
                d.problems.push(pv(p));
            }
        }
        for f in &found {
            let problems: Vec<Value> = check.iter().filter(|p| inside(&p.path, &f.path)).map(pv).collect();
            let notes_dir = format!("{}{}/", f.path, lib::NOTES_SUFFIX);
            let mut notes = Vec::new();
            for e in listing.iter().filter(|e| e.is_blob() && e.path.starts_with(&notes_dir)) {
                let size = e.size.unwrap_or(0);
                let text = (size <= MAX_INLINE_NOTE)
                    .then(|| self.read_blob(&src, e, MAX_INLINE_NOTE))
                    .flatten()
                    .map(|b| String::from_utf8_lossy(&b).into_owned());
                notes.push(Note { file: e.path[notes_dir.len()..].to_string(), size, text });
            }
            let stamps_dir = format!("{}{}/", f.path, lib::STAMPS_SUFFIX);
            let mut stamps: Vec<Stamp> = listing
                .iter()
                .filter(|e| e.is_blob() && e.path.starts_with(&stamps_dir))
                .map(|e| {
                    let file = e.path[stamps_dir.len()..].to_string();
                    let leaf = file.rsplit('/').next().unwrap_or("");
                    let ext = leaf.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
                    let kind = match ext.as_str() {
                        "ots" => "opentimestamps",
                        "tsr" => "rfc3161",
                        _ => "other",
                    };
                    Stamp { file, kind: kind.into(), size: e.size.unwrap_or(0) }
                })
                .collect();
            stamps.sort_by(|a, b| a.file.cmp(&b.file));
            let list = format!("{}{}", f.path, source::SUFFIX);
            let label = labels.get(&f.name).cloned().or_else(|| {
                let e = by_path.get(list.as_str()).filter(|e| e.is_blob())?;
                let b = self.read_blob(&src, e, source::MAX_SIDECAR_LIST as u64)?;
                let r = source::read(&b, false, Kind::Other, source::MAX_SIDECAR_LIST, "");
                source::merged_objects(&r.lines).into_iter().find(|o| o.object == f.name)?.label
            });
            d.locations.push(Loc {
                first_seen: seen_before(&f.name, &f.path).unwrap_or_else(|| self.now.clone()),
                label,
                latest: marked.contains(&f.name),
                name: f.name.clone(),
                path: f.path.clone(),
                notes,
                stamps,
                source_list: by_path.get(list.as_str()).filter(|e| e.is_blob()).map(|_| list),
                problems,
            });
            // the analysis of a copy that verifies, when one does: another copy of the name may be
            // broken (8.3)
            let good = !d.locations.last().is_some_and(|l| l.problems.iter().any(is_error));
            if !d.analysis.contains_key(&f.name) || (good && !analysed_good.contains(&f.name)) {
                let a = match reuse.get(&f.name).filter(|_| good) {
                    Some(a) => a.clone(),
                    None => self.analyse(&src, f, &listing),
                };
                d.analysis.insert(f.name.clone(), a);
                if good {
                    analysed_good.insert(f.name.clone());
                }
            }
        }
        // removal records
        for e in &listing {
            let leaf = e.leaf();
            let Some((base, Some(Sidecar::Removal))) = lib::sidecar_of(leaf) else { continue };
            if !name::is_object_name(base)
                || !e.is_regular_file()
                || lib::inside_sidecar_dir(&e.path)
                || found.iter().any(|f| inside(&e.path, &f.path))
            {
                continue;
            }
            let bytes = self.read_blob(&src, e, lib::MAX_REMOVAL).unwrap_or_default();
            let record = source::read_json(&bytes).unwrap_or(Value::Null);
            let valid = !check.iter().any(|p| p.path == e.path && p.is_error());
            let r = library::read_removal(&bytes, base).ok();
            let first_seen = prev
                .and_then(|p| p.removals.iter().find(|x| x.path == e.path).map(|x| x.first_seen.clone()))
                .unwrap_or_else(|| self.now.clone());
            d.removals.push(Removal {
                name: base.to_string(),
                path: e.path.clone(),
                first_seen,
                valid: valid && r.is_some(),
                confirmed: false,
                record,
                history: r.as_ref().and_then(|r| r.history.clone()).unwrap_or_default(),
                base: r.and_then(|r| r.base).into_iter().collect(),
            });
        }
        // library.yaml and the include lines of the library list
        if let Some(e) = by_path.get(lib::LIBRARY_YAML).filter(|e| e.is_blob()) {
            if let Some(b) = self.read_blob(&src, e, manifest::MAX_BYTES as u64) {
                match manifest::parse(&b) {
                    Ok(n) => d.library_yaml = Some(manifest::to_json(&n)),
                    Err(ps) => d.problems.extend(ps.iter().map(|p| {
                        let mut v = pv(p);
                        v["path"] =
                            format!("{}:{}", lib::LIBRARY_YAML, p.path.strip_prefix("toa.yaml:").unwrap_or(&p.path))
                                .into();
                        v
                    })),
                }
            }
        }
        if let Some(e) = by_path.get(source::LIBRARY_LIST).filter(|e| e.is_blob()) {
            if let Some(b) = self.read_blob(&src, e, source::MAX_VOLUME as u64) {
                for l in source::read(&b, false, Kind::Library, source::MAX_VOLUME, "").lines {
                    if matches!(&l, Line::Include(i) if !i.sources.is_empty()) {
                        let mut v: Value = serde_json::from_str(&source::line_text(&l)).unwrap_or(Value::Null);
                        if let Value::Object(m) = &mut v {
                            let mut with = serde_json::Map::new();
                            with.insert("from".into(), source::LIBRARY_LIST.into());
                            with.extend(std::mem::take(m));
                            *m = with;
                        }
                        d.includes.push(v);
                    }
                }
            }
        }
        // what came and went since the last time (7.5)
        let now: BTreeSet<&str> = d.locations.iter().map(|l| l.name.as_str()).collect();
        let before: Option<BTreeSet<&str>> = prev.map(|p| p.locations.iter().map(|l| l.name.as_str()).collect());
        let new = match &before {
            Some(b) => now.iter().filter(|n| !b.contains(*n)).count(),
            None => now.len(),
        };
        let gone: Vec<(String, Option<String>)> = before
            .iter()
            .flatten()
            .filter(|n| !now.contains(*n))
            .map(|n| (n.to_string(), d.removals.iter().find(|r| r.name == *n).map(|r| r.path.clone())))
            .collect();
        self.out.libraries.push(LibraryRun {
            key: spec.key.clone(),
            address: spec.address.clone(),
            ok: true,
            objects: now.len(),
            new,
            gone: gone.len(),
            ..Default::default()
        });
        d.gone = gone;
        // only the objects still here are kept
        d.analysis.retain(|n, _| now.contains(n.as_str()));
        d
    }

    /// What the library list and the volumes it includes (within 16 levels) say of objects: the
    /// labels, the first line of an object winning, and the objects marked `latest` (5.2).
    fn list_lines(&self, src: &Src, by_path: &BTreeMap<&str, &Listed>) -> (BTreeMap<String, String>, BTreeSet<String>) {
        let mut labels = BTreeMap::new();
        let mut marked = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut todo = vec![(source::LIBRARY_LIST.to_string(), 0usize)];
        while let Some((path, depth)) = todo.pop() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(e) = by_path.get(path.as_str()).filter(|e| e.is_blob()) else { continue };
            let Some(b) = self.read_blob(src, e, source::MAX_VOLUME as u64) else { continue };
            let lines = source::read(&b, false, Kind::Library, source::MAX_VOLUME, "").lines;
            for o in source::merged_objects(&lines).into_iter().filter(|o| !o.removed) {
                if o.latest {
                    marked.insert(o.object.clone());
                }
                if let Some(l) = o.label {
                    labels.entry(o.object).or_insert(l);
                }
            }
            if depth < source::MAX_INCLUDE_DEPTH {
                for l in lines.iter().rev() {
                    if let Line::Include(i) = l {
                        if i.sources.is_empty() {
                            todo.push((i.include.clone(), depth + 1));
                        }
                    }
                }
            }
        }
        (labels, marked)
    }

    /// Read one object's files once: hashes, manifest, type file, references, history.
    fn analyse(&self, src: &Src, f: &lib::Found, listing: &[Listed]) -> Analysis {
        let mut a = Analysis::default();
        let strip = f.path.len() + 1;
        let members: Vec<&Listed> = f.members.iter().map(|&i| &listing[i]).collect();
        let shape_ok = lib::verify_listing(f, listing).is_empty();
        let prefix = name::prefix_of(&f.name).unwrap_or("");
        let tf = tree::type_file(prefix);
        // from an address only the small files 8.3 names are read, their sizes first; here every
        // file, as a stream, for the cross-check hash (2.2)
        let whole = matches!(src, Src::Dir(_));
        let small = |rel: &str| rel == tree::MANIFEST || rel == tf || rel == tree::HISTORY;
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut cross = Some(hash::Dir::new());
        for e in members.iter().filter(|e| e.is_blob()) {
            let rel = e.path.get(strip..).unwrap_or("").to_string();
            let size = e.size.unwrap_or(0);
            let mut row = FileRow { path: rel.clone(), size, blob: e.id.clone(), sha256: None };
            if shape_ok {
                if let Src::Dir(root) = src {
                    match crate::fs::sha256_of(&root.join(&e.path), size) {
                        Ok((plain, blob)) => {
                            row.sha256 = Some(hash::hex(&plain));
                            if let Some(d) = cross.as_mut() {
                                if d.insert_file(&rel, blob).is_err() {
                                    cross = None;
                                }
                            }
                        }
                        Err(_) => cross = None,
                    }
                }
                if small(&rel) && size <= manifest::MAX_BYTES as u64 {
                    if let Some(b) = self.read_blob(src, e, manifest::MAX_BYTES as u64) {
                        if !whole {
                            row.sha256 = hash::digest(Algorithm::Sha256, &b).ok().map(|h| hash::hex(&h));
                        }
                        files.push((rel, b));
                    }
                }
            }
            a.files.push(row);
        }
        a.files.sort_by(|x, y| x.path.cmp(&y.path));
        if whole && shape_ok {
            a.sha256 = cross.and_then(|d| d.id(Algorithm::Sha256).ok()).map(|h| hash::hex(&h));
        }
        let get = |p: &str| files.iter().find(|(r, _)| r == p).map(|(_, b)| b.as_slice());
        if let Some(m) = get(tree::MANIFEST).and_then(|b| manifest::parse(b).ok()) {
            a.title = toa_types::readable::title(Some(&m));
            a.manifest = Some(manifest::to_json(&m));
            // the relations are only base, dependencies and references (3.3.4)
            for (field, kind) in [("dependencies", "dependency"), ("references", "reference")] {
                for (i, n) in object::relations(&m, field).objects().into_iter().enumerate() {
                    if name::is_object_name(&n) {
                        a.references.push(Reference {
                            name: n,
                            at: format!("toa.yaml:{field}/toa/{i}"),
                            kind: kind.into(),
                        });
                    }
                }
            }
            a.base = object::base(&m).filter(|b| name::is_object_name(b)).into_iter().collect();
        }
        if let Some(t) = get(&tf).and_then(|b| manifest::parse_as(b, &tf).ok()) {
            a.type_file = Some(manifest::to_json(&t));
        }
        if let Some(h) = get(tree::HISTORY).and_then(|b| history::read(b).ok()) {
            a.history = h.history;
        }
        a.generation = a.history.len() as u64 + 1;
        a
    }
}

// ------------------------------------------------------------------ across libraries

/// Seconds since 1970 of an ISO 8601 date with an offset, or `Z`.
pub(crate) fn epoch(d: &str) -> Option<i64> {
    let n = |s: &str| s.parse::<i64>().ok();
    let (date, time) = d.split_once('T')?;
    let mut ymd = date.split('-');
    let (y, m, day) = (n(ymd.next()?)?, n(ymd.next()?)?, n(ymd.next()?)?);
    let (clock, offset) = if let Some(c) = time.strip_suffix('Z') {
        (c, 0)
    } else {
        let at = time.rfind(['+', '-'])?;
        let (c, o) = time.split_at(at);
        let sign = if o.starts_with('-') { -1 } else { 1 };
        let (oh, om) = o[1..].split_once(':')?;
        (c, sign * (n(oh)? * 3600 + n(om)? * 60))
    };
    let mut hms = clock.split(':');
    let (h, mi, s) = (n(hms.next()?)?, n(hms.next()?)?, n(hms.next()?.get(..2)?)?);
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + h * 3600 + mi * 60 + s - offset)
}

struct Linked<'a> {
    history: &'a [String],
    base: &'a [String],
}

/// Whether a library read is the one a spec names: the same address and the same publication
/// branch. A library without an address is only ever itself.
fn same_library(l: &LibData, spec: &Spec) -> bool {
    match (&l.address, &spec.address) {
        (Some(a), Some(b)) => l.branch == spec.branch && source::same_address(a, b),
        _ => false,
    }
}

/// A key not taken yet: the one the spec has; else, when the library with that key is another
/// branch of the same repository, the branch added; else the address added; then a number.
fn unique_key(libs: &[LibData], spec: &Spec) -> String {
    // a key names a file `libraries/<key>.json`: two that differ only in case are one file on
    // Windows and macOS
    let taken = |k: &str| libs.iter().any(|l| l.key.eq_ignore_ascii_case(k));
    if !taken(&spec.key) {
        return spec.key.clone();
    }
    let same_repo = libs.iter().any(|l| {
        l.key.eq_ignore_ascii_case(&spec.key)
            && matches!((&l.address, &spec.address), (Some(a), Some(b)) if source::same_address(a, b))
    });
    let first = if same_repo {
        format!("{}-{}", spec.key, key_of_address(&spec.branch))
    } else {
        format!("{}-{}", spec.key, key_of_address(spec.address.as_deref().unwrap_or("x")))
    };
    if !taken(&first) {
        return first;
    }
    (2..).map(|n| format!("{first}-{n}")).find(|k| !taken(k)).unwrap_or(first)
}

/// The libraries to read: the include lines of the workspace lists, then those given.
fn specs(opts: &Options, own_hosts: &mut BTreeSet<String>) -> Result<Vec<Spec>, String> {
    let mut out = Vec::new();
    for l in &opts.lists {
        let ws = crate::fetch::read_workspace(l).map_err(|e| format!("{}: {e}", l.display()))?;
        own_hosts.extend(ws.own_hosts.iter().cloned());
        let base = l.parent().map(Path::to_path_buf).unwrap_or_default();
        out.extend(specs_of(&ws.lines, &base, None));
    }
    for d in &opts.dirs {
        let leaf = d.file_name().and_then(|n| n.to_str()).unwrap_or("library");
        out.push(Spec {
            key: key_of_address(leaf),
            group: None,
            address: None,
            local: Some(d.clone()),
            branch: library::DEFAULT_BRANCH.into(),
            depth: 0,
        });
    }
    for a in &opts.addresses {
        if let Some(h) = source::host_of(a) {
            own_hosts.insert(h);
        }
        out.push(Spec {
            key: key_of_address(a),
            group: None,
            address: Some(a.clone()),
            local: None,
            branch: library::DEFAULT_BRANCH.into(),
            depth: 0,
        });
    }
    Ok(out)
}

/// Build the index into `opts.out`.
pub fn build(git: &dyn Git, opts: &Options, ask: Option<Ask<'_>>) -> Result<Outcome, String> {
    // what a run killed while it put its output in place set aside is put back first: the last
    // index, its times first seen too, is kept (Fable R8-18)
    put_back_aside(&opts.out);
    // a link counts as there, though what it points to is not (Gemini R8-35)
    let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    let out_ok = |p: &Path| p.join("index.json").is_file() || !ENTRIES.iter().any(|e| there(&p.join(e)));
    if opts.out.exists() && !out_ok(&opts.out) {
        return Err(format!(
            "{} holds files of the names of an index but no index.json: it is not written into",
            opts.out.display()
        ));
    }
    // the last run's state: none is a first run; one that cannot be read is said, not passed
    // over, since the times first seen start again
    let mut dates_lost = None;
    let prev_state: State = match std::fs::read(opts.out.join("state.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
        Err(e) => {
            dates_lost = Some(format!("state.json cannot be read: {e}"));
            State::default()
        }
        Ok(b) => match serde_json::from_slice::<State>(&b) {
            Ok(mut s) if s.format == FORMAT => {
                if s.kept != KEPT {
                    for library in s.libraries.values_mut() {
                        library.analysis.clear();
                    }
                }
                s
            }
            Ok(s) => State { seen: s.seen, ..State::default() },
            Err(e) => {
                dates_lost = Some(format!("state.json is not as an index writes it ({e})"));
                State::default()
            }
        },
    };
    let start = opts.now.unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    });
    let mut own_hosts = BTreeSet::new();
    let mut queue = specs(opts, &mut own_hosts)?;
    let mut ix = Indexer {
        git,
        opts,
        own_hosts,
        ask,
        denied: BTreeSet::new(),
        store: None,
        now: utc(start),
        out: Outcome { dates_lost, ..Outcome::default() },
    };
    let mut libs: Vec<LibData> = Vec::new();
    let mut i = 0;
    while i < queue.len() {
        let mut spec = queue[i].clone();
        i += 1;
        // one library, one record: the same address and the same publication branch (5.1); two
        // branches of one repository are two libraries
        if let Some(k) = libs.iter().position(|l| same_library(l, &spec)) {
            if let Some(g) = &spec.group {
                if !libs[k].groups.contains(g) {
                    libs[k].groups.push(g.clone());
                }
            }
            continue;
        }
        spec.key = unique_key(&libs, &spec);
        // what the previous run read under this key, when it was the same library
        let prev = prev_state.libraries.get(&spec.key).filter(|p| {
            p.branch == spec.branch
                && match (&p.address, &spec.address) {
                    (Some(a), Some(b)) => source::same_address(a, b),
                    (a, b) => a.is_none() && b.is_none(),
                }
        });
        let d = ix.read(&spec, prev);
        if opts.follow_includes && spec.depth < source::MAX_INCLUDE_DEPTH {
            let lines: Vec<Line> = d
                .includes
                .iter()
                .filter_map(|v| serde_json::to_string(v).ok())
                .flat_map(|t| source::read(format!("{t}\n").as_bytes(), false, Kind::Other, source::MAX_LINE, "").lines)
                .collect();
            queue.extend(specs_of(&lines, Path::new(""), Some(&spec)));
        }
        libs.push(d);
    }
    ix.store.take();
    confirm_removals(&mut libs, &prev_state);

    // when each object was first seen: kept from run to run
    let mut seen = prev_state.seen.clone();
    for l in &libs {
        for loc in &l.locations {
            let e = seen.entry(loc.name.clone()).or_insert_with(|| loc.first_seen.clone());
            if epoch(&loc.first_seen) < epoch(e) {
                *e = loc.first_seen.clone();
            }
        }
    }
    let files = assemble(&libs, &seen, &mut ix.out, opts, &ix.now);
    let state = State {
        format: FORMAT,
        kept: KEPT,
        libraries: libs.iter().map(|l| (l.key.clone(), l.clone())).collect(),
        seen,
    };
    write_out(&opts.out, &files, &state)?;
    Ok(ix.out)
}

/// Which removal records are confirmed (4.2, 8.3): their history and base are those of the object
/// itself, as a copy that verifies gives them now or gave them the last time, or of a record
/// confirmed the last time. The others hold a history that is only declared.
fn confirm_removals(libs: &mut [LibData], prev: &State) {
    // history, base and license of each object seen whole, or of a record confirmed before (4.2)
    type Said = (Vec<String>, Vec<String>, Option<String>);
    let mut known: BTreeMap<String, Said> = BTreeMap::new();
    let license_of = |m: &Option<Value>| m.as_ref().and_then(|m| m["license"].as_str()).map(str::to_string);
    for l in libs.iter().chain(prev.libraries.values()) {
        for loc in l.locations.iter().filter(|loc| !loc.problems.iter().any(is_error)) {
            if let Some(a) = l.analysis.get(&loc.name) {
                known
                    .entry(loc.name.clone())
                    .or_insert_with(|| (a.history.clone(), a.base.clone(), license_of(&a.manifest)));
            }
        }
    }
    let record_license = |r: &Removal| r.record["license"].as_str().map(str::to_string);
    for l in prev.libraries.values() {
        for r in l.removals.iter().filter(|r| r.valid && r.confirmed) {
            known.entry(r.name.clone()).or_insert_with(|| (r.history.clone(), r.base.clone(), record_license(r)));
        }
    }
    for l in libs.iter_mut() {
        for r in l.removals.iter_mut() {
            let lic = record_license(r);
            r.confirmed =
                r.valid && known.get(&r.name).is_some_and(|(h, b, li)| *h == r.history && *b == r.base && *li == lic);
        }
    }
}

/// The entries of an index a killed run set aside (`.toa-tmp-*/.old/`) where `out` has none of
/// that name: put back, before anything else reads `out`. A run that is still going is left
/// alone: its temporary directory is not a leftover.
fn put_back_aside(out: &Path) {
    for t in crate::tmp::leftovers(out) {
        let aside = t.join(".old");
        if !aside.is_dir() {
            continue;
        }
        for e in ENTRIES {
            let (from, to) = (aside.join(e), out.join(e));
            if std::fs::symlink_metadata(&from).is_ok() && std::fs::symlink_metadata(&to).is_err() {
                let _ = std::fs::rename(&from, &to);
            }
        }
    }
}

/// Write the index into `out`: into a temporary directory inside it first, then each of its
/// entries moved into place, `state.json` last. Other files of `out` are left as they are. When
/// the old entries cannot all be put back after a failure, they are kept where they were set
/// aside, and that is said, never removed.
fn write_out(out: &Path, files: &[(String, Value)], state: &State) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let tmp = crate::tmp::name_in(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let write = || -> std::io::Result<()> {
        for (rel, v) in files {
            let p = tmp.join(rel);
            std::fs::create_dir_all(p.parent().unwrap_or(&tmp))?;
            let mut text = match v {
                Value::String(s) => s.clone(),
                other => serde_json::to_string_pretty(other).unwrap_or_default(),
            };
            if !text.ends_with('\n') {
                text.push('\n');
            }
            std::fs::write(&p, text.as_bytes())?;
        }
        std::fs::write(tmp.join("state.json"), serde_json::to_string(state).unwrap_or_default() + "\n")?;
        for e in ["libraries", "objects"] {
            std::fs::create_dir_all(tmp.join(e))?;
        }
        Ok(())
    };
    let r = write().map_err(|e| format!("writing the index: {e}")).and_then(|_| {
        // the old entries set aside first (a link is removed itself, never followed), the new
        // ones renamed into place; a failure puts the old ones back: the index is the old one
        // or the new one, never half of each (docs/toa-commands.md 2.8)
        let aside = tmp.join(".old");
        std::fs::create_dir(&aside).map_err(|x| format!("{}: {x}", aside.display()))?;
        let mut set_aside: Vec<&str> = Vec::new();
        let mut placed: Vec<&str> = Vec::new();
        // whether every old entry is back in place
        let back = |set_aside: &[&str], placed: &[&str]| -> bool {
            let mut all = true;
            for e in placed {
                all &= std::fs::rename(out.join(e), tmp.join(e)).is_ok();
            }
            for e in set_aside {
                all &= std::fs::rename(aside.join(e), out.join(e)).is_ok();
            }
            all
        };
        let kept =
            |x: String| format!("{x}; the old index could not all be put back: it is kept in {}", aside.display());
        for e in ENTRIES {
            let to = out.join(e);
            let r = match std::fs::symlink_metadata(&to) {
                Ok(m) if m.file_type().is_symlink() => std::fs::remove_file(&to).or_else(|_| std::fs::remove_dir(&to)),
                Ok(_) => std::fs::rename(&to, aside.join(e)).map(|_| set_aside.push(e)),
                Err(_) => Ok(()),
            };
            if let Err(x) = r {
                let m = format!("{}: {x}", to.display());
                return Err(if back(&set_aside, &placed) { m } else { kept(m) });
            }
        }
        for e in ENTRIES {
            if let Err(x) = std::fs::rename(tmp.join(e), out.join(e)) {
                let m = format!("{}: {x}", out.join(e).display());
                return Err(if back(&set_aside, &placed) {
                    format!("{m}; the index is left as it was")
                } else {
                    kept(m)
                });
            }
            placed.push(e);
        }
        Ok(())
    });
    // the old entries set aside go with the temporary directory once the new ones are in place;
    // only what could not be put back after a failure stays, said, for the next run to put back
    // (the Gazettoa line: an index left whole in `.old` by every run)
    let stranded = r.as_ref().is_err_and(|m| m.contains("could not all be put back"));
    if !stranded {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    crate::tmp::done(out);
    r
}

/// Put the libraries together: the files of the index, by path.
fn assemble(
    libs: &[LibData],
    seen: &BTreeMap<String, String>,
    out: &mut Outcome,
    opts: &Options,
    now: &str,
) -> Vec<(String, Value)> {
    // every name the index knows
    let mut present: BTreeMap<&str, Vec<(&LibData, &Loc)>> = BTreeMap::new();
    let mut removals: BTreeMap<&str, Vec<(&LibData, &Removal)>> = BTreeMap::new();
    for l in libs {
        for loc in &l.locations {
            present.entry(loc.name.as_str()).or_default().push((l, loc));
        }
        for r in &l.removals {
            removals.entry(r.name.as_str()).or_default().push((l, r));
        }
    }
    // the analysis of a copy that verifies, when one does (8.3)
    let analysis = |n: &str| {
        let v = present.get(n)?;
        v.iter()
            .find(|(_, loc)| !loc.problems.iter().any(is_error))
            .or_else(|| v.first())
            .and_then(|(l, _)| l.analysis.get(n))
    };
    let valid_at = |locs: &[(&LibData, &Loc)]| locs.iter().any(|(_, loc)| !loc.problems.iter().any(is_error));
    let mut valid: BTreeSet<&str> = present.iter().filter(|(_, v)| valid_at(v)).map(|(k, _)| *k).collect();

    // the cross-check hash per place (8.3)
    let mut alarms = Vec::new();
    let mut sha: BTreeMap<&str, Option<String>> = BTreeMap::new();
    for (n, locs) in &present {
        let values: BTreeSet<String> =
            locs.iter().filter_map(|(l, _)| l.analysis.get(*n).and_then(|a| a.sha256.clone())).collect();
        if values.len() > 1 {
            let places: Vec<Value> = locs
                .iter()
                .map(|(l, loc)| json!({"library": l.key, "path": loc.path, "sha256": l.analysis.get(*n).and_then(|a| a.sha256.clone())}))
                .collect();
            alarms.push(json!({"kind": "sha256-conflict", "name": n, "places": places}));
            sha.insert(n, None);
            valid.remove(n);
        } else {
            sha.insert(n, values.into_iter().next());
        }
    }

    // history, link by link (8.3)
    let link = |n: &str| -> Option<Linked> {
        if valid.contains(n) {
            let a = analysis(n)?;
            return Some(Linked { history: &a.history, base: &a.base });
        }
        // a removal record only when its history was confirmed: else the link is not verified
        let r = removals.get(n)?.iter().find(|(_, r)| r.valid && r.confirmed)?.1;
        Some(Linked { history: &r.history, base: &r.base })
    };
    let mut hist: BTreeMap<&str, Value> = BTreeMap::new();
    let mut verified_of: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut history_invalid: BTreeSet<&str> = BTreeSet::new();
    for n in present.keys() {
        let Some(a) = analysis(n) else { continue };
        let listed = &a.history;
        if a.base.is_empty() {
            hist.insert(
                n,
                json!({"listed": listed, "verified": [], "declared": listed, "nearest": null, "state": "none",
                    "generation": a.generation, "generation_state": "verified"}),
            );
            continue;
        }
        // the generation is the length of the history plus one (3.4): verified with it
        let generation_state = "verified";
        let mut k = 0;
        let mut based: Vec<String> = a.base.clone();
        let mut state = "verified";
        while let Some(parent) = based.first().cloned() {
            if listed.get(k) != Some(&parent) {
                state = "invalid";
                break;
            }
            let Some(l) = link(&parent) else {
                state = if k == 0 { "gap" } else { "partial" };
                break;
            };
            if l.history != &listed[k + 1..] {
                state = "invalid";
                break;
            }
            k += 1;
            based = l.base.to_vec();
        }
        if state == "verified" && k < listed.len() {
            state = "partial";
        }
        let nearest =
            (state == "gap").then(|| listed.iter().find(|h| present.contains_key(h.as_str())).cloned()).flatten();
        if state == "invalid" {
            history_invalid.insert(n);
        }
        let verified: Vec<String> = if state == "invalid" { Vec::new() } else { listed[..k].to_vec() };
        let declared: Vec<String> = listed[verified.len()..].to_vec();
        verified_of.insert(n, verified.clone());
        hist.insert(
            n,
            json!({"listed": listed, "verified": verified, "declared": declared, "nearest": nearest, "state": state,
                "generation": a.generation, "generation_state": generation_state}),
        );
    }
    for n in &history_invalid {
        valid.remove(n);
    }

    // reverse lookups, from valid objects only: who depends on it, who refers to it (8.2)
    let mut depended_by: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut referenced_by: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut base_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut newer: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    // what an object depends on, for 7.5: a newer version whose dependencies changed is said so
    let deps_of = |n: &str| -> BTreeSet<String> {
        analysis(n)
            .map(|a| a.references.iter().filter(|r| r.kind == "dependency").map(|r| r.name.clone()).collect())
            .unwrap_or_default()
    };
    let libs_with = |n: &str| -> BTreeSet<String> {
        present.get(n).map(|v| v.iter().map(|(l, _)| l.key.clone()).collect()).unwrap_or_default()
    };
    // the libraries that mark an object latest (5.2)
    let marked_by = |n: &str| -> Vec<String> {
        present
            .get(n)
            .map(|v| {
                // a library with two copies marks it once
                let keys: BTreeSet<String> =
                    v.iter().filter(|(_, loc)| loc.latest).map(|(l, _)| l.key.clone()).collect();
                keys.into_iter().collect()
            })
            .unwrap_or_default()
    };
    for n in &valid {
        let Some(a) = analysis(n) else { continue };
        for r in &a.references {
            let into = if r.kind == "dependency" { &mut depended_by } else { &mut referenced_by };
            into.entry(r.name.clone()).or_default().push(json!({"name": n, "at": r.at}));
        }
        let verified = verified_of.get(n).cloned().unwrap_or_default();
        if let Some(first) = verified.first() {
            base_by.entry(first.clone()).or_default().push(n.to_string());
        }
        // a newer version (7.5): a library marks N latest, and the verified part of its history
        // holds P: N and P are of one series (3.4)
        let marks = marked_by(n);
        if marks.is_empty() {
            continue;
        }
        for p in &verified {
            if analysis(p).is_none() {
                continue;
            }
            let both: Vec<String> = libs_with(n).intersection(&libs_with(p)).cloned().collect();
            let changed = deps_of(n) != deps_of(p);
            newer
                .entry(p.clone())
                .or_default()
                .push(json!({"name": n, "marked_by": marks, "together": both, "dependencies_changed": changed}));
        }
    }

    // the same files without a declared lineage (8.3), over every library of the index, in the
    // order the index first saw them: seen at the same time, not told apart, no hint
    let mut same_found = crate::same::Found::default();
    for l in libs {
        same_found.library(&l.key);
    }
    for (n, locs) in &present {
        let Some(a) = analysis(n) else { continue };
        let mut named: BTreeSet<String> = a.references.iter().map(|r| r.name.clone()).collect();
        let lineage: BTreeSet<String> = a.base.iter().chain(&a.history).cloned().collect();
        named.extend(lineage.iter().cloned());
        let places = locs
            .iter()
            .map(|(l, loc)| {
                let t = epoch(&loc.first_seen);
                crate::same::Place {
                    library: libs.iter().position(|x| x.key == l.key).unwrap_or(0),
                    path: loc.path.clone(),
                    order: t.and_then(|t| usize::try_from(t).ok()),
                    date: t,
                }
            })
            .collect();
        same_found.add(crate::same::Candidate {
            name: n.to_string(),
            author: a.manifest.as_ref().and_then(|m| m.get("author")).and_then(Value::as_str).map(str::to_string),
            named,
            lineage,
            files: a.files.iter().map(|f| (f.path.clone(), f.blob.clone(), f.size)).collect(),
            places,
        });
    }
    let same_of = crate::same::compute(&same_found);
    let same_files = |n: &str| -> Value {
        let s = same_found.index_of(n).and_then(|i| same_of.get(&i));
        crate::same::to_json(&same_found, &s.cloned().unwrap_or_default())
    };

    let mut names: BTreeSet<String> = present.keys().map(|s| s.to_string()).collect();
    names.extend(removals.keys().map(|s| s.to_string()));
    names.extend(depended_by.keys().cloned());
    names.extend(referenced_by.keys().cloned());
    names.extend(base_by.keys().cloned());
    names.retain(|n| name::is_object_name(n));

    let mut files: Vec<(String, Value)> = Vec::new();
    let mut problems_lines = String::new();
    let mut push_problem = |v: &Value, lib: &str, object: Option<&str>| {
        let mut p = json!({"kind": "diag"});
        if let (Value::Object(m), Value::Object(src)) = (&mut p, v) {
            for (k, x) in src {
                m.insert(k.clone(), x.clone());
            }
            m.insert("library".into(), lib.into());
            if let Some(o) = object {
                m.insert("object".into(), o.into());
            }
        }
        problems_lines.push_str(&p.to_string());
        problems_lines.push('\n');
        out.problems.push(p);
    };
    for l in libs {
        for p in &l.problems {
            push_problem(p, &l.key, None);
        }
    }

    for n in &names {
        let (prefix, h) = name::split(n).unwrap_or(("", ""));
        let locs = present.get(n.as_str()).cloned().unwrap_or_default();
        let a = analysis(n);
        let mut problems: Vec<Value> = Vec::new();
        for (l, loc) in &locs {
            for p in &loc.problems {
                let mut p = p.clone();
                p["library"] = l.key.clone().into();
                push_problem(&p, &l.key, Some(n));
                problems.push(p);
            }
        }
        if history_invalid.contains(n.as_str()) {
            // said in each library the object is in (Gemini R7-97), not in none
            let mut p = json!({"level": "error", "code": "E_INDEX_HISTORY", "spec": "8.3", "path": "history.json",
                "message": "history.json disagrees with the chain of base that can be found"});
            let mut keys: Vec<&str> = locs.iter().map(|(l, _)| l.key.as_str()).collect();
            keys.dedup();
            for k in &keys {
                push_problem(&p, k, Some(n));
            }
            if keys.is_empty() {
                push_problem(&p, "", Some(n));
            }
            p["library"] = keys.first().copied().unwrap_or("").into();
            problems.push(p);
        }
        let locations: Vec<Value> = locs
            .iter()
            .map(|(l, loc)| {
                json!({"library": l.key, "path": loc.path, "first_seen": loc.first_seen, "notes": loc.notes,
                    "stamps": loc.stamps, "source_list": loc.source_list, "label": loc.label, "latest": loc.latest})
            })
            .collect();
        let rems: Vec<Value> = removals
            .get(n.as_str())
            .map(|v| {
                v.iter()
                    .map(|(l, r)| json!({"library": l.key, "path": r.path, "first_seen": r.first_seen, "valid": r.valid, "confirmed": r.confirmed, "record": r.record}))
                    .collect()
            })
            .unwrap_or_default();
        let is_present = !locs.is_empty();
        let mut o = serde_json::Map::new();
        o.insert("toa-index".into(), FORMAT.into());
        o.insert("name".into(), n.clone().into());
        o.insert("prefix".into(), prefix.into());
        o.insert("present".into(), is_present.into());
        if let Some(t) = seen.get(n) {
            o.insert("first_seen".into(), t.clone().into());
        }
        if is_present {
            o.insert("valid".into(), valid.contains(n.as_str()).into());
            o.insert("problems".into(), problems.into());
            o.insert("sha256".into(), sha.get(n.as_str()).cloned().flatten().into());
            o.insert("manifest".into(), a.and_then(|a| a.manifest.clone()).unwrap_or(Value::Null));
            o.insert("type_file".into(), a.and_then(|a| a.type_file.clone()).unwrap_or(Value::Null));
            if let Some(t) = a.and_then(|a| a.title.clone()) {
                o.insert("title".into(), t.into());
            }
            o.insert(
                "references".into(),
                serde_json::to_value(a.map(|a| a.references.clone()).unwrap_or_default()).unwrap_or_default(),
            );
            o.insert("base".into(), a.map(|a| a.base.clone()).unwrap_or_default().into());
            o.insert("history".into(), hist.get(n.as_str()).cloned().unwrap_or(Value::Null));
            o.insert(
                "files".into(),
                serde_json::to_value(a.map(|a| a.files.clone()).unwrap_or_default()).unwrap_or_default(),
            );
            o.insert("locations".into(), locations.into());
            o.insert("same_files".into(), same_files(n));
        } else {
            // only removal records, or only references: the history the records give
            let h =
                removals.get(n.as_str()).and_then(|v| v.iter().find(|(_, r)| r.valid)).map(|(_, r)| r.history.clone());
            o.insert("history".into(), h.map(|h| json!({"listed": h})).unwrap_or(Value::Null));
        }
        o.insert("removals".into(), rems.into());
        o.insert("depended_by".into(), depended_by.get(n).cloned().unwrap_or_default().into());
        o.insert("referenced_by".into(), referenced_by.get(n).cloned().unwrap_or_default().into());
        o.insert("base_by".into(), base_by.get(n).cloned().unwrap_or_default().into());
        o.insert("newer".into(), newer.get(n).cloned().unwrap_or_default().into());
        files.push((format!("objects/{}/{n}.json", &h[..2]), Value::Object(o)));
    }

    for l in libs {
        let objects: BTreeSet<&str> = l.locations.iter().map(|x| x.name.as_str()).collect();
        let removed: BTreeSet<&str> =
            l.removals.iter().map(|r| r.name.as_str()).filter(|r| !objects.contains(r)).collect();
        let gone: Vec<Value> = l.gone.iter().map(|(n, r)| json!({"name": n, "removal": r})).collect();
        let v = json!({
            "key": l.key, "groups": l.groups, "address": l.address, "branch": l.branch, "readable": l.readable,
            "library_yaml": l.library_yaml, "includes": l.includes, "objects": objects, "removed": removed,
            "gone": gone, "problems": l.problems,
        });
        files.push((format!("libraries/{}.json", l.key), v));
    }

    out.objects = present.len();
    out.valid = valid.len();
    let root = json!({
        "toa-index": FORMAT,
        "tool": opts.tool,
        "standard": crate::tools::TOA_VERSION,
        "built": now,
        "libraries": libs.iter().map(|l| json!({"key": l.key, "address": l.address, "branch": l.branch,
            "objects": l.locations.iter().map(|x| x.name.as_str()).collect::<BTreeSet<_>>().len(), "readable": l.readable})).collect::<Vec<_>>(),
        "counts": {"objects": present.len(), "valid": valid.len(), "names": names.len()},
        "alarms": alarms,
        "same_files": {"min_size": crate::same::MIN_SIZE, "common_groups": crate::same::COMMON_GROUPS,
            "common_authors": crate::same::COMMON_AUTHORS, "common_cap": crate::same::COMMON_CAP, "listed": crate::same::LISTED},
    });
    files.push(("index.json".into(), root));
    files.push(("problems.jsonl".into(), Value::String(problems_lines)));
    files
}

/// A Unix time as `YYYY-MM-DDTHH:MM:SSZ`.
fn utc(t: i64) -> String {
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(epoch("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch("2026-11-16T10:00:00+08:00"), epoch("2026-11-16T02:00:00Z"));
        assert_eq!(utc(epoch("2026-11-23T12:34:56Z").unwrap()), "2026-11-23T12:34:56Z");
    }

    #[test]
    fn keys() {
        assert_eq!(key_of_address("https://github.com/A/b.git"), "github-com-a-b-git");
        assert_eq!(key_of_address("ssh://git@host:22/x/"), "host-22-x");
    }
}
