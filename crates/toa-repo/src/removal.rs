//! `toa new removal`: the removal record of an object of a library (4.2), written beside the
//! object. Its content is read from the object directory, verified from its files first (7.4),
//! never from git; `label` and `sources` come from the library list and the source list beside
//! the object, and only `git` sources are copied (6.5).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use toa_core::manifest::{self, Node};
use toa_core::source::{self, Source};
use toa_core::{history, tree, Problem};

/// What the user gives.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub reason: Option<String>,
    /// A commit of the publication branch that holds the object, given by the user; not checked.
    pub commit: Option<String>,
    /// The address of this library: its `git` sources are not copied.
    pub to: Option<String>,
}

fn problem(object: &str, code: &'static str, m: String) -> Box<Problem> {
    Box::new(Problem::error(code, "4.2", object.to_string(), m).of(object))
}

/// The root of the library an object is in: the first directory above it holding what a
/// library's root holds (6.1): `.gitattributes`, `.git`, or `library.source.jsonl`, which a
/// library may not have yet.
pub(crate) fn library_root(object_dir: &Path) -> Option<PathBuf> {
    let abs = std::path::absolute(object_dir).ok()?;
    abs.ancestors()
        .skip(1)
        .find(|d| {
            d.join(".gitattributes").is_file() || d.join(".git").exists() || d.join(source::LIBRARY_LIST).is_file()
        })
        .map(Path::to_path_buf)
}

/// The record of the object at `dir`, and where it goes. `Err` with the problem when the object
/// does not verify, is not in a library, or the record would not keep 4.2.
pub fn record(dir: &Path, opts: &Options) -> Result<(PathBuf, Vec<u8>), Box<Problem>> {
    let object = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let v = crate::fs::verify_dir(dir).map_err(|e| problem(&object, "E_REMOVAL_READ", e.to_string()))?;
    if let Some(p) = v.problems.iter().find(|p| p.is_error()) {
        return Err(problem(&object, "E_REMOVAL_OBJECT", format!("the object does not verify from its files: {p}")));
    }
    let root = library_root(dir).ok_or_else(|| {
        problem(
            &object,
            "E_REMOVAL_LIBRARY",
            "no directory above the object holds .gitattributes, .git or library.source.jsonl, so its library is not known"
                .into(),
        )
    })?;
    let abs = std::path::absolute(dir).map_err(|e| problem(&object, "E_REMOVAL_READ", e.to_string()))?;
    let path = abs.strip_prefix(&root).map(crate::seal::shown).unwrap_or_default();
    let mb = std::fs::read(dir.join(tree::MANIFEST)).map_err(|e| problem(&object, "E_REMOVAL_READ", e.to_string()))?;
    let m =
        manifest::parse(&mb).map_err(|_| problem(&object, "E_REMOVAL_READ", "its toa.yaml cannot be read".into()))?;
    // no history.json: none; one that cannot be read stops, never taken for none
    let hist = match std::fs::read(dir.join(tree::HISTORY)) {
        Ok(b) => {
            Some(history::read(&b).map_err(|e| problem(&object, "E_REMOVAL_READ", format!("its history.json: {e}")))?)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(problem(&object, "E_REMOVAL_READ", format!("its history.json: {e}"))),
    };
    let beside = sidecar_line(dir, &object);
    let in_library = library_line(&root, &object);
    let label =
        in_library.as_ref().and_then(|l| l.label.clone()).or_else(|| beside.as_ref().and_then(|l| l.label.clone()));
    let mut sources: Vec<Value> = Vec::new();
    let all = beside
        .map(|l| l.sources)
        .unwrap_or_default()
        .into_iter()
        .chain(in_library.map(|l| l.sources).unwrap_or_default());
    for s in all {
        let Source::Git { git: a, commit, path } = s else { continue };
        if opts.to.as_deref().is_some_and(|o| source::same_address(o, &a)) {
            continue;
        }
        let mut v = Map::new();
        v.insert("git".into(), a.into());
        if let Some(c) = commit {
            v.insert("commit".into(), c.into());
        }
        if let Some(p) = path {
            v.insert("path".into(), p.into());
        }
        let v = Value::Object(v);
        if !sources.contains(&v) && sources.len() < source::MAX_SOURCES {
            sources.push(v);
        }
    }
    let mut r = Map::new();
    r.insert("toa".into(), crate::library::REMOVED_FORMAT.into());
    r.insert("object".into(), object.clone().into());
    if let Some(c) = &opts.commit {
        r.insert("commit".into(), c.as_str().into());
    }
    r.insert("path".into(), path.into());
    if let Some(l) = m.get("license").and_then(Node::as_str) {
        r.insert("license".into(), l.into());
    }
    if let Some(l) = label {
        r.insert("label".into(), l.into());
    }
    if let Some(b) = toa_core::object::base(&m) {
        r.insert("base".into(), b.into());
    }
    if let Some(h) = hist {
        r.insert("history".into(), h.history.into());
    }
    if let Some(t) = &opts.reason {
        r.insert("reason".into(), t.as_str().into());
    }
    if !sources.is_empty() {
        r.insert("sources".into(), Value::Array(sources));
    }
    let mut bytes = serde_json::to_vec_pretty(&Value::Object(r)).unwrap_or_default();
    bytes.push(b'\n');
    if let Err(ms) = crate::library::read_removal(&bytes, &object) {
        return Err(problem(&object, "E_REMOVAL_FORM", format!("the record would not keep 4.2: {}", ms.join("; "))));
    }
    let at = dir.with_file_name(format!("{object}.removed.json"));
    Ok((at, bytes))
}

/// The object's own line in the source list beside it.
fn sidecar_line(dir: &Path, object: &str) -> Option<source::ObjectLine> {
    let bytes = std::fs::read(dir.with_file_name(format!("{object}{}", source::SUFFIX))).ok()?;
    let r = source::read(&bytes, false, source::Kind::Sidecar, source::MAX_SIDECAR_LIST, "");
    source::merged_objects(&r.lines).into_iter().find(|l| l.object == object)
}

/// The object's line in the library list or its volumes.
fn library_line(root: &Path, object: &str) -> Option<source::ObjectLine> {
    let mut files = vec![root.join(source::LIBRARY_LIST)];
    if let Ok(rd) = std::fs::read_dir(root.join(source::LIBRARY_VOLUMES)) {
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        files.extend(v);
    }
    files.iter().find_map(|f| {
        let bytes = std::fs::read(f).ok()?;
        let r = source::read(&bytes, false, source::Kind::Library, source::MAX_VOLUME, "");
        source::merged_objects(&r.lines).into_iter().find(|l| l.object == object)
    })
}
