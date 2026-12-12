//! Where things are, `toa source` (7.3; 7.6, "the tool should be able to list the files a tree
//! needs, and check that they are all there"): from objects or drafts, as far down as asked, each
//! object found on this machine and verified from its files (7.4), or the source it would be
//! fetched from, or why not; and the file dependencies merged by file name (3.3.2), each matched
//! to a file of this machine by the file lines of the workspace list in three tiers. No object is
//! fetched. Nothing stops at the first problem: everything is listed. `references` are not
//! followed; `base` is not needed to use an object (5.2).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use toa_core::object::{self, FileItem};
use toa_core::source::{FileLine, Line, ObjectLine, Source};
use toa_core::{name, source};

use crate::assemble::{match_file, Found, Hashes, LocalFiles, Matched, Unmatched};

/// Compare the known dependency columns of two manifests in their JSON form (7.5).
/// Notes, item order and the choice of shorthand do not change what is required.
pub fn dependencies_changed(old: &serde_json::Value, new: &serde_json::Value) -> bool {
    fn requirements(manifest: &serde_json::Value) -> BTreeSet<Requirement<'_>> {
        let deps = &manifest["dependencies"];
        let mut items = BTreeSet::new();
        for item in deps["toa"].as_array().into_iter().flatten() {
            if let Some(name) = item.as_str().or_else(|| item["object"].as_str()) {
                items.insert(Requirement::Object(name));
            }
        }
        for item in deps["file"].as_array().into_iter().flatten() {
            if let Some(file) = item.as_str().or_else(|| item["file"].as_str()) {
                let matches =
                    item["match"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str).collect();
                items.insert(Requirement::File(file, item["sha256"].as_str(), matches));
            }
        }
        items
    }

    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Requirement<'a> {
        Object(&'a str),
        File(&'a str, Option<&'a str>, BTreeSet<&'a str>),
    }

    requirements(old) != requirements(new)
}

/// What looking for an object gave.
pub enum Lookup {
    /// On this machine (an object verified, or a draft).
    Here(Found),
    /// Not here: the source it would be fetched from, and what it depends on as the list that
    /// gave the source caches it (5.1), when it does.
    There { from: String, source: Source, dependencies: Option<Vec<String>> },
    /// Why it is neither.
    Missing(String),
}

/// How far down to look.
#[derive(Debug, Clone, Copy, Default)]
pub struct Depth {
    /// The dependencies of what is given (`-d`): the objects of its `dependencies.toa`, the files
    /// of its `dependencies.file`.
    pub deps: bool,
    /// The whole tree of objects (`-r`); with `deps`, the files of all of them.
    pub tree: bool,
}

/// An object of the tree.
#[derive(Debug, Clone)]
pub struct NeededObject {
    pub name: String,
    /// Where it is, when found (and, for an object, verified from its files).
    pub path: Option<PathBuf>,
    /// Not here: the source it would be fetched from.
    pub from: Option<(String, Source)>,
    /// Not here, and what it depends on is not known (no list caches it): what lies below it
    /// cannot be told until it is fetched.
    pub deps_unknown: bool,
    /// Not here, and its files are asked for: they are not known until it is fetched.
    pub files_unknown: bool,
    /// Why it is not there.
    pub problem: Option<String>,
    /// Columns of `dependencies` this tool does not know (3.3.1): what else it needs cannot be told.
    pub unknown_columns: Vec<String>,
}

/// What one object asks of a file, and what this machine gives.
#[derive(Debug, Clone)]
pub struct Asked {
    pub object: String,
    pub item: FileItem,
    pub result: Result<Matched, Unmatched>,
}

/// A file dependency of the tree, merged by file name (3.3.2).
#[derive(Debug, Clone)]
pub struct NeededFile {
    pub file: String,
    /// Every `match` string any object gives, and every `sha256`.
    pub matches: Vec<String>,
    pub sha256: Vec<String>,
    /// Whether a test plan or an evidence record asks for it: the models of a run, and the files
    /// it lists beside them, which a run must have (7.6). Other file dependencies, such as the
    /// device definition files of circuit netlists, do not go into a simulation.
    pub for_runs: bool,
    pub asked: Vec<Asked>,
}

impl NeededFile {
    pub fn matched(&self) -> bool {
        self.asked.iter().all(|a| a.result.is_ok())
    }
    /// The files of this machine it is matched to.
    pub fn paths(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> =
            self.asked.iter().filter_map(|a| a.result.as_ref().ok().map(|m| m.path.clone())).collect();
        v.sort();
        v.dedup();
        v
    }
}

/// What a tree needs.
#[derive(Debug, Clone, Default)]
pub struct Needs {
    pub root: String,
    pub objects: Vec<NeededObject>,
    pub files: Vec<NeededFile>,
    /// No workspace list with file lines was there to match the files with.
    pub no_map: bool,
}

impl Needs {
    /// Everything found: every object here or at a source, nothing below left unknown, every file
    /// matched and checked.
    pub fn complete(&self) -> bool {
        self.objects
            .iter()
            .all(|o| o.problem.is_none() && o.unknown_columns.is_empty() && !o.deps_unknown && !o.files_unknown)
            && self.files.iter().all(NeededFile::matched)
    }

    /// The file lines a template adds: for each file that has no file line at all for some
    /// object, one line with an empty path, with the `sha256` the objects give (one line for each
    /// when they give different ones), without `object`.
    pub fn template(&self) -> Vec<source::FileLine> {
        self.files
            .iter()
            .flat_map(|f| f.lines(None, &[], f.asked.iter().filter(|a| matches!(a.result, Err(Unmatched::NoLine(_))))))
            .collect()
    }
}

/// Walk from `roots` (names `find` can find, drafts among them), as far down as `depth` says.
pub fn needs(
    roots: &[String],
    depth: Depth,
    find: &mut dyn FnMut(&str) -> Lookup,
    map: Option<&LocalFiles>,
    hashes: &mut Hashes,
) -> Needs {
    let mut out = Needs { root: roots.join(", "), no_map: map.is_none() && depth.deps, ..Default::default() };
    // a name and how far down it is
    let mut todo: Vec<(String, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut i = 0;
    let below = |level: usize| depth.tree || (depth.deps && level == 0);
    let files_of = |level: usize| depth.deps && (depth.tree || level == 0);
    while i < todo.len() {
        let (n, level) = todo[i].clone();
        i += 1;
        if !seen.insert(n.clone()) {
            continue;
        }
        let add = |todo: &mut Vec<(String, usize)>, deps: Vec<String>| {
            if below(level) {
                for d in deps {
                    if !seen.contains(&d) && !todo.iter().any(|(x, _)| *x == d) {
                        todo.push((d, level + 1));
                    }
                }
            }
        };
        let mut o = NeededObject {
            name: n.clone(),
            path: None,
            from: None,
            deps_unknown: false,
            files_unknown: false,
            problem: None,
            unknown_columns: Vec::new(),
        };
        match find(&n) {
            Lookup::Here(f) => {
                let rel = object::dependencies(&f.manifest);
                add(&mut todo, rel.objects());
                if files_of(level) {
                    let for_runs = matches!(f.prefix(), "tpl" | "evd");
                    for item in rel.file {
                        out.ask(&n, item, for_runs, map, hashes);
                    }
                }
                o.path = Some(f.dir.clone());
                o.unknown_columns = rel.other;
            }
            Lookup::There { from, source, dependencies } => {
                o.deps_unknown = below(level) && dependencies.is_none();
                o.files_unknown = files_of(level);
                add(&mut todo, dependencies.unwrap_or_default());
                o.from = Some((from, source));
            }
            Lookup::Missing(why) => o.problem = Some(why),
        }
        out.objects.push(o);
    }
    out.files.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

impl Needs {
    /// One file an object asks for, matched to a file here.
    fn ask(&mut self, n: &str, item: FileItem, for_runs: bool, map: Option<&LocalFiles>, hashes: &mut Hashes) {
        let result = match map {
            Some(lf) => match_file(lf, n, &item, hashes),
            None => Err(Unmatched::NoLine(format!(
                "{} cannot be matched: no workspace list with file lines (7.6)",
                item.file
            ))),
        };
        let at = match self.files.iter().position(|x| x.file == item.file) {
            Some(k) => k,
            None => {
                self.files.push(NeededFile {
                    file: item.file.clone(),
                    matches: Vec::new(),
                    sha256: Vec::new(),
                    for_runs: false,
                    asked: Vec::new(),
                });
                self.files.len() - 1
            }
        };
        let nf = &mut self.files[at];
        nf.for_runs |= for_runs;
        for m in &item.matches {
            if !nf.matches.contains(m) {
                nf.matches.push(m.clone());
            }
        }
        if let Some(s) = &item.sha256 {
            if !nf.sha256.contains(s) {
                nf.sha256.push(s.clone());
            }
        }
        nf.asked.push(Asked { object: n.to_string(), item, result });
    }

    /// The lines of a source list (source/2) for what was found, for `list` (`toa source -o`):
    /// an object line for each object, with its source (a path relative to the directory of
    /// `list`, or the git source found), without sources when not found; a file line for each
    /// file matched, with its path, and, as [`Needs::template`] gives them, lines with an empty
    /// path for those not matched. Keep existing assignments and qualify new ones by object
    /// when a generic line already names a different path for the same file and hash. Drafts
    /// are left out: a list names objects.
    pub fn lines(&self, list: &Path, have: &[Line]) -> Vec<Line> {
        let dir = list.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let dir = crate::fetch::plain_absolute(dir);
        let mut out: Vec<Line> = Vec::new();
        let has_object =
            |out: &[Line], n: &str| out.iter().chain(have).any(|l| matches!(l, Line::Object(o) if o.object == n));
        for o in &self.objects {
            if !name::is_object_name(&o.name) || has_object(&out, &o.name) {
                continue;
            }
            let sources = match (&o.path, &o.from) {
                (Some(p), _) => vec![Source::Local(path_from(&dir, p))],
                (None, Some((_, s))) => vec![s.clone()],
                _ => Vec::new(),
            };
            out.push(Line::Object(ObjectLine { object: o.name.clone(), sources, ..Default::default() }));
        }
        for file in &self.files {
            let existing: Vec<_> = have
                .iter()
                .filter_map(|line| match line {
                    Line::File(f) if f.file == file.file => Some(f),
                    _ => None,
                })
                .collect();
            out.extend(file.lines(Some(&dir), &existing, file.asked.iter()).into_iter().map(Line::File));
        }
        out
    }
}

impl NeededFile {
    fn lines<'a>(
        &self,
        dir: Option<&Path>,
        existing: &[&FileLine],
        asked: impl Iterator<Item = &'a Asked>,
    ) -> Vec<FileLine> {
        let mut groups = std::collections::BTreeMap::<(Option<String>, String), Vec<String>>::new();
        for ask in asked {
            let path = dir.zip(ask.result.as_ref().ok()).map_or_else(String::new, |(d, m)| path_from(d, &m.path));
            if existing.iter().any(|line| match &line.object {
                Some(names) => names.contains(&ask.object),
                None => line.sha256 == ask.item.sha256 && (line.path == path || path.is_empty()),
            }) {
                continue;
            }
            let group = groups.entry((ask.item.sha256.clone(), path)).or_default();
            if !group.contains(&ask.object) {
                group.push(ask.object.clone());
            }
        }
        let mut counts = std::collections::BTreeMap::new();
        for (hash, _) in groups.keys() {
            *counts.entry(hash.clone()).or_insert(0) += 1;
        }
        for line in existing.iter().filter(|line| line.object.is_none()) {
            *counts.entry(line.sha256.clone()).or_insert(0) += 1;
        }
        // A hash identifies its own line when all its consumers agree on the path.
        // Otherwise give names to the conflicting lines, so matching never picks the wrong one.
        groups
            .into_iter()
            .map(|((sha256, path), objects)| FileLine {
                file: self.file.clone(),
                path,
                object: (counts[&sha256] > 1).then_some(objects),
                sha256,
            })
            .collect()
    }
}

/// A path for a list of this machine: relative to its directory when inside it, else absolute;
/// `/` between levels.
fn path_from(dir: &Path, p: &Path) -> String {
    let p = crate::fetch::plain_absolute(p);
    match p.strip_prefix(dir) {
        Ok(r) if !r.as_os_str().is_empty() => r.to_string_lossy().replace('\\', "/"),
        _ => p.to_string_lossy().replace('\\', "/"),
    }
}

/// Add lines to a list of this machine, after its lines, which are left as they are; a list not
/// there is made with its header.
pub fn add_lines(list: &Path, lines: &[Line]) -> std::io::Result<()> {
    let mut text = match std::fs::read_to_string(list) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => format!("{{\"toa\": \"{}\"}}\n", source::HEADER),
        Err(e) => return Err(e),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for l in lines {
        text.push_str(&source::line_text(l));
        text.push('\n');
    }
    if let Some(d) = list.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d)?;
    }
    // the one kind of temporary name, held by this run, which a killed run leaves to clean
    // (docs/toa-commands.md 1.2; Gemini R7-108)
    let parent = list.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let tmp = crate::tmp::name_in(parent)?;
    let r = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, list));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    crate::tmp::done(parent);
    r
}

/// The drafts under a directory, by name, for [`crate::assemble::Local::drafts`]: a draft is
/// found by its own name, with no name sealing would give (it is not assembled).
pub fn drafts_in(dir: &Path) -> Vec<(String, PathBuf)> {
    crate::seal::scan(dir)
        .map(|s| {
            s.drafts
                .into_iter()
                .filter_map(|p| {
                    let n = p.file_name()?.to_str()?.to_string();
                    name::is_draft_name(&n).then_some((n, p))
                })
                .collect()
        })
        .unwrap_or_default()
}
