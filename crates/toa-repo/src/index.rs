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
const KEPT: u64 = 13;
/// Notes at most this large are written into the index as they are.
pub(crate) const MAX_INLINE_NOTE: u64 = 64 * 1024;
/// The files of the index in its directory; other files there are not touched.
const ENTRIES: &[&str] = &["index.json", "libraries", "objects", "problems.jsonl", "state.json"];
/// Written into a run's temporary directory once its new index is whole there, before any old
/// entry is set aside: from then on that index is the one put in place (code review E2).
const READY: &str = ".ready";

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
    /// Why the dates of the last run were not all read (`state.json` there and not readable, or
    /// holding names that are no object names), said as it is.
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
    /// The cross-check hash of this copy (2.2), when its files were read: each copy its own, so
    /// that two copies of one name in one library are compared too (8.3; code review E3).
    #[serde(default)]
    sha256: Option<String>,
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
            inc.sources
                .iter()
                .filter_map(|s| match s {
                    Source::Local(p) => {
                        Some(if source::is_absolute_local(p) { PathBuf::from(p) } else { base.join(p) })
                    }
                    _ => None,
                })
                .min_by_key(|p| !p.is_dir())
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
            Some(p) if !self.opts.full && p.local == d.local => {
                let verified: std::collections::HashSet<&str> =
                    p.locations.iter().filter(|l| !l.problems.iter().any(is_error)).map(|l| l.name.as_str()).collect();
                p.analysis
                    .iter()
                    .filter(|(n, _)| verified.contains(n.as_str()))
                    .map(|(n, a)| (n.clone(), a.clone()))
                    .collect()
            }
            _ => BTreeMap::new(),
        };
        // for a library on this machine, the SHA-256 blob id of every file, from the reading that
        // checks its SHA-1 (code review E3)
        let mut sha256_ids = library::Sha256Ids::new();
        let (listing, check) = match &src {
            Src::Dir(root) => match library::check_dir_hashed(root, &limits) {
                Ok((r, l, ids)) => {
                    sha256_ids = ids;
                    (Ok(l), r.problems)
                }
                Err(e) => (Err(e), Vec::new()),
            },
            // the listing the check read: the commit is listed once (codex-12). A check that read
            // none is a library not read this time, as a listing that fails; never a listing read
            // again, whose objects the check never saw (codex-s1)
            Src::Git { repo, commit } => match library::check_listed_git(self.git, repo, commit, None, &limits) {
                Ok((r, l)) => (l, r.problems),
                Err(e) => (Err(e.to_string()), Vec::new()),
            },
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
        // what belongs to which copy, found by the levels above each path rather than by a look at
        // every copy for each (codex-12): the copies a path is, or is inside
        let paths = lib::ObjectPaths::of(&found);
        fn owners<'p>(paths: &lib::ObjectPaths, path: &'p str) -> Vec<&'p str> {
            let mut v: Vec<&str> =
                path.bytes().enumerate().filter(|(_, b)| *b == b'/').map(|(k, _)| &path[..k]).collect();
            v.push(path);
            v.retain(|o| paths.contains(o));
            v
        }
        // the blobs below each directory `<copy>.notes/` and `<copy>.stamps/`, in the order listed
        let mut below: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
        for (i, e) in listing.iter().enumerate().filter(|(_, e)| e.is_blob()) {
            for (k, _) in e.path.bytes().enumerate().filter(|(_, b)| *b == b'/') {
                let dir = &e.path[..k];
                let copy = dir.strip_suffix(lib::NOTES_SUFFIX).or_else(|| dir.strip_suffix(lib::STAMPS_SUFFIX));
                if copy.is_some_and(|c| paths.contains(c)) {
                    below.entry(&e.path[..=k]).or_default().push(i);
                }
            }
        }
        let below = |dir: &str| below.get(dir).into_iter().flatten().map(|&i| &listing[i]);
        let mut before: std::collections::HashMap<(&str, &str), &Loc> = std::collections::HashMap::new();
        for l in prev.iter().flat_map(|p| &p.locations) {
            before.entry((l.name.as_str(), l.path.as_str())).or_insert(l);
        }
        let seen_before =
            |name: &str, path: &str| -> Option<String> { before.get(&(name, path)).map(|l| l.first_seen.clone()) };

        let mut analysed_good: BTreeSet<String> = BTreeSet::new();
        // problems: per object copy, or of the library
        let mut problems_of: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
        for (i, p) in check.iter().enumerate() {
            let of = owners(&paths, &p.path);
            if of.is_empty() {
                d.problems.push(pv(p));
            }
            for o in of {
                problems_of.entry(o).or_default().push(i);
            }
        }
        for f in &found {
            let problems: Vec<Value> =
                problems_of.get(f.path.as_str()).into_iter().flatten().map(|&i| pv(&check[i])).collect();
            let notes_dir = format!("{}{}/", f.path, lib::NOTES_SUFFIX);
            let mut notes = Vec::new();
            for e in below(&notes_dir) {
                let size = e.size.unwrap_or(0);
                let text = (size <= MAX_INLINE_NOTE)
                    .then(|| self.read_blob(&src, e, MAX_INLINE_NOTE))
                    .flatten()
                    .map(|b| String::from_utf8_lossy(&b).into_owned());
                notes.push(Note { file: e.path[notes_dir.len()..].to_string(), size, text });
            }
            let stamps_dir = format!("{}{}/", f.path, lib::STAMPS_SUFFIX);
            let mut stamps: Vec<Stamp> = below(&stamps_dir)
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
                sha256: None,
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
            // the cross-check hash of this copy, from the files as read this time: never kept from
            // the last run, which a file changed in place with its SHA-1 kept would pass (8.3; code
            // review E3, codex-3)
            if let Src::Dir(_) = &src {
                if let Some(l) = d.locations.last_mut() {
                    l.sha256 = cross_hash(f, &listing, &sha256_ids);
                }
            }
        }
        // removal records
        let errors_at: std::collections::HashSet<&str> =
            check.iter().filter(|p| p.is_error()).map(|p| p.path.as_str()).collect();
        for e in &listing {
            let leaf = e.leaf();
            let Some((base, Some(Sidecar::Removal))) = lib::sidecar_of(leaf) else { continue };
            if !name::is_object_name(base)
                || !e.is_regular_file()
                || lib::inside_sidecar_dir(&e.path)
                || !owners(&paths, &e.path).is_empty()
            {
                continue;
            }
            let bytes = self.read_blob(&src, e, lib::MAX_REMOVAL).unwrap_or_default();
            let record = source::read_json(&bytes).unwrap_or(Value::Null);
            let valid = !errors_at.contains(e.path.as_str());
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
    /// `sha256` is the cross-check hash of this copy, when it was read whole.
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
        let base = crate::fetch::list_base(l);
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
    // Collect checkouts before any reads. A later group may supply the local
    // source for an earlier mention of the same library (5.1, 7.3).
    let mut checkouts = BTreeMap::new();
    for spec in &out {
        if let (Some(address), Some(dir)) = (&spec.address, &spec.local) {
            if dir.is_dir() {
                checkouts.entry((source::address_key(address), spec.branch.clone())).or_insert_with(|| dir.clone());
            }
        }
    }
    for spec in &mut out {
        if let Some(address) = &spec.address {
            spec.local = checkouts.get(&(source::address_key(address), spec.branch.clone())).cloned();
        }
    }
    Ok(out)
}

/// Build the index into `opts.out`.
pub fn build(git: &dyn Git, opts: &Options, ask: Option<Ask<'_>>) -> Result<Outcome, String> {
    // what a run killed while it put its output in place left is made one index first: the last
    // index, its times first seen too, is kept (Fable R8-18), and never half of two (E2)
    put_back_aside(&opts.out)?;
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
            dates_lost =
                Some(format!("state.json cannot be read: {e}: the times first seen start again from this run"));
            State::default()
        }
        Ok(b) => match serde_json::from_slice::<State>(&b) {
            Ok(mut s) if s.format == FORMAT => {
                if s.kept != KEPT {
                    for library in s.libraries.values_mut() {
                        library.analysis.clear();
                    }
                }
                let bad = without_bad_names(&mut s);
                if !bad.is_empty() {
                    dates_lost = Some(format!(
                        "state.json holds names that are no object names, left out with what it kept of them: {}",
                        bad.join(", ")
                    ));
                }
                s
            }
            Ok(s) => State { seen: s.seen, ..State::default() },
            Err(e) => {
                dates_lost = Some(format!(
                    "state.json is not as an index writes it ({e}): the times first seen start again from this run"
                ));
                State::default()
            }
        },
    };
    let start = opts.now.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or(0)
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
                e.clone_from(&loc.first_seen);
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

/// The file system steps of putting an index in place and of putting a killed run's back, one by
/// one: what the tests stand in for, to stop a run after any step or to fail one (code review
/// E2, codex-r2). `meta` gives `None` only for what is not there; any other error is an error.
trait Steps {
    /// The leftovers of killed runs in a directory ([`crate::tmp::leftovers_checked`]).
    fn leftovers(&self, dir: &Path) -> std::io::Result<Vec<PathBuf>>;
    fn meta(&self, p: &Path) -> std::io::Result<Option<std::fs::Metadata>>;
    fn create_dir(&self, p: &Path) -> std::io::Result<()>;
    fn create_dir_all(&self, p: &Path) -> std::io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()>;
    fn remove_file(&self, p: &Path) -> std::io::Result<()>;
    fn remove_dir(&self, p: &Path) -> std::io::Result<()>;
    fn remove_dir_all(&self, p: &Path) -> std::io::Result<()>;
}

/// The steps as they are: on the disk.
struct Disk;

impl Steps for Disk {
    fn leftovers(&self, dir: &Path) -> std::io::Result<Vec<PathBuf>> {
        crate::tmp::leftovers_checked(dir)
    }
    fn meta(&self, p: &Path) -> std::io::Result<Option<std::fs::Metadata>> {
        match std::fs::symlink_metadata(p) {
            Ok(m) => Ok(Some(m)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn create_dir(&self, p: &Path) -> std::io::Result<()> {
        std::fs::create_dir(p)
    }
    fn create_dir_all(&self, p: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(p)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }
    fn remove_file(&self, p: &Path) -> std::io::Result<()> {
        std::fs::remove_file(p)
    }
    fn remove_dir(&self, p: &Path) -> std::io::Result<()> {
        std::fs::remove_dir(p)
    }
    fn remove_dir_all(&self, p: &Path) -> std::io::Result<()> {
        std::fs::remove_dir_all(p)
    }
}

/// What a killed run left in `out`, made one index again before anything else reads `out`: one
/// generation, never entries of two (code review E2). A run that is still going is left alone:
/// its temporary directory is not a leftover.
/// - Its new index whole in its temporary directory (`.ready`): the switch is finished. Each new
///   entry still there is put in place, the old entry of that name set aside first; the entries
///   already in place are the new ones.
/// - Else no new entry was put in place: the old entries it set aside (`.old/`) are put back
///   where `out` has none of that name.
///
/// What cannot be moved stays where it is, and the run stops: removing that temporary directory
/// as a leftover would lose an index. So does what cannot be looked at: only what is not there
/// is taken for not there (codex-r2), `out` itself too: a directory not read is not one without
/// leftovers (codex-s9).
fn put_back_aside(out: &Path) -> Result<(), String> {
    put_back_aside_by(&Disk, out)
}

fn put_back_aside_by(fs: &dyn Steps, out: &Path) -> Result<(), String> {
    let half = |t: &Path| {
        format!(
            "{}: a run killed while it put its index in place left it in {}, and it cannot be put back whole: move the entries there into place by hand",
            out.display(),
            t.display()
        )
    };
    let left = fs.leftovers(out).map_err(|e| {
        format!(
            "{}: what a run killed while it put its index in place may have left cannot be looked for: {e}",
            out.display()
        )
    })?;
    for t in left {
        // a lock file left is no index
        match fs.meta(&t) {
            Ok(Some(m)) if m.is_dir() => {}
            Ok(_) => continue,
            Err(_) => return Err(half(&t)),
        }
        let aside = t.join(".old");
        let ready = fs.meta(&t.join(READY)).map_err(|_| half(&t))?.is_some();
        if ready {
            let mut whole = true;
            for e in ENTRIES {
                let (new, to) = (t.join(e), out.join(e));
                match fs.meta(&new) {
                    Ok(None) => continue,
                    Ok(Some(_)) => {}
                    Err(_) => {
                        whole = false;
                        continue;
                    }
                }
                let cleared = match fs.meta(&to) {
                    Ok(None) => true,
                    Ok(Some(m)) if m.file_type().is_symlink() => {
                        fs.remove_file(&to).or_else(|_| fs.remove_dir(&to)).is_ok()
                    }
                    Ok(Some(_)) => {
                        let _ = fs.create_dir_all(&aside);
                        matches!(fs.meta(&aside.join(e)), Ok(None)) && fs.rename(&to, &aside.join(e)).is_ok()
                    }
                    Err(_) => false,
                };
                whole &= cleared && fs.rename(&new, &to).is_ok();
            }
            if !whole {
                return Err(half(&t));
            }
            let _ = fs.remove_dir_all(&t);
            continue;
        }
        match fs.meta(&aside) {
            Ok(Some(m)) if m.is_dir() => {}
            Ok(_) => continue,
            Err(_) => return Err(half(&t)),
        }
        for e in ENTRIES {
            let (from, to) = (aside.join(e), out.join(e));
            if fs.meta(&from).map_err(|_| half(&t))?.is_none() {
                continue;
            }
            if fs.meta(&to).map_err(|_| half(&t))?.is_none() && fs.rename(&from, &to).is_err() {
                return Err(half(&t));
            }
        }
    }
    Ok(())
}

/// The names of a state read that are no object names, taken out of it with what it keeps of them
/// (code review E9): a library not read this time is kept from the state, and only names of 3.1
/// go into the index. The names taken out, each once.
fn without_bad_names(s: &mut State) -> Vec<String> {
    let mut bad = BTreeSet::new();
    let mut keep = |n: &str| {
        let ok = name::is_object_name(n);
        if !ok {
            bad.insert(n.to_string());
        }
        ok
    };
    for l in s.libraries.values_mut() {
        l.locations.retain(|x| keep(&x.name));
        l.removals.retain(|x| keep(&x.name));
        l.analysis.retain(|n, _| keep(n));
        l.gone.retain(|(n, _)| keep(n));
    }
    s.seen.retain(|n, _| keep(n));
    bad.into_iter().map(|n| format!("'{n}'")).collect()
}

/// The cross-check hash of one copy of an object in a library on this machine (2.2), from the
/// SHA-256 blob ids its files were read with for the listing; `None` when the listing does not
/// give the object its name or a file of it has none (a link, not read).
fn cross_hash(f: &lib::Found, listing: &[Listed], ids: &library::Sha256Ids) -> Option<String> {
    if !lib::verify_listing(f, listing).is_empty() {
        return None;
    }
    let strip = f.path.len() + 1;
    let mut d = hash::Dir::new();
    for e in f.members.iter().map(|&i| &listing[i]).filter(|e| e.is_blob()) {
        let rel = e.path.get(strip..).unwrap_or("");
        d.insert_file(rel, ids.get(&e.path)?.clone()).ok()?;
    }
    d.id(Algorithm::Sha256).ok().map(|h| hash::hex(&h))
}

/// Write the index into `out`: into a temporary directory inside it first, then each of its
/// entries moved into place, `state.json` last. Other files of `out` are left as they are. When
/// the old entries cannot all be put back after a failure, they are kept where they were set
/// aside, and that is said, never removed; the next run then finishes putting one index in place
/// ([`put_back_aside`]).
fn write_out(out: &Path, files: &[(String, Value)], state: &State) -> Result<(), String> {
    write_out_by(&Disk, out, files, state)
}

fn write_out_by(fs: &dyn Steps, out: &Path, files: &[(String, Value)], state: &State) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let tmp = crate::tmp::name_in(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let aside = tmp.join(".old");
    let write = || -> Result<(), String> {
        let io = |e: std::io::Error| format!("writing the index: {e}");
        for (rel, v) in files {
            let p = tmp.join(rel);
            std::fs::create_dir_all(p.parent().unwrap_or(&tmp)).map_err(io)?;
            let mut text = match v {
                Value::String(s) => s.clone(),
                other => serde_json::to_string_pretty(other).unwrap_or_default(),
            };
            if !text.ends_with('\n') {
                text.push('\n');
            }
            std::fs::write(&p, text.as_bytes()).map_err(io)?;
        }
        std::fs::write(tmp.join("state.json"), serde_json::to_string(state).unwrap_or_default() + "\n").map_err(io)?;
        for e in ["libraries", "objects"] {
            std::fs::create_dir_all(tmp.join(e)).map_err(io)?;
        }
        // where the old entries are set aside, made before the new index is said to be whole: a
        // run that cannot make it leaves nothing a next run would take for a whole index, however
        // far clearing it up goes before the run is killed (codex-s2, gemini-s1)
        fs.create_dir(&aside).map_err(|x| format!("{}: {x}", aside.display()))?;
        // the new index is whole here: a run killed from now on is finished by the next one
        std::fs::write(tmp.join(READY), b"").map_err(io)?;
        Ok(())
    };
    let r = write().and_then(|_| {
        // the old entries set aside first (a link is removed itself, never followed), the new
        // ones renamed into place; a failure puts the old ones back: the index is the old one
        // or the new one, never half of each (docs/toa-commands.md 2.8)
        let mut set_aside: Vec<&str> = Vec::new();
        let mut placed: Vec<&str> = Vec::new();
        // the old index put back: `None` once it is back whole; else what the next run does
        let back = |set_aside: &[&str], placed: &[&str]| -> Option<&'static str> {
            // the new entries out of the way first; one that cannot be leaves the old ones where
            // they are, and the new index, whole again with what is in place, is the one the
            // next run puts in place (gemini-r3)
            for e in placed {
                if fs.rename(&out.join(e), &tmp.join(e)).is_err() {
                    return Some("puts the new one in place");
                }
            }
            // the new index given up before anything of the old one is put back: from here no
            // run takes what is left of it for an index to finish (codex-r2)
            if fs.remove_file(&tmp.join(READY)).is_err() {
                return Some("puts the new one in place");
            }
            let mut all = true;
            for e in set_aside {
                all &= fs.rename(&aside.join(e), &out.join(e)).is_ok();
            }
            if all {
                None
            } else {
                Some("puts the rest of the old one back")
            }
        };
        let kept = |x: String, next: &str| {
            format!(
                "{x}; the old index could not all be put back: it is kept in {}, and the next run {next}",
                aside.display()
            )
        };
        for e in ENTRIES {
            let to = out.join(e);
            let r = match fs.meta(&to) {
                Ok(Some(m)) if m.file_type().is_symlink() => fs.remove_file(&to).or_else(|_| fs.remove_dir(&to)),
                Ok(Some(_)) => fs.rename(&to, &aside.join(e)).map(|_| set_aside.push(e)),
                Ok(None) => Ok(()),
                Err(x) => Err(x),
            };
            if let Err(x) = r {
                let m = format!("{}: {x}", to.display());
                return Err(match back(&set_aside, &placed) {
                    None => m,
                    Some(next) => kept(m, next),
                });
            }
        }
        for e in ENTRIES {
            if let Err(x) = fs.rename(&tmp.join(e), &out.join(e)) {
                let m = format!("{}: {x}", out.join(e).display());
                return Err(match back(&set_aside, &placed) {
                    None => format!("{m}; the index is left as it was"),
                    Some(next) => kept(m, next),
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
        let _ = fs.remove_dir_all(&tmp);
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
    let places = Places::of(libs);
    let present = &places.present;
    let removals = &places.removals;
    let mut valid: BTreeSet<&str> = present.keys().copied().filter(|n| places.verified_analysis(n).is_some()).collect();

    // the cross-check hash per place (8.3)
    let mut alarms = Vec::new();
    let mut sha: BTreeMap<&str, Option<String>> = BTreeMap::new();
    for (n, locs) in present {
        let values: BTreeSet<String> = locs.iter().filter_map(|(_, loc)| loc.sha256.clone()).collect();
        if values.len() > 1 {
            let places: Vec<Value> =
                locs.iter().map(|(l, loc)| json!({"library": l.key, "path": loc.path, "sha256": loc.sha256})).collect();
            alarms.push(json!({"kind": "sha256-conflict", "name": n, "places": places}));
            sha.insert(n, None);
            valid.remove(n);
        } else {
            sha.insert(n, values.into_iter().next());
        }
    }

    // history, link by link (8.3)
    let h = histories(&places, &valid);
    for n in &h.history_invalid {
        valid.remove(n);
    }

    // reverse lookups, from valid objects only: who depends on it, who refers to it (8.2)
    let rev = reverse_lookups(&places, &valid, &h.verified_of);

    // the same files without a declared lineage (8.3), over every library of the index, in the
    // order the index first saw them: seen at the same time, not told apart, no hint
    let same_found = same_candidates(libs, &places, seen);
    let same_of = crate::same::compute(&same_found);
    let same_files = |n: &str| -> Value {
        let s = same_found.index_of(n).and_then(|i| same_of.get(&i));
        crate::same::to_json(&same_found, &s.cloned().unwrap_or_default())
    };

    let mut names: BTreeSet<String> = present.keys().map(|s| s.to_string()).collect();
    names.extend(removals.keys().map(|s| s.to_string()));
    names.extend(rev.depended_by.keys().cloned());
    names.extend(rev.referenced_by.keys().cloned());
    names.extend(rev.base_by.keys().cloned());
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

    let known = Known { places: &places, valid: &valid, sha: &sha, histories: &h, reverse: &rev };
    for n in &names {
        // only object names are here (`names` keeps no other): the first two digits of the hash
        if let Some(f) = object_file(n, known, seen, &same_files, &mut push_problem) {
            files.push(f);
        }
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

/// Every name the index knows, for [`assemble`]: where it is, and where it was removed.
struct Places<'a> {
    present: BTreeMap<&'a str, Vec<(&'a LibData, &'a Loc)>>,
    removals: BTreeMap<&'a str, Vec<(&'a LibData, &'a Removal)>>,
}

impl<'a> Places<'a> {
    fn of(libs: &'a [LibData]) -> Self {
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
        Places { present, removals }
    }

    /// A retained location can outlive its analysis after an upgrade. Prefer a copy
    /// checked this run, then a verified copy with compatible saved analysis.
    fn verified_analysis(&self, n: &str) -> Option<&'a Analysis> {
        self.present
            .get(n)?
            .iter()
            .filter(|(_, loc)| !loc.problems.iter().any(is_error))
            .filter_map(|(l, _)| Some((l.readable, l.analysis.get(n)?)))
            .min_by_key(|(readable, _)| !readable)
            .map(|(_, a)| a)
    }

    fn analysis(&self, n: &str) -> Option<&'a Analysis> {
        self.verified_analysis(n).or_else(|| {
            // Keep diagnostic fields for a broken object only when all copies are broken.
            let copies = self.present.get(n)?;
            if copies.iter().any(|(_, loc)| !loc.problems.iter().any(is_error)) {
                return None;
            }
            copies.iter().find_map(|(l, _)| l.analysis.get(n))
        })
    }
}

/// The history of each object, link by link (8.3), for [`assemble`].
struct Histories<'a> {
    hist: BTreeMap<&'a str, Value>,
    verified_of: BTreeMap<&'a str, Vec<String>>,
    history_invalid: BTreeSet<&'a str>,
}

fn histories<'a>(places: &'a Places<'a>, valid: &BTreeSet<&str>) -> Histories<'a> {
    let (present, removals) = (&places.present, &places.removals);
    let analysis = |n: &str| places.analysis(n);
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
    Histories { hist, verified_of, history_invalid }
}

/// The reverse lookups (8.2), from valid objects only, for [`assemble`]: who depends on an
/// object, who refers to it, whose base it is, and its newer versions (7.5).
struct Reverse {
    depended_by: BTreeMap<String, Vec<Value>>,
    referenced_by: BTreeMap<String, Vec<Value>>,
    base_by: BTreeMap<String, Vec<String>>,
    newer: BTreeMap<String, Vec<Value>>,
}

fn reverse_lookups(places: &Places, valid: &BTreeSet<&str>, verified_of: &BTreeMap<&str, Vec<String>>) -> Reverse {
    let present = &places.present;
    let analysis = |n: &str| places.analysis(n);
    let mut depended_by: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut referenced_by: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut base_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut newer: BTreeMap<String, Vec<Value>> = BTreeMap::new();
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
    for n in valid {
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
            let both: Vec<String> = libs_with(n).intersection(&libs_with(p)).cloned().collect();
            // A confirmed removal verifies the link but holds no dependencies.
            let old = places.verified_analysis(p).and_then(|prev| prev.manifest.as_ref());
            let changed = old.zip(a.manifest.as_ref()).map(|(old, new)| crate::needs::dependencies_changed(old, new));
            newer
                .entry(p.clone())
                .or_default()
                .push(json!({"name": n, "marked_by": marks, "together": both, "dependencies_changed": changed}));
        }
    }
    Reverse { depended_by, referenced_by, base_by, newer }
}

/// The candidates for the same files without a declared lineage (8.3), over every library of
/// the index in the order the index first saw them, for [`assemble`].
fn same_candidates(libs: &[LibData], places: &Places, seen: &BTreeMap<String, String>) -> crate::same::Found {
    let present = &places.present;
    let analysis = |n: &str| places.analysis(n);
    let mut same_found = crate::same::Found::default();
    for l in libs {
        same_found.library(&l.key);
    }
    for (n, locs) in present {
        let Some(a) = analysis(n) else { continue };
        let mut named: BTreeSet<String> = a.references.iter().map(|r| r.name.clone()).collect();
        let lineage: BTreeSet<String> = a.base.iter().chain(&a.history).cloned().collect();
        named.extend(lineage.iter().cloned());
        let t = seen.get(*n).and_then(|date| epoch(date));
        let places = locs
            .iter()
            .map(|(l, loc)| crate::same::Place {
                library: libs.iter().position(|x| x.key == l.key).unwrap_or(0),
                path: loc.path.clone(),
                order: t.and_then(|t| usize::try_from(t).ok()),
                date: t,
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
    same_found
}

/// What [`assemble`] knows of every name when it writes the objects' files.
#[derive(Clone, Copy)]
struct Known<'a> {
    places: &'a Places<'a>,
    valid: &'a BTreeSet<&'a str>,
    sha: &'a BTreeMap<&'a str, Option<String>>,
    histories: &'a Histories<'a>,
    reverse: &'a Reverse,
}

/// The file of the object `n` in the index, its problems said as they are found; none for a name
/// that is no object name.
fn object_file(
    n: &str,
    k: Known,
    seen: &BTreeMap<String, String>,
    same_files: &dyn Fn(&str) -> Value,
    push_problem: &mut dyn FnMut(&Value, &str, Option<&str>),
) -> Option<(String, Value)> {
    let Known { places, valid, sha, histories, reverse } = k;
    let (present, removals) = (&places.present, &places.removals);
    let analysis = |n: &str| places.analysis(n);
    let Histories { hist, history_invalid, .. } = histories;
    let Reverse { depended_by, referenced_by, base_by, newer } = reverse;
    let (prefix, h) = name::split(n)?;
    let locs = present.get(n).cloned().unwrap_or_default();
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
    if a.is_none() {
        if let Some((l, loc)) = locs.first() {
            let p = json!({"level":"error", "code":"E_INDEX_ANALYSIS", "spec":"8.3", "library":l.key,
                "path":loc.path, "message":"No verified copy with current analysis is available. Read the library again to recover object details."});
            push_problem(&p, &l.key, Some(n));
            problems.push(p);
        }
    }
    if history_invalid.contains(n) {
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
            .get(n)
            .map(|v| {
                v.iter()
                    .map(|(l, r)| json!({"library": l.key, "path": r.path, "first_seen": r.first_seen, "valid": r.valid, "confirmed": r.confirmed, "record": r.record}))
                    .collect()
            })
            .unwrap_or_default();
    let is_present = !locs.is_empty();
    let mut o = serde_json::Map::new();
    o.insert("toa-index".into(), FORMAT.into());
    o.insert("name".into(), n.into());
    o.insert("prefix".into(), prefix.into());
    o.insert("present".into(), is_present.into());
    if let Some(t) = seen.get(n) {
        o.insert("first_seen".into(), t.clone().into());
    }
    if is_present {
        o.insert("valid".into(), valid.contains(n).into());
        o.insert("problems".into(), problems.into());
        o.insert("sha256".into(), sha.get(n).cloned().flatten().into());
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
        o.insert("history".into(), hist.get(n).cloned().unwrap_or(Value::Null));
        o.insert(
            "files".into(),
            serde_json::to_value(a.map(|a| a.files.clone()).unwrap_or_default()).unwrap_or_default(),
        );
        o.insert("locations".into(), locations.into());
        o.insert("same_files".into(), same_files(n));
    } else {
        // only removal records, or only references: the history the records give
        let h = removals.get(n).and_then(|v| v.iter().find(|(_, r)| r.valid)).map(|(_, r)| r.history.clone());
        o.insert("history".into(), h.map(|h| json!({"listed": h})).unwrap_or(Value::Null));
    }
    o.insert("removals".into(), rems.into());
    o.insert("depended_by".into(), depended_by.get(n).cloned().unwrap_or_default().into());
    o.insert("referenced_by".into(), referenced_by.get(n).cloned().unwrap_or_default().into());
    o.insert("base_by".into(), base_by.get(n).cloned().unwrap_or_default().into());
    o.insert("newer".into(), newer.get(n).cloned().unwrap_or_default().into());
    Some((format!("objects/{}/{n}.json", &h[..2]), Value::Object(o)))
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
    /// One name with two cross-check hashes in two places of one library is an alarm, and the
    /// name is not taken (8.3; code review E3): each place's own hash, as it was read.
    #[test]
    fn two_hashes_of_one_name_by_place() {
        let n = format!("doc_{}", "1".repeat(40));
        let loc = |path: &str, sha: char| Loc {
            name: n.clone(),
            path: format!("{path}/{n}"),
            sha256: Some(sha.to_string().repeat(64)),
            ..Loc::default()
        };
        let libs = [LibData {
            key: "here".into(),
            local: true,
            readable: true,
            locations: vec![loc("a", 'a'), loc("b", 'b')],
            ..LibData::default()
        }];
        let files = assemble(&libs, &BTreeMap::new(), &mut Outcome::default(), &Options::default(), "now");
        let index = &files.iter().find(|(f, _)| f == "index.json").unwrap().1;
        let alarms = index["alarms"].as_array().unwrap();
        assert_eq!(alarms.len(), 1, "{alarms:?}");
        assert_eq!(alarms[0]["kind"], "sha256-conflict");
        assert_eq!(alarms[0]["places"].as_array().unwrap().len(), 2);
    }

    /// Whether a rename from the first path to the second fails.
    type Fails = Box<dyn Fn(&Path, &Path) -> bool>;

    /// The disk, but the run is killed after `left` steps: every later step does nothing and
    /// fails. A rename `fail` names fails; a path `unreadable` names cannot be looked at; with
    /// `no_aside`, the directory `.old` cannot be made. A directory is removed one entry at a
    /// time, each a step, in the order that leaves `.ready` longest.
    struct Stand {
        left: std::cell::Cell<usize>,
        fail: Fails,
        unreadable: Vec<PathBuf>,
        no_aside: bool,
    }

    impl Stand {
        fn new(left: usize, fail: impl Fn(&Path, &Path) -> bool + 'static) -> Stand {
            Stand { left: std::cell::Cell::new(left), fail: Box::new(fail), unreadable: Vec::new(), no_aside: false }
        }
        fn step(&self) -> std::io::Result<()> {
            match self.left.get() {
                0 => Err(std::io::Error::other("killed")),
                n => {
                    self.left.set(n - 1);
                    Ok(())
                }
            }
        }
    }

    impl Steps for Stand {
        fn leftovers(&self, dir: &Path) -> std::io::Result<Vec<PathBuf>> {
            if self.unreadable.iter().any(|u| u == dir) {
                return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
            }
            Disk.leftovers(dir)
        }
        fn meta(&self, p: &Path) -> std::io::Result<Option<std::fs::Metadata>> {
            if self.unreadable.iter().any(|u| u == p) {
                return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
            }
            Disk.meta(p)
        }
        fn create_dir(&self, p: &Path) -> std::io::Result<()> {
            self.step()?;
            if self.no_aside && p.file_name() == Some(".old".as_ref()) {
                return Err(std::io::Error::other("cannot"));
            }
            Disk.create_dir(p)
        }
        fn create_dir_all(&self, p: &Path) -> std::io::Result<()> {
            self.step()?;
            Disk.create_dir_all(p)
        }
        fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
            self.step()?;
            if (self.fail)(from, to) {
                return Err(std::io::Error::other("cannot"));
            }
            Disk.rename(from, to)
        }
        fn remove_file(&self, p: &Path) -> std::io::Result<()> {
            self.step()?;
            Disk.remove_file(p)
        }
        fn remove_dir(&self, p: &Path) -> std::io::Result<()> {
            self.step()?;
            Disk.remove_dir(p)
        }
        fn remove_dir_all(&self, p: &Path) -> std::io::Result<()> {
            let mut names: Vec<PathBuf> = std::fs::read_dir(p)?.flatten().map(|e| e.path()).collect();
            names.sort();
            names.reverse();
            for n in names {
                self.step()?;
                if n.is_dir() {
                    Disk.remove_dir_all(&n)?;
                } else {
                    Disk.remove_file(&n)?;
                }
            }
            self.step()?;
            Disk.remove_dir(p)
        }
    }

    fn scratch(label: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("toa-index-swap-{}-{label}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every file of the index in `out`, by its path: the entries only.
    fn snapshot(out: &Path) -> BTreeMap<String, String> {
        fn walk(d: &Path, rel: &str, m: &mut BTreeMap<String, String>) {
            if d.is_dir() {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    walk(&e.path(), &format!("{rel}/{}", e.file_name().to_string_lossy()), m);
                }
            } else if d.is_file() {
                m.insert(rel.to_string(), std::fs::read_to_string(d).unwrap());
            }
        }
        let mut m = BTreeMap::new();
        for e in ENTRIES {
            walk(&out.join(e), e, &mut m);
        }
        m
    }

    /// The old index, as a run before left it.
    fn old_index(out: &Path) {
        for (f, t) in [
            ("index.json", "old"),
            ("libraries/l.json", "old"),
            ("objects/o.json", "old"),
            ("problems.jsonl", "old"),
            ("state.json", "old"),
        ] {
            std::fs::create_dir_all(out.join(f).parent().unwrap()).unwrap();
            std::fs::write(out.join(f), t).unwrap();
        }
    }

    fn new_files() -> Vec<(String, Value)> {
        ["index.json", "libraries/l.json", "objects/o.json", "problems.jsonl"]
            .iter()
            .map(|f| (f.to_string(), Value::String(format!("new {f}"))))
            .collect()
    }

    /// What a run left in `out`, as another run that was killed would leave it: this process's
    /// own temporary entries are never taken for a killed run's.
    fn as_killed(out: &Path) {
        for (i, e) in std::fs::read_dir(out).unwrap().flatten().enumerate() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with(crate::tmp::PREFIX) && e.path().is_dir() {
                std::fs::rename(e.path(), out.join(format!("{}1-dead-{i}", crate::tmp::PREFIX))).unwrap();
            }
        }
    }

    /// Whether `out` holds one index, the old or the new, whole.
    fn one_generation(
        out: &Path,
        old: &BTreeMap<String, String>,
        new: &BTreeMap<String, String>,
    ) -> Result<&'static str, String> {
        let now = snapshot(out);
        if &now == old {
            Ok("old")
        } else if &now == new {
            Ok("new")
        } else {
            Err(format!("two generations mixed: {now:?}"))
        }
    }

    /// A failure while the new index is put in place, the old one put back, and the run killed
    /// at each step from setting the old entries aside to clearing up after putting them back
    /// (code review E2, codex-r2, gemini-r3): the next run finds one index, whole. When the new
    /// entries already placed cannot be moved back, the old ones stay aside, and the next run
    /// puts the new index in place.
    #[test]
    fn an_index_put_back_and_killed_at_each_step() {
        let reference = scratch("reference");
        old_index(&reference);
        let old = snapshot(&reference);
        write_out(&reference, &new_files(), &State::default()).unwrap();
        let new = snapshot(&reference);
        assert_ne!(old, new);
        let _ = std::fs::remove_dir_all(&reference);

        // placing `objects` fails; then, in the second case, moving `index.json` back fails too
        // (from the temporary directory: putting the old one back from `.old` does not fail)
        fn placing(out: PathBuf) -> impl Fn(&Path, &Path) -> bool {
            move |from, to| {
                to == out.join("objects") && !from.parent().is_some_and(|p| p.file_name() == Some(".old".as_ref()))
            }
        }
        fn and_back(out: PathBuf) -> impl Fn(&Path, &Path) -> bool {
            let placing = placing(out.clone());
            move |from, to| {
                placing(from, to)
                    || (from == out.join("index.json")
                        && to.parent().is_some_and(|t| t != out && t.file_name() != Some(".old".as_ref())))
            }
        }
        for (case, both) in [("placing", false), ("and-back", true)] {
            // the steps of the run not killed, and what it says
            let out = scratch(case);
            old_index(&out);
            let stand = if both {
                Stand::new(usize::MAX, and_back(out.clone()))
            } else {
                Stand::new(usize::MAX, placing(out.clone()))
            };
            let said = write_out_by(&stand, &out, &new_files(), &State::default()).unwrap_err();
            let steps = usize::MAX - stand.left.get();
            if both {
                assert!(said.contains("the next run puts the new one in place"), "{said}");
            } else {
                assert!(said.contains("the index is left as it was"), "{said}");
                assert_eq!(snapshot(&out), old);
                let left: Vec<String> = std::fs::read_dir(&out)
                    .unwrap()
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .filter(|n| n.starts_with(crate::tmp::PREFIX))
                    .collect();
                assert!(left.is_empty(), "nothing left: {left:?}");
            }
            as_killed(&out);
            put_back_aside(&out).unwrap();
            assert_eq!(one_generation(&out, &old, &new), Ok(if both { "new" } else { "old" }), "{case}");
            let _ = std::fs::remove_dir_all(&out);

            for k in 0..steps {
                let out = scratch(case);
                old_index(&out);
                let stand =
                    if both { Stand::new(k, and_back(out.clone())) } else { Stand::new(k, placing(out.clone())) };
                let _ = write_out_by(&stand, &out, &new_files(), &State::default());
                as_killed(&out);
                put_back_aside(&out).unwrap_or_else(|e| panic!("{case}, killed after {k} of {steps} steps: {e}"));
                if let Err(e) = one_generation(&out, &old, &new) {
                    panic!("{case}, killed after {k} of {steps} steps: {e}");
                }
                let _ = std::fs::remove_dir_all(&out);
            }
        }
    }

    /// The directory of the index cannot be read when a killed run's index would be put back
    /// (codex-s9): that is said, and what the killed run left stays; one not there has nothing
    /// to put back, and a first index is built in it.
    #[test]
    fn a_directory_whose_leftovers_cannot_be_looked_for() {
        let out = scratch("listing");
        old_index(&out);
        let aside = out.join(".toa-tmp-1-dead-0/.old");
        std::fs::create_dir_all(&aside).unwrap();
        std::fs::write(aside.join("state.json"), "older").unwrap();
        let before = snapshot(&out);
        let mut stand = Stand::new(usize::MAX, |_: &Path, _: &Path| false);
        stand.unreadable.push(out.clone());
        let said = put_back_aside_by(&stand, &out).unwrap_err();
        assert!(said.contains("cannot be looked for"), "{said}");
        assert_eq!(snapshot(&out), before);
        assert_eq!(std::fs::read_to_string(aside.join("state.json")).unwrap(), "older");
        let none = out.join("not-there");
        put_back_aside(&none).unwrap();
        write_out(&none, &new_files(), &State::default()).unwrap();
        assert!(none.join("index.json").is_file());
        let _ = std::fs::remove_dir_all(&out);
    }

    /// The directory the old entries are set aside in cannot be made, and the run is killed at
    /// each step of clearing up after (codex-s2, gemini-s1): the new index was never whole where
    /// a next run takes it for whole, so the next run finds the old index, whole.
    #[test]
    fn an_index_whose_old_entries_cannot_be_set_aside() {
        let reference = scratch("aside-reference");
        old_index(&reference);
        let old = snapshot(&reference);
        write_out(&reference, &new_files(), &State::default()).unwrap();
        let new = snapshot(&reference);
        let _ = std::fs::remove_dir_all(&reference);
        let stand_at = |left: usize| {
            let mut s = Stand::new(left, |_: &Path, _: &Path| false);
            s.no_aside = true;
            s
        };
        let out = scratch("aside");
        old_index(&out);
        let stand = stand_at(usize::MAX);
        let said = write_out_by(&stand, &out, &new_files(), &State::default()).unwrap_err();
        assert!(said.contains(".old"), "{said}");
        assert_eq!(snapshot(&out), old);
        let steps = usize::MAX - stand.left.get();
        let _ = std::fs::remove_dir_all(&out);
        for k in 0..steps {
            let out = scratch("aside");
            old_index(&out);
            let _ = write_out_by(&stand_at(k), &out, &new_files(), &State::default());
            as_killed(&out);
            put_back_aside(&out).unwrap_or_else(|e| panic!("killed after {k} of {steps} steps: {e}"));
            if let Err(e) = one_generation(&out, &old, &new) {
                panic!("killed after {k} of {steps} steps: {e}");
            }
            let _ = std::fs::remove_dir_all(&out);
        }
    }

    /// What cannot be looked at is not taken for not there when a killed run's index is put back
    /// (codex-r2): the entry stays as it is, what is set aside stays, and that is said.
    #[test]
    fn an_entry_that_cannot_be_looked_at_is_left() {
        let out = scratch("unreadable");
        old_index(&out);
        let before = snapshot(&out);
        let aside = out.join(".toa-tmp-1-dead-0/.old");
        std::fs::create_dir_all(&aside).unwrap();
        std::fs::write(aside.join("state.json"), "older").unwrap();
        let mut stand = Stand::new(usize::MAX, |_: &Path, _: &Path| false);
        stand.unreadable.push(out.join("state.json"));
        let said = put_back_aside_by(&stand, &out).unwrap_err();
        assert!(said.contains("cannot be put back whole"), "{said}");
        assert_eq!(snapshot(&out), before);
        assert_eq!(std::fs::read_to_string(aside.join("state.json")).unwrap(), "older");
        let _ = std::fs::remove_dir_all(&out);
    }
}
