//! The objects on this machine a draft names, found by the workspace lists and read once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toa_core::history::History;
use toa_core::manifest::Node;
use toa_core::name;
use toa_core::object;
use toa_core::source::{self, IncludeLine, Kind, Line, ObjectLine, Source};
use toa_core::{history, tree};

use super::{leaf, scan, shown};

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
pub(super) fn spelled_as_git(root: Option<&Path>, dir: &Path) -> PathBuf {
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
pub(super) fn source_list(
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
