//! A library: the library check (6.4), on a directory (docs/toa-commands.md 3.7) and, for the
//! index of the second draft until it is rewritten, on a commit of git; the publication branch
//! (6.3), which only that index still reads.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::history::History;
use toa_core::library::{self, Found, Listed, Sidecar};
use toa_core::manifest::{self, Node};
use toa_core::name::{self, Form};
use toa_core::object;
use toa_core::source::{self, Kind, Line};
use toa_core::tree;
use toa_core::{history, Problem};

use crate::git::{Git, GitError};

/// The default publication branch (6.3).
pub(crate) const DEFAULT_BRANCH: &str = "main";

/// Limits the deployment sets for the library check.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Entries of a listing.
    pub max_entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_entries: 2_000_000 }
    }
}

/// What the library check found.
#[derive(Debug, Default)]
pub struct Report {
    pub problems: Vec<Problem>,
    /// Item 9: the references to objects not in this library, each with the paths that refer.
    pub outside: BTreeMap<String, Vec<String>>,
    /// Object directories checked.
    pub objects: usize,
    /// What was not checked: what, and why.
    pub unchecked: Vec<(String, String)>,
    /// The objects of the library, by name: their paths and what their files say (for the
    /// checks made on top: rules tables, type checks).
    pub here: BTreeMap<String, Vec<String>>,
}

/// Reads the bytes of a file of a listing, at most `max` of them.
type Reader<'a> = Box<dyn Fn(&Listed, u64) -> Result<Vec<u8>, String> + 'a>;

fn err(code: &'static str, section: &'static str, path: impl Into<String>, msg: impl Into<String>) -> Problem {
    Problem::error(code, section, path, msg)
}

/// What one object's files say, read once per distinct object.
#[derive(Debug, Clone, Default)]
struct Files {
    manifest: Option<Node>,
    history: Option<History>,
}

impl Files {
    /// The ancestors along `base`.
    fn ancestors(&self) -> &[String] {
        self.history.as_ref().map(|h| h.history.as_slice()).unwrap_or(&[])
    }
}

struct Checker<'a> {
    read: Reader<'a>,
    listing: Vec<Listed>,
    by_path: BTreeMap<String, usize>,
    found: Vec<Found>,
    /// The paths of `found`.
    paths: library::ObjectPaths,
    names: BTreeSet<String>,
    report: Report,
}

impl Checker<'_> {
    fn blob(&mut self, e: &Listed, max: u64, code: &'static str, section: &'static str) -> Option<Vec<u8>> {
        match e.size {
            Some(n) if n > max => {
                self.report.problems.push(err(code, section, &e.path, format!("{n} bytes; at most {max}")));
                return None;
            }
            None => {
                self.report.problems.push(err(code, section, &e.path, "not a file"));
                return None;
            }
            _ => {}
        }
        match (self.read)(e, max) {
            Ok(b) => Some(b),
            Err(x) => {
                self.report.problems.push(err("E_LIB_READ", section, &e.path, x));
                None
            }
        }
    }

    fn get(&self, path: &str) -> Option<&Listed> {
        self.by_path.get(path).map(|&i| &self.listing[i])
    }
}

/// The library check (6.4) of commit `new` against `base`, the current head of the publication
/// branch (`None` for the first commit of a library). An error in one object or file is
/// reported for it alone; the check goes on. A [`GitError`] means the check could not run.
pub fn check(git: &dyn Git, repo: &Path, new: &str, base: Option<&str>, limits: &Limits) -> Result<Report, GitError> {
    check_listed_git(git, repo, new, base, limits).map(|(r, _)| r)
}

/// As [`check`], and the listing of the commit it read, so that the index lists each commit once
/// (codex-12); when it read none, why. Only the listing checked goes with the check's report: a
/// listing read again would go with the objects never checked (codex-s1).
pub(crate) fn check_listed_git(
    git: &dyn Git,
    repo: &Path,
    new: &str,
    base: Option<&str>,
    limits: &Limits,
) -> Result<(Report, Result<Vec<Listed>, String>), GitError> {
    let mut report = Report::default();

    // item 1: the repository
    let format = git.object_format(repo)?;
    if format != "sha1" {
        report.problems.push(err("E_LIB_FORMAT", "6.1", "", format!("the repository uses {format}, not SHA-1")));
    }
    let Some(new_commit) = git.resolve_commit(repo, new)? else {
        let why = format!("'{new}' is not a commit");
        report.problems.push(err("E_LIB_LISTING", "6.4", "", why.clone()));
        return Ok((report, Err(why)));
    };
    if let Some(b) = base {
        match git.resolve_commit(repo, b)? {
            Some(bc) if git.is_ancestor(repo, &bc, &new_commit)? => {}
            Some(_) => report.problems.push(err(
                "E_LIB_HISTORY",
                "6.4",
                "",
                "the new commit is not a descendant of the base: history was rewritten",
            )),
            None => report.problems.push(err("E_LIB_HISTORY", "6.4", "", format!("the base '{b}' is not a commit"))),
        }
    }
    let listing = match git.list_tree(repo, &new_commit, limits.max_entries) {
        Ok(l) => l,
        Err(e @ (GitError::TooLarge(_) | GitError::Unreadable(_) | GitError::Failed { .. })) => {
            report.problems.push(err("E_LIB_LISTING", "6.4", "", format!("the listing cannot be read: {e}")));
            return Ok((report, Err(e.to_string())));
        }
        Err(e) => return Err(e),
    };
    let found = library::objects(&listing);
    let names: BTreeSet<String> = found.iter().map(|f| f.name.clone()).collect();
    let by_path = listing.iter().enumerate().map(|(i, e)| (e.path.clone(), i)).collect();
    let read: Reader = Box::new(move |e: &Listed, max: u64| git.read_blob(repo, &e.id, max).map_err(|x| x.to_string()));
    let paths = library::ObjectPaths::of(&found);
    let mut c = Checker { read, listing, by_path, found, paths, names, report };

    whole_library(&mut c);
    let files = objects(&mut c);
    outside_objects(&mut c);
    library_yaml(&mut c);
    let marked = source_lists(&mut c);
    let base_listing = match base {
        Some(b) => match git.resolve_commit(repo, b)? {
            Some(bc) => match git.list_tree(repo, &bc, limits.max_entries) {
                Ok(l) => Some(l),
                Err(e) => {
                    c.report.problems.push(err("E_LIB_LISTING", "6.4", "", format!("the base cannot be read: {e}")));
                    None
                }
            },
            None => None,
        },
        None => None,
    };
    notes(&mut c, base_listing.as_deref());
    removals(&mut c, base_listing.as_deref(), git, repo, &new_commit);
    removals_agree(&mut c);
    lineage(&mut c, &files);
    latest_marks(&mut c, &files, &marked);
    c.report.objects = c.found.len();
    Ok((c.report, Ok(c.listing)))
}

/// Item 1 on the listing: modes, `.gitattributes`, `.gitmodules`; item 3 on names.
fn whole_library(c: &mut Checker) {
    let mut attributes = Vec::new();
    for i in 0..c.listing.len() {
        let e = c.listing[i].clone();
        let leaf = e.leaf().to_string();
        let inside = c.paths.inside(&e.path);
        if !inside {
            let mode_problem = match e.mode.as_str() {
                "100644" | "040000" => None,
                "100755" => Some("an executable file"),
                "120000" => Some("a symbolic link"),
                "160000" => Some("a submodule"),
                _ => Some("an entry that is not a regular file or a directory"),
            };
            if let Some(m) = mode_problem {
                c.report.problems.push(err("E_LIB_MODE", "6.1", &e.path, format!("{m}: only 100644 and 40000")));
            }
        }
        let lower = leaf.to_ascii_lowercase();
        if lower == library::ATTRIBUTES {
            attributes.push(e.clone());
        }
        if lower == library::MODULES {
            c.report.problems.push(err("E_LIB_GITMODULES", "6.1", &e.path, "no .gitmodules anywhere"));
        }
        // item 3: draft names as names, and names that start with one and a dot (inside a
        // sidecar directory only the first: nothing there is a sidecar)
        let draft = name::form(&leaf) == Form::Draft
            || (!library::inside_sidecar_dir(&e.path)
                && library::sidecar_of(&leaf).is_some_and(|(b, _)| name::form(b) == Form::Draft));
        if draft {
            c.report.problems.push(err("E_LIB_DRAFT", "2.4", &e.path, "a draft name on a publication branch"));
        }
        // item 2, last part: an object name is only the name of a directory
        if !e.is_tree() && name::is_object_name(&leaf) {
            c.report.problems.push(err(
                "E_LIB_NOT_DIR",
                "6.4",
                &e.path,
                "an object name is only the name of a directory",
            ));
        }
    }
    let root: Vec<&Listed> = attributes.iter().filter(|e| e.path == library::ATTRIBUTES).collect();
    for e in &attributes {
        if e.path != library::ATTRIBUTES {
            c.report.problems.push(err(
                "E_LIB_ATTRIBUTES",
                "6.1",
                &e.path,
                "only one .gitattributes, at the root, in lower case",
            ));
        }
    }
    match root.first() {
        Some(e) if e.is_regular_file() => {
            let e = (*e).clone();
            if let Some(bytes) = c.blob(&e, 64 * 1024, "E_LIB_ATTRIBUTES", "6.1") {
                for m in library::attributes_problems(&bytes) {
                    c.report.problems.push(err("E_LIB_ATTRIBUTES", "6.1", &e.path, m));
                }
            }
        }
        Some(e) => c.report.problems.push(err("E_LIB_ATTRIBUTES", "6.1", &e.path, "is a regular file")),
        None => c.report.problems.push(err(
            "E_LIB_ATTRIBUTES",
            "6.1",
            library::ATTRIBUTES,
            "a library has a .gitattributes at its root with the line '* -text'",
        )),
    }
}

/// Items 2 and 4 for every object directory; each distinct object's files are read once.
fn objects(c: &mut Checker) -> BTreeMap<String, Files> {
    let mut read: BTreeMap<String, Files> = BTreeMap::new();
    for k in 0..c.found.len() {
        let f = c.found[k].clone();
        let problems = library::verify_listing(&f, &c.listing);
        let valid = problems.is_empty();
        c.report.problems.extend(problems);
        if !valid || read.contains_key(&f.name) {
            continue;
        }
        let files = object_files(c, &f);
        read.insert(f.name.clone(), files);
    }
    read
}

/// Item 4 for one object: the manifest, the type file, `history.json`, and the draft names of
/// item 3. The checks of content are not made here (6.4 item 4): sealing lets them pass with `-f`,
/// and an object so sealed is still a valid object (3.5).
fn object_files(c: &mut Checker, f: &Found) -> Files {
    let mut out = Files::default();
    let prefix = name::prefix_of(&f.name).unwrap_or("").to_string();
    let at = |rel: &str| format!("{}/{rel}", f.path);
    let members: Vec<(String, Listed)> =
        f.members.iter().map(|&i| (c.listing[i].path[f.path.len() + 1..].to_string(), c.listing[i].clone())).collect();
    let paths: Vec<&str> = members.iter().filter(|(_, e)| e.is_blob()).map(|(p, _)| p.as_str()).collect();
    let get = |p: &str| members.iter().find(|(r, _)| r == p).map(|(_, e)| e.clone());
    let drafts_in = |root: &Node, file: &str, c: &mut Checker| {
        root.walk(&mut Vec::new(), &mut |path, n| {
            if let Some(s) = n.as_str() {
                if name::is_draft_name(s) {
                    c.report.problems.push(err(
                        "E_LIB_DRAFT",
                        "2.4",
                        format!("{}:{}", at(file), path.join("/")),
                        format!("the draft name '{s}' on a publication branch"),
                    ));
                }
            }
        });
        root.keys(&mut |path, k| {
            if name::is_draft_name(&k.text) {
                c.report.problems.push(err(
                    "E_LIB_DRAFT",
                    "2.4",
                    format!("{}:{}", at(file), path.join("/")),
                    format!("the draft name '{}' on a publication branch, as a key", k.text),
                ));
            }
        });
    };

    match get(tree::MANIFEST) {
        Some(e) => {
            if let Some(bytes) = c.blob(&e, manifest::MAX_BYTES as u64, "E_MANIFEST_BYTES", "3.2") {
                match manifest::parse(&bytes) {
                    Ok(root) => {
                        // checks of content come as warnings (3.5): said, never failing the check
                        for mut p in object::check_manifest(&prefix, &root, &paths, object::Strictness::Reading) {
                            p.path = at(&p.path);
                            c.report.problems.push(p);
                        }
                        drafts_in(&root, tree::MANIFEST, c);
                        // item 9: dependencies not in this library
                        for (i, n) in object::dependencies(&root).objects().into_iter().enumerate() {
                            if name::is_object_name(&n) && !c.names.contains(&n) {
                                c.report
                                    .outside
                                    .entry(n)
                                    .or_default()
                                    .push(format!("{}:dependencies/toa/{i}", at(tree::MANIFEST)));
                            }
                        }
                        out.manifest = Some(root);
                    }
                    Err(ps) => {
                        for mut p in ps {
                            p.path = at(&p.path);
                            c.report.problems.push(p);
                        }
                    }
                }
            }
        }
        None => {
            c.report.problems.push(err("E_TREE_NO_MANIFEST", "3.1", at(tree::MANIFEST), "an object has a toa.yaml"))
        }
    }
    let tf = tree::type_file(&prefix);
    if let Some(e) = get(&tf) {
        if let Some(bytes) = c.blob(&e, manifest::MAX_BYTES as u64, "E_TYPE_FILE", "3.5") {
            match manifest::parse_as(&bytes, &tf) {
                Ok(root) => drafts_in(&root, &tf, c),
                Err(ps) => {
                    for mut p in ps {
                        p.path = at(&p.path);
                        c.report.problems.push(p);
                    }
                }
            }
        }
    }
    let base = out.manifest.as_ref().and_then(object::base);
    match get(tree::HISTORY) {
        Some(e) => {
            if let Some(bytes) = c.blob(&e, manifest::MAX_BYTES as u64, "E_HISTORY", "3.4") {
                match history::read(&bytes) {
                    Ok(h) => {
                        if out.manifest.is_none() {
                            // the manifest was reported; base is unknown
                        } else if base.is_none() {
                            c.report.problems.push(err(
                                "E_HISTORY",
                                "3.4",
                                at(tree::HISTORY),
                                "there is a history.json, which an object without base does not have",
                            ));
                        } else if base.as_deref() != Some(h.history[0].as_str()) {
                            c.report.problems.push(err(
                                "E_HISTORY",
                                "3.4",
                                at(tree::HISTORY),
                                "its first item is not base",
                            ));
                        }
                        out.history = Some(h);
                    }
                    Err(m) => c.report.problems.push(err("E_HISTORY", "3.4", at(tree::HISTORY), m)),
                }
            }
        }
        None if base.is_some() && out.manifest.is_some() => {
            c.report.problems.push(err("E_HISTORY", "3.4", at(tree::HISTORY), "an object with base has a history.json"))
        }
        None => {}
    }
    out
}

/// Item 5: names outside objects, the path budget, sidecar names.
fn outside_objects(c: &mut Checker) {
    for i in 0..c.listing.len() {
        let e = c.listing[i].clone();
        // the path budget is only a recommendation (6.2), not checked (6.4 item 5)
        if c.paths.inside(&e.path) {
            continue;
        }
        let leaf = e.leaf();
        if !e.utf8 {
            c.report.problems.push(err("E_LIB_NAME", "6.2", &e.path, "a name that is not UTF-8"));
        } else if let Some(w) = tree::component_problem(leaf, true) {
            c.report.problems.push(err("E_LIB_NAME", "6.2", &e.path, w));
        }
        // inside a .notes or .stamps directory nothing is a sidecar, and nothing may be taken for
        // an object: no directory there has an object name (a draft name is item 3, a file with
        // an object name item 2)
        if library::inside_sidecar_dir(&e.path) {
            if e.is_tree() && name::is_object_name(leaf) {
                c.report.problems.push(err(
                    "E_LIB_SIDECAR",
                    "6.4",
                    &e.path,
                    "an object name inside a .notes or .stamps directory: nothing in one is an object",
                ));
            }
            continue;
        }
        if let Some((base, kind)) = library::sidecar_of(leaf) {
            if name::form(base) != Form::Object {
                continue; // a draft's, reported as item 3
            }
            let ok = match kind {
                Some(Sidecar::Notes | Sidecar::Stamps) => e.is_tree(),
                Some(Sidecar::SourceList | Sidecar::Removal) => e.is_regular_file(),
                None => false,
            };
            if !ok {
                c.report.problems.push(err(
                    "E_LIB_SIDECAR",
                    "4",
                    &e.path,
                    "a name that starts with an object name and a dot is a .notes directory, a .source.jsonl file, \
                     a .removed.json file or a .stamps directory",
                ));
            }
        }
    }
    // what a stamps directory holds keeps only the rules of every path above (4.3, decisions
    // 11-25): any proof, of any kind, size or name, in directories of its own too

    // item 3 of 3.1 outside objects too: no two names of one directory differ only in case
    let mut by_dir: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for e in &c.listing {
        let parent = e.path.rsplit_once('/').map_or("", |(p, _)| p).to_string();
        // an object's own members are checked by its tree (item 2)
        if c.paths.contains(&parent) || c.paths.inside(&parent) {
            continue;
        }
        by_dir.entry((parent, e.leaf().to_lowercase())).or_default().push(e.path.clone());
    }
    for ((_, _), paths) in by_dir.into_iter().filter(|(_, v)| v.len() > 1) {
        c.report.problems.push(err(
            "E_LIB_NAME",
            "6.2",
            &paths[1],
            format!("differs from {} only in case (3.1)", paths[0]),
        ));
    }
    // no directory that holds an object or a sidecar file starts with a dot, at any depth (6.2)
    let mut holders: Vec<String> = c.found.iter().map(|f| f.path.clone()).collect();
    holders.extend(
        c.listing
            .iter()
            .filter(|e| !c.paths.inside(&e.path) && !library::inside_sidecar_dir(&e.path))
            .filter(|e| library::sidecar_of(e.leaf()).is_some_and(|(b, _)| name::form(b) == Form::Object))
            .map(|e| e.path.clone()),
    );
    let mut said = BTreeSet::new();
    for h in holders {
        let Some((dirs, _)) = h.rsplit_once('/') else { continue };
        let mut at = String::new();
        for d in dirs.split('/') {
            at = if at.is_empty() { d.to_string() } else { format!("{at}/{d}") };
            if d.starts_with('.') && said.insert(at.clone()) {
                c.report.problems.push(err(
                    "E_LIB_NAME",
                    "6.2",
                    &at,
                    "a directory that holds objects or their sidecar files starts with a dot",
                ));
            }
        }
    }
}

/// The kind and size limit of a source list by its path in a library (5.2).
pub(crate) fn list_kind(path: &str) -> (Kind, usize) {
    let leaf = path.rsplit('/').next().unwrap_or("");
    if path == source::LIBRARY_LIST || path.starts_with(&format!("{}/", source::LIBRARY_VOLUMES)) {
        (Kind::Library, source::MAX_VOLUME)
    } else if leaf.strip_suffix(source::SUFFIX).is_some_and(name::is_object_name) {
        (Kind::Sidecar, source::MAX_SIDECAR_LIST)
    } else {
        (Kind::Other, source::MAX_VOLUME)
    }
}

/// Item 6: every source list outside objects. Returns the objects the library list and its volumes
/// mark `latest`, with the list that marks each.
fn source_lists(c: &mut Checker) -> BTreeMap<String, String> {
    let mut marked = BTreeMap::new();
    let lists: Vec<Listed> = c
        .listing
        .iter()
        .filter(|e| {
            e.is_blob()
                && e.leaf().to_ascii_lowercase().ends_with(source::SUFFIX)
                && !c.paths.inside(&e.path)
                && !library::inside_sidecar_dir(&e.path)
        })
        .cloned()
        .collect();
    let mut includes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in &lists {
        // a library holds no workspace list: tools that look for one from where they run would
        // take it for the user's own, its hosts and its file lines with it (5.1, 6.4)
        if e.leaf().eq_ignore_ascii_case(source::WORKSPACE_LIST) {
            c.report.problems.push(err(
                "E_SOURCE_LIST",
                "6.4",
                &e.path,
                "a workspace list in a library: it is the list of a user's own machine, never part of a library",
            ));
            continue;
        }
        let (kind, limit) = list_kind(&e.path);
        let Some(bytes) = c.blob(e, limit as u64, "E_SOURCE_LIST", "5.1") else { continue };
        let r = source::read(&bytes, true, kind, limit, &e.path);
        c.report.problems.extend(r.problems);
        // no list but the library list and its volumes has a local source (5.3, 6.4 item 6); the
        // lists beside objects are told so by the reading itself
        if kind == Kind::Other {
            let local = r.lines.iter().any(|l| match l {
                Line::Object(o) => o.sources.iter().any(|s| matches!(s, source::Source::Local(_))),
                Line::Include(i) => i.sources.iter().any(|s| matches!(s, source::Source::Local(_))),
                Line::File(_) => false,
            });
            if local {
                c.report.problems.push(err(
                    "E_SOURCE_LIST",
                    "6.4",
                    &e.path,
                    "a local source: in a library only the library list and its volumes have them",
                ));
            }
        }
        for l in &r.lines {
            if let Line::Object(o) = l {
                if o.latest {
                    marked.entry(o.object.clone()).or_insert_with(|| e.path.clone());
                }
            }
            if let Line::Include(inc) = l {
                if inc.sources.is_empty() {
                    // relative to the root of the library (5.1); it must be in this commit
                    if c.get(&inc.include).is_none_or(|x| !x.is_blob()) {
                        c.report.problems.push(err(
                            "E_SOURCE_LIST",
                            "5.1",
                            &e.path,
                            format!("includes '{}', which is not a list in this commit", inc.include),
                        ));
                    }
                    includes.entry(e.path.clone()).or_default().push(inc.include.clone());
                }
            }
        }
    }
    // every volume is reached from the library list within the levels of includes (5.2)
    let mut reached = BTreeSet::new();
    let mut level = vec![source::LIBRARY_LIST.to_string()];
    for _ in 0..=source::MAX_INCLUDE_DEPTH {
        let mut next = Vec::new();
        for l in level {
            if reached.insert(l.clone()) {
                next.extend(includes.get(&l).cloned().unwrap_or_default());
            }
        }
        level = next;
    }
    for e in &lists {
        if e.path.starts_with(&format!("{}/", source::LIBRARY_VOLUMES)) && !reached.contains(&e.path) {
            c.report.problems.push(err(
                "E_SOURCE_LIST",
                "5.2",
                &e.path,
                format!(
                    "a volume that library.source.jsonl does not include within {} levels",
                    source::MAX_INCLUDE_DEPTH
                ),
            ));
        }
    }
    marked
}

/// Item 6, the `latest` marks (5.2): every marked object is in this library and not removed; of
/// two marked objects of one series, neither is in the `history` of the other. Two marked objects
/// that branched from one ancestor are allowed, and reported.
fn latest_marks(c: &mut Checker, files: &BTreeMap<String, Files>, marked: &BTreeMap<String, String>) {
    for (n, list) in marked {
        if !c.names.contains(n) {
            c.report.problems.push(err(
                "E_LATEST",
                "5.2",
                list,
                format!("{n} is marked latest but is not in this library (or only its removal record is)"),
            ));
        }
    }
    let here: Vec<(&String, &Files)> = marked.keys().filter_map(|n| files.get(n).map(|f| (n, f))).collect();
    for (i, (a, fa)) in here.iter().enumerate() {
        // one series by its history, whatever the prefixes: a generation may change it (3.4)
        for (b, fb) in &here[i + 1..] {
            let related = fa.ancestors().contains(b) || fb.ancestors().contains(a);
            // one series: linked by base, one in the history of the other, or both from one
            // ancestor (3.4)
            let linked = related || fa.ancestors().iter().any(|x| fb.ancestors().contains(x));
            if !linked {
                continue;
            }
            let list = &marked[*a];
            if related {
                let (older, newer) = if fb.ancestors().contains(a) { (a, b) } else { (b, a) };
                c.report.problems.push(err(
                    "E_LATEST",
                    "5.2",
                    list,
                    format!("{older} and {newer} are both marked latest, and {older} is in the history of {newer}"),
                ));
            } else {
                c.report.problems.push(Problem::warning(
                    "W_LATEST_BRANCHES",
                    "5.2",
                    list,
                    format!("{a} and {b} of one series are both marked latest: they branched from one ancestor"),
                ));
            }
        }
    }
}

/// Item 7: notes directories, and that no note was changed or removed.
fn notes(c: &mut Checker, base: Option<&[Listed]>) {
    // (object name, note file) -> (blob id, path)
    let mut seen: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    let dirs: Vec<Listed> = c
        .listing
        .iter()
        .filter(|e| e.is_tree() && matches!(library::sidecar_of(e.leaf()), Some((_, Some(Sidecar::Notes)))))
        .filter(|e| !c.paths.inside(&e.path) && !library::inside_sidecar_dir(&e.path))
        .cloned()
        .collect();
    for d in &dirs {
        let object = library::sidecar_of(d.leaf()).map(|(b, _)| b.to_string()).unwrap_or_default();
        let prefix = format!("{}/", d.path);
        let members: Vec<Listed> = c.listing.iter().filter(|e| e.path.starts_with(&prefix)).cloned().collect();
        for e in members {
            let rel = &e.path[prefix.len()..];
            let ok = !rel.contains('/')
                && e.is_regular_file()
                && rel.ends_with(".md")
                && tree::component_problem(rel, false).is_none();
            if !ok {
                c.report.problems.push(err(
                    "E_LIB_NOTES",
                    "4.1",
                    &e.path,
                    "this is not a regular .md file placed directly in the notes directory and named by 3.1, which is all a notes directory holds",
                ));
                continue;
            }
            match seen.get(&(object.clone(), rel.to_string())) {
                Some((id, other)) if *id != e.id => c.report.problems.push(err(
                    "E_LIB_NOTES",
                    "4.1",
                    &e.path,
                    format!("differs from the note of the same name at {other}"),
                )),
                Some(_) => {}
                None => {
                    seen.insert((object.clone(), rel.to_string()), (e.id.clone(), e.path.clone()));
                }
            }
        }
    }
    let Some(base) = base else { return };
    let base_objects = library::ObjectPaths::of(&library::objects(base));
    for e in base {
        if !e.is_blob() {
            continue;
        }
        let Some((dir, file)) = e.path.rsplit_once('/') else { continue };
        let leaf = dir.rsplit('/').next().unwrap_or("");
        let Some((object, Some(Sidecar::Notes))) = library::sidecar_of(leaf) else { continue };
        if !c.names.contains(object) || library::inside_sidecar_dir(dir) {
            continue; // the object was removed; its notes may go with it
        }
        // a directory of that name inside an object is a file of the object, no notes
        if base_objects.inside(&e.path) {
            continue;
        }
        match seen.get(&(object.to_string(), file.to_string())) {
            Some((id, _)) if *id == e.id => {}
            Some((_, path)) => c.report.problems.push(err(
                "E_LIB_NOTE_CHANGED",
                "4.1",
                path,
                format!("the note {} was changed; notes are only added", e.path),
            )),
            None => c.report.problems.push(err(
                "E_LIB_NOTE_CHANGED",
                "4.1",
                &e.path,
                "the note was removed, but its object is still here; notes are only added",
            )),
        }
    }
}

/// Item 8 on a commit: every removal record added or changed since the base is true (4.2).
fn removals(c: &mut Checker, base: Option<&[Listed]>, git: &dyn Git, repo: &Path, new_commit: &str) {
    let before: BTreeMap<&str, &str> = base.unwrap_or(&[]).iter().map(|e| (e.path.as_str(), e.id.as_str())).collect();
    let records: Vec<Listed> = c
        .listing
        .iter()
        .filter(
            |e| matches!(library::sidecar_of(e.leaf()), Some((b, Some(Sidecar::Removal))) if name::is_object_name(b)),
        )
        .filter(|e| !c.paths.inside(&e.path) && !library::inside_sidecar_dir(&e.path) && e.is_regular_file())
        .filter(|e| before.get(e.path.as_str()) != Some(&e.id.as_str()))
        .cloned()
        .collect();
    for e in records {
        let Some(bytes) = c.blob(&e, library::MAX_REMOVAL, "E_REMOVAL", "4.2") else { continue };
        let object = library::sidecar_of(e.leaf()).map(|(b, _)| b.to_string()).unwrap_or_default();
        for m in removal_problems(git, repo, &bytes, &object, new_commit) {
            c.report.problems.push(err("E_REMOVAL", "4.2", &e.path, m));
        }
    }
}

/// The format of a removal record (4.2).
pub(crate) const REMOVED_FORMAT: &str = "removed/2";

/// A removal record's fields, read by 4.2.
#[derive(Debug, Clone, Default)]
pub struct Removal {
    pub object: String,
    pub commit: String,
    pub path: String,
    pub license: Option<String>,
    pub base: Option<String>,
    pub history: Option<Vec<String>>,
    /// The git sources the record gives: other places of the object (4.2).
    pub sources: Vec<source::Source>,
}

/// Read a removal record by the form of 4.2 (not whether it is true).
pub fn read_removal(bytes: &[u8], object: &str) -> Result<Removal, Vec<String>> {
    let mut out = Vec::new();
    let v: serde_json::Value = match source::read_json(bytes) {
        Ok(v) => v,
        Err(e) => return Err(vec![format!("not JSON: {e}")]),
    };
    let Some(m) = v.as_object() else { return Err(vec!["a removal record is a JSON object".into()]) };
    for k in m.keys() {
        if !matches!(
            k.as_str(),
            "toa" | "object" | "commit" | "path" | "license" | "label" | "base" | "history" | "reason" | "sources"
        ) {
            out.push(format!("unknown field '{k}'"));
        }
    }
    if m.get("toa").and_then(|x| x.as_str()) != Some(REMOVED_FORMAT) {
        out.push(format!("toa is \"{REMOVED_FORMAT}\""));
    }
    let s = |k: &str| m.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let names = |k: &str, out: &mut Vec<String>| -> Option<Vec<String>> {
        let x = m.get(k)?;
        let list: Option<Vec<String>> = x.as_array().and_then(|a| {
            a.iter().map(|n| n.as_str().filter(|s| name::is_object_name(s)).map(str::to_string)).collect()
        });
        if list.as_ref().is_none_or(Vec::is_empty) {
            out.push(format!("{k} is a list of object names"));
        }
        list
    };
    let r = Removal {
        object: s("object").unwrap_or_default(),
        commit: s("commit").unwrap_or_default(),
        path: s("path").unwrap_or_default(),
        license: s("license"),
        base: match m.get("base") {
            None => None,
            Some(x) => match x.as_str().filter(|s| name::is_object_name(s)) {
                Some(b) => Some(b.to_string()),
                None => {
                    out.push("base is an object name".into());
                    None
                }
            },
        },
        history: names("history", &mut out),
        sources: m
            .get("sources")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .take(source::MAX_SOURCES)
                    .filter_map(|s| source::read_source(s, false).ok().flatten())
                    .filter(|s| matches!(s, source::Source::Git { .. }))
                    .collect()
            })
            .unwrap_or_default(),
    };
    if r.object != object {
        out.push("object is the name in the file name".into());
    }
    // an object has history.json exactly when it has a base (3.4): the record copies both or neither
    if m.get("base").is_some() != m.get("history").is_some() {
        out.push("base and history are written together: an object with a base has a history (3.4)".into());
    }
    // commit may be left out (4.2)
    if m.get("commit").is_some() && !source::is_commit(&r.commit) {
        out.push("commit is 40 lowercase hexadecimal digits".into());
    }
    if let Some(w) = source::names_path_problem(&r.path) {
        out.push(format!("path: {w}"));
    }
    if m.get("license").is_some_and(|x| !x.is_string()) {
        out.push("license is a string".into());
    }
    if m.get("label").is_some_and(|x| x.as_str().is_none_or(|t| t.chars().count() > source::MAX_TEXT)) {
        out.push(format!("label is a string of at most {} characters", source::MAX_TEXT));
    }
    // free text, of any length (4.2)
    if m.get("reason").is_some_and(|x| x.as_str().is_none()) {
        out.push("reason is a string".into());
    }
    if let Some(x) = m.get("sources") {
        match x.as_array() {
            Some(a) if a.len() <= source::MAX_SOURCES => {
                for src in a {
                    match source::read_source(src, false) {
                        Ok(Some(source::Source::Git { .. })) => {}
                        Ok(_) => out.push("sources are git sources only".into()),
                        Err(w) => out.push(format!("sources: {w}")),
                    }
                }
            }
            _ => out.push(format!("sources is a list of at most {} git sources", source::MAX_SOURCES)),
        }
    }
    if out.is_empty() {
        Ok(r)
    } else {
        Err(out)
    }
}

/// Whether a removal record is true (4.2): its commit is in the history of the new commit, at
/// its path is the object the name says, and what it copies is the object's.
fn removal_problems(git: &dyn Git, repo: &Path, bytes: &[u8], object: &str, new_commit: &str) -> Vec<String> {
    let r = match read_removal(bytes, object) {
        Ok(r) => r,
        Err(e) => return e,
    };
    let mut out = Vec::new();
    // without a commit it cannot be confirmed from git (4.2); the fifth draft's check compares
    // it with a checkout of the previous head instead (segment 3)
    if r.commit.is_empty() {
        return out;
    }
    // a repository fetched shallow does not hold the commits of the past: one it cannot see is
    // not confirmed, and not found false either (the index counts it unverified, 8.3)
    if repo.join("shallow").is_file() && git.resolve_commit(repo, &r.commit).ok().flatten().is_none() {
        return out;
    }
    match git.is_ancestor(repo, &r.commit, new_commit) {
        Ok(true) => {}
        Ok(false) if repo.join("shallow").is_file() => return out,
        Ok(false) => return vec![format!("commit {} is not in the history of the new commit", r.commit)],
        Err(e) => return vec![format!("commit {}: {e}", r.commit)],
    }
    let want = name::split(object).map(|(_, h)| h).unwrap_or("");
    match git.object_at(repo, &r.commit, &r.path) {
        Ok(Some(id)) if id == want => {}
        Ok(Some(id)) => return vec![format!("at {} in {} is {id}, not the object", r.path, r.commit)],
        Ok(None) => return vec![format!("nothing at {} in {}", r.path, r.commit)],
        Err(e) => return vec![e.to_string()],
    }
    let read = |file: &str, max: u64| -> Option<Vec<u8>> {
        let id = git.object_at(repo, &r.commit, &format!("{}/{file}", r.path)).ok()??;
        git.read_blob(repo, &id, max).ok()
    };
    let manifest = read(tree::MANIFEST, manifest::MAX_BYTES as u64).and_then(|b| manifest::parse(&b).ok());
    let Some(m) = manifest else { return vec!["the object's toa.yaml cannot be read".into()] };
    let license = m.get("license").and_then(Node::as_str).map(str::to_string);
    // must, when the object has one (4.2): left out is not as the object says either
    if r.license != license {
        out.push("license is not the object's".into());
    }
    if r.base != object::base(&m) {
        out.push("base is not the object's".into());
    }
    let hist = read(tree::HISTORY, manifest::MAX_BYTES as u64).and_then(|b| history::read(&b).ok()).map(|h| h.history);
    if r.history != hist {
        out.push("history is not the object's".into());
    }
    out
}

/// Item 4, the part across objects: when `base` is in the library, or only its removal record is,
/// the rest of `history` is its `history` (3.4).
fn lineage(c: &mut Checker, files: &BTreeMap<String, Files>) {
    let records: BTreeMap<String, Listed> = c
        .listing
        .iter()
        .filter_map(|e| match library::sidecar_of(e.leaf()) {
            Some((b, Some(Sidecar::Removal)))
                if e.is_regular_file() && !c.paths.inside(&e.path) && !library::inside_sidecar_dir(&e.path) =>
            {
                Some((b.to_string(), e.clone()))
            }
            _ => None,
        })
        .collect();
    for f in c.found.clone() {
        let Some(own) = files.get(&f.name) else { continue };
        let Some(lineage) = own.history.clone() else { continue };
        let h = &lineage.history;
        let parent = &h[0];
        let rest = &h[1..];
        let theirs: Option<Vec<String>> = if let Some(p) = files.get(parent) {
            Some(p.ancestors().to_vec())
        } else if let Some(rec) = records.get(parent) {
            (c.read)(rec, library::MAX_REMOVAL)
                .ok()
                .and_then(|b| read_removal(&b, parent).ok())
                .map(|r| r.history.unwrap_or_default())
        } else {
            None
        };
        if let Some(t) = theirs {
            if t != rest {
                c.report.problems.push(err(
                    "E_HISTORY",
                    "3.4",
                    format!("{}/{}", f.path, tree::HISTORY),
                    format!("after {parent} it does not list that object's history"),
                ));
            }
        }
    }
}

// ------------------------------------------------------------------ the check of a directory

/// A listing of a directory as git would list its commit (`ls-tree -r -t -l`): what a checkout
/// holds, `.git` left out wherever it is, a directory or a file (docs/toa-commands.md 2.3). Every
/// file is read to give its blob id; the tree id of every directory named as an object is
/// computed from its files (2.2), so that verifying an object from this listing is verifying it
/// from its files (7.4). A symbolic link is listed with the mode `120000` and never followed;
/// anything that is neither a file nor a directory with a mode of its own. Counted while read,
/// and stopped beyond `limits.max_entries`.
pub fn dir_listing(root: &Path, limits: &Limits) -> Result<Vec<Listed>, String> {
    dir_listing_with(root, limits, &Known::new())
}

/// Objects read before, by the path of their directory in the library: each file's path in the
/// object, size and blob id. Listing a directory takes them as they are, without reading the
/// files: an object's name fixes its files (docs/toa-commands.md 3.8, `toa index` run again).
pub type Known = BTreeMap<String, Vec<(String, u64, String)>>;

/// The entries of an object read before, as [`dir_listing`] would list them.
fn known_entries(path: &str, files: &[(String, u64, String)], out: &mut Vec<Listed>) {
    let mut dirs: BTreeSet<String> = BTreeSet::new();
    for (f, _, _) in files {
        let mut at = f.as_str();
        while let Some((d, _)) = at.rsplit_once('/') {
            dirs.insert(d.to_string());
            at = d;
        }
    }
    let mut entries: Vec<(Vec<String>, Listed)> = Vec::new();
    for d in dirs {
        let p = format!("{path}/{d}");
        let l =
            Listed { mode: "040000".into(), kind: "tree".into(), id: String::new(), size: None, path: p, utf8: true };
        entries.push((d.split('/').map(String::from).collect(), l));
    }
    for (f, size, id) in files {
        let l = Listed {
            mode: "100644".into(),
            kind: "blob".into(),
            id: id.clone(),
            size: Some(*size),
            path: format!("{path}/{f}"),
            utf8: true,
        };
        entries.push((f.split('/').map(String::from).collect(), l));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    out.extend(entries.into_iter().map(|(_, l)| l));
}

/// [`dir_listing`], the objects of `known` taken as read before.
pub(crate) fn dir_listing_with(root: &Path, limits: &Limits, known: &Known) -> Result<Vec<Listed>, String> {
    listing_hashed(root, limits, known, &mut None)
}

/// The SHA-256 blob ids of the files read for a listing, by path (2.2).
pub(crate) type Sha256Ids = BTreeMap<String, Vec<u8>>;

/// [`dir_listing_with`]; with `sha256`, the SHA-256 blob id of every file read is put there too,
/// from the same reading (code review E3).
fn listing_hashed(
    root: &Path,
    limits: &Limits,
    known: &Known,
    sha256: &mut Option<Sha256Ids>,
) -> Result<Vec<Listed>, String> {
    // one directory: its entries into `out`, the directories to read next into `todo`; by a list,
    // not by recursion, so that no depth runs the stack out (Gemini R8-37)
    fn walk(
        dir: &Path,
        rel: &str,
        out: &mut Vec<Listed>,
        todo: &mut Vec<(PathBuf, String)>,
        max: usize,
        known: &Known,
        sha256: &mut Option<Sha256Ids>,
    ) -> Result<(), String> {
        let mut entries: Vec<std::fs::DirEntry> =
            // an entry that cannot be read is said, never left out of the count (6.4)
            std::fs::read_dir(dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .collect::<Result<_, _>>()
                .map_err(|e| format!("{}: {e}", dir.display()))?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if out.len() >= max {
                return Err(format!("more than {max} entries"));
            }
            let raw = e.file_name();
            let utf8 = raw.to_str().is_some();
            let n = raw.to_string_lossy().to_string();
            if n == ".git" {
                continue;
            }
            let path = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            let meta = std::fs::symlink_metadata(e.path()).map_err(|x| format!("{path}: {x}"))?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                out.push(Listed {
                    mode: "120000".into(),
                    kind: "blob".into(),
                    id: String::new(),
                    size: Some(0),
                    path,
                    utf8,
                });
            } else if ft.is_dir() {
                out.push(Listed {
                    mode: "040000".into(),
                    kind: "tree".into(),
                    id: String::new(),
                    size: None,
                    path: path.clone(),
                    utf8,
                });
                match known.get(&path) {
                    Some(files) => known_entries(&path, files, out),
                    None => todo.push((e.path(), path)),
                }
            } else if ft.is_file() {
                // hashed as a stream, never held whole (6.4)
                let id = match sha256 {
                    Some(ids) => crate::fs::blob_ids_of(&e.path(), meta.len()).map(|(sha1, sha256)| {
                        ids.insert(path.clone(), sha256);
                        sha1
                    }),
                    None => crate::fs::blob_id_of(&e.path(), meta.len()),
                }
                .map(|i| toa_core::hash::hex(&i))
                .map_err(|x| format!("{path}: {x}"))?;
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt;
                    if meta.permissions().mode() & 0o111 != 0 {
                        "100755"
                    } else {
                        "100644"
                    }
                };
                #[cfg(not(unix))]
                let mode = "100644";
                out.push(Listed { mode: mode.into(), kind: "blob".into(), id, size: Some(meta.len()), path, utf8 });
            } else {
                out.push(Listed { mode: "?".into(), kind: "other".into(), id: String::new(), size: None, path, utf8 });
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    let mut todo: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = todo.pop() {
        walk(&dir, &rel, &mut out, &mut todo, limits.max_entries, known, sha256)?;
    }
    // in the order of a walk by names, level by level, as before: by the names of the levels
    out.sort_by(|a, b| a.path.split('/').cmp(b.path.split('/')));
    // the tree ids of the directories named as objects, from their files; each object's own entry
    // found by its path in a map made once, not by a search through the listing for each object
    // (codex-12)
    let at_path: std::collections::HashMap<&str, usize> =
        out.iter().enumerate().map(|(i, e)| (e.path.as_str(), i)).collect();
    let mut ids: Vec<(usize, String)> = Vec::new();
    for f in library::objects(&out) {
        let mut d = toa_core::hash::Dir::new();
        let mut ok = true;
        for &i in &f.members {
            let e = &out[i];
            if e.is_blob() && !e.id.is_empty() {
                let rel = &e.path[f.path.len() + 1..];
                ok &= toa_core::hash::from_hex(&e.id).is_some_and(|id| d.insert_file(rel, id).is_ok());
            }
        }
        if ok {
            if let (Ok(id), Some(&at)) = (d.id(toa_core::hash::Algorithm::Sha1), at_path.get(f.path.as_str())) {
                ids.push((at, toa_core::hash::hex(&id)));
            }
        }
    }
    drop(at_path);
    for (at, id) in ids {
        out[at].id = id;
    }
    Ok(out)
}

/// A reader of the files of a directory listed by [`dir_listing`].
fn dir_reader(root: &Path) -> Reader<'_> {
    Box::new(move |e: &Listed, max: u64| {
        // a plain file only: a link is never followed, the size looked at first
        crate::fs::read_plain(&root.join(&e.path), max).map_err(|x| x.to_string())
    })
}

/// The part of the library check on the directory (6.4; docs/toa-commands.md 3.7), on a checkout
/// at `root`, compared with a checkout of what was published at `base` for items 7 and 8. The
/// part on the repository is git's, and is said in `unchecked`.
pub fn check_dir(root: &Path, base: Option<&Path>, limits: &Limits) -> Result<Report, String> {
    check_dir_with(root, base, limits, &Known::new())
}

/// [`check_dir`], the objects of `known` taken as read before ([`dir_listing_with`]).
pub(crate) fn check_dir_with(
    root: &Path,
    base: Option<&Path>,
    limits: &Limits,
    known: &Known,
) -> Result<Report, String> {
    check_dir_listed(root, base, limits, known).map(|(r, _)| r)
}

/// As [`check_dir_with`], and the listing it read, so that the directory is walked once (the
/// index; Gemini R7-97).
pub(crate) fn check_dir_listed(
    root: &Path,
    base: Option<&Path>,
    limits: &Limits,
    known: &Known,
) -> Result<(Report, Vec<Listed>), String> {
    let listing = dir_listing_with(root, limits, known)?;
    let base_listing = match base {
        Some(b) => Some(dir_listing(b, limits).map_err(|e| format!("the base {}: {e}", b.display()))?),
        None => None,
    };
    Ok(check_listed(root, listing, base.zip(base_listing.as_deref())))
}

/// [`check_dir`] with no base, and the listing it read with the SHA-256 blob id of every file,
/// from the one reading that checks the SHA-1 (the index; code review E3).
pub(crate) fn check_dir_hashed(root: &Path, limits: &Limits) -> Result<(Report, Vec<Listed>, Sha256Ids), String> {
    let mut ids = Some(Sha256Ids::new());
    let listing = listing_hashed(root, limits, &Known::new(), &mut ids)?;
    let (r, l) = check_listed(root, listing, None);
    Ok((r, l, ids.unwrap_or_default()))
}

/// [`check_dir`] of the listings read already ([`dir_listing`]) of `root`, and of the base, so
/// that a command that needs them too reads each directory once (gemini-16). The report, and the
/// listing of `root`.
pub fn check_listed(root: &Path, listing: Vec<Listed>, base: Option<(&Path, &[Listed])>) -> (Report, Vec<Listed>) {
    let found = library::objects(&listing);
    let names: BTreeSet<String> = found.iter().map(|f| f.name.clone()).collect();
    let by_path = listing.iter().enumerate().map(|(i, e)| (e.path.clone(), i)).collect();
    let paths = library::ObjectPaths::of(&found);
    let mut c = Checker { read: dir_reader(root), listing, by_path, found, paths, names, report: Report::default() };
    c.report.unchecked.push((
        "that the new commit is a descendant of the base, that the repository is SHA-1, and the tree hash git \
         stores for every object directory (6.4)"
            .into(),
        "the part on the repository is git's: toa check reads a checkout, not commits".into(),
    ));
    if cfg!(windows) {
        c.report.unchecked.push((
            "file modes and symbolic links (6.4 item 1)".into(),
            "a checkout on Windows does not show them: the CI of a library runs on Linux, or reads git's listing"
                .into(),
        ));
    }
    whole_library(&mut c);
    empty_dirs(&mut c);
    library_yaml(&mut c);
    let files = objects(&mut c);
    outside_objects(&mut c);
    let marked = source_lists(&mut c);
    match base {
        Some((b, bl)) => {
            notes(&mut c, Some(bl));
            removals_dir(&mut c, bl, &dir_reader(b));
            removals_agree(&mut c);
            // objects that disappeared without a removal record: listed (6.4 item 8)
            let had: BTreeSet<String> = library::objects(bl).into_iter().map(|f| f.name).collect();
            // the removal records as the library check reads them: not inside an object or a
            // sidecar directory, regular files
            let records: BTreeSet<String> = records_of(&c.listing, &c.found).into_iter().map(|(n, _)| n).collect();
            for n in had.difference(&c.names) {
                if !records.contains(n) {
                    c.report.problems.push(
                        Problem::info(
                            "I_OBJECT_GONE",
                            "6.4",
                            n.clone(),
                            "gone since the base, without a removal record",
                        )
                        .of(n.clone()),
                    );
                }
            }
        }
        None => {
            notes(&mut c, None);
            removals_form(&mut c);
            removals_agree(&mut c);
            c.report.unchecked.push((
                "that no note was changed or removed, and that the removal records added or changed are true (6.4 \
                 items 7, 8)"
                    .into(),
                "no --base: give a checkout of what was published".into(),
            ));
        }
    }
    lineage(&mut c, &files);
    latest_marks(&mut c, &files, &marked);
    // item 9: listed, for the deployment to decide
    // one hint for each object and each dependency, so that a rule that raises it catches a new
    // object that depends on what an older one already did (6.3)
    for (n, from) in c.report.outside.clone() {
        for at in &from {
            let mut p = Problem::info(
                "I_EXTERNAL_DEP",
                "6.4",
                at.clone(),
                format!("depends on {n}, which is not in this library"),
            );
            p.more.object = at
                .split('/')
                .find(|x| name::is_object_name(x.split(':').next().unwrap_or(x)))
                .map(|x| x.split(':').next().unwrap_or(x).to_string());
            c.report.problems.push(p);
        }
    }
    for f in &c.found {
        c.report.here.entry(f.name.clone()).or_default().push(f.path.clone());
    }
    c.report.objects = c.found.len();
    (c.report, c.listing)
}

/// Item 1: git keeps no empty directory, so one in a clean checkout is most likely a submodule.
fn empty_dirs(c: &mut Checker) {
    for (i, e) in c.listing.iter().enumerate() {
        if !e.is_tree() || c.paths.inside(&e.path) {
            continue;
        }
        let prefix = format!("{}/", e.path);
        let empty = c.listing.get(i + 1).is_none_or(|n| !n.path.starts_with(&prefix));
        if empty {
            c.report.problems.push(err(
                "E_LIB_EMPTY_DIR",
                "6.4",
                &e.path,
                "an empty directory, which git does not keep: most likely a submodule",
            ));
        }
    }
}

/// `library.yaml` at the root (6.1): written as 3.2.3 says, `toa: library/1`, `title` and
/// `description` strings.
fn library_yaml(c: &mut Checker) {
    let Some(e) = c.get(library::LIBRARY_YAML).cloned() else { return };
    if !e.is_regular_file() {
        c.report.problems.push(err("E_LIB_YAML", "6.1", &e.path, "is a regular file"));
        return;
    }
    let Some(b) = c.blob(&e, manifest::MAX_BYTES as u64, "E_LIB_YAML", "6.1") else { return };
    match manifest::parse_as(&b, library::LIBRARY_YAML) {
        Err(ps) => c.report.problems.extend(ps),
        Ok(root) => {
            if root.get("toa").and_then(Node::as_str) != Some("library/1") {
                c.report.problems.push(err("E_LIB_YAML", "6.1", &e.path, "toa is 'library/1'"));
            }
            for k in ["title", "description"] {
                if root.get(k).is_some_and(|v| v.as_str().is_none()) {
                    c.report.problems.push(err("E_LIB_YAML", "6.1", &e.path, format!("{k} is a string")));
                }
            }
        }
    }
}

/// The removal records of a listing: object name, entry.
fn records_of(listing: &[Listed], found: &[Found]) -> Vec<(String, Listed)> {
    let found = library::ObjectPaths::of(found);
    listing
        .iter()
        .filter_map(|e| match library::sidecar_of(e.leaf()) {
            Some((b, Some(Sidecar::Removal)))
                if name::is_object_name(b)
                    && e.is_regular_file()
                    && !found.inside(&e.path)
                    && !library::inside_sidecar_dir(&e.path) =>
            {
                Some((b.to_string(), e.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Item 8 without a base: every removal record keeps the form of 4.2.
fn removals_form(c: &mut Checker) {
    for (object, e) in records_of(&c.listing, &c.found) {
        let Some(bytes) = c.blob(&e, library::MAX_REMOVAL, "E_REMOVAL", "4.2") else { continue };
        if let Err(ms) = read_removal(&bytes, &object) {
            for m in ms {
                c.report.problems.push(err("E_REMOVAL", "4.2", &e.path, m).of(object.clone()));
            }
        }
    }
}

/// Item 8: several removal records of one object, such as of several copies, agree in `object`,
/// `license`, `base` and `history` (4.2). Records that cannot be read are reported elsewhere.
fn removals_agree(c: &mut Checker) {
    let mut first: BTreeMap<String, (String, Removal)> = BTreeMap::new();
    for (object, e) in records_of(&c.listing, &c.found) {
        let Some(bytes) = c.blob(&e, library::MAX_REMOVAL, "E_REMOVAL", "4.2") else { continue };
        let Ok(r) = read_removal(&bytes, &object) else { continue };
        match first.get(&object) {
            None => {
                first.insert(object, (e.path.clone(), r));
            }
            Some((at, f)) => {
                let mut differ = Vec::new();
                if f.license != r.license {
                    differ.push("license");
                }
                if f.base != r.base {
                    differ.push("base");
                }
                if f.history != r.history {
                    differ.push("history");
                }
                if !differ.is_empty() {
                    c.report.problems.push(
                        err(
                            "E_REMOVAL",
                            "4.2",
                            &e.path,
                            format!(
                                "differs from the removal record at {at} in {}: records of one object agree",
                                differ.join(", ")
                            ),
                        )
                        .of(object.clone()),
                    );
                }
            }
        }
    }
}

/// Item 8 against a checkout of the base (4.2; docs/toa-commands.md 3.7): every removal record
/// added or changed keeps 4.2, and is true: when the base holds the object, its `license`,
/// `base` and `history` are the object's; when it holds a record of that name, `object`,
/// `license`, `base` and `history` are that record's; when it holds neither, it cannot be
/// confirmed, `W_REMOVAL_UNVERIFIED`.
fn removals_dir(c: &mut Checker, base: &[Listed], read_base: &Reader) {
    let before: BTreeMap<&str, &str> = base.iter().map(|e| (e.path.as_str(), e.id.as_str())).collect();
    let base_found = library::objects(base);
    let base_records = records_of(base, &base_found);
    for (object, e) in records_of(&c.listing, &c.found) {
        if before.get(e.path.as_str()) == Some(&e.id.as_str()) {
            continue;
        }
        let Some(bytes) = c.blob(&e, library::MAX_REMOVAL, "E_REMOVAL", "4.2") else { continue };
        let r = match read_removal(&bytes, &object) {
            Ok(r) => r,
            Err(ms) => {
                for m in ms {
                    c.report.problems.push(err("E_REMOVAL", "4.2", &e.path, m).of(object.clone()));
                }
                continue;
            }
        };
        let mut wrong = Vec::new();
        if let Some(f) = base_found.iter().find(|f| f.name == object) {
            let file = |rel: &str| -> Option<Vec<u8>> {
                let want = format!("{}/{rel}", f.path);
                let x = base.iter().find(|x| x.path == want && x.is_blob())?;
                read_base(x, manifest::MAX_BYTES as u64).ok()
            };
            let m = file(tree::MANIFEST).and_then(|b| manifest::parse(&b).ok());
            let Some(m) = m else {
                c.report.problems.push(err("E_REMOVAL", "4.2", &e.path, "the object in the base cannot be read"));
                continue;
            };
            if r.license != m.get("license").and_then(Node::as_str).map(str::to_string) {
                wrong.push("license");
            }
            if r.base != object::base(&m) {
                wrong.push("base");
            }
            if r.history != file(tree::HISTORY).and_then(|b| history::read(&b).ok()).map(|h| h.history) {
                wrong.push("history");
            }
        } else if let Some((_, x)) = base_records.iter().find(|(n, _)| *n == object) {
            match read_base(x, library::MAX_REMOVAL).ok().and_then(|b| read_removal(&b, &object).ok()) {
                Some(old) => {
                    if r.object != old.object {
                        wrong.push("object");
                    }
                    if r.license != old.license {
                        wrong.push("license");
                    }
                    if r.base != old.base {
                        wrong.push("base");
                    }
                    if r.history != old.history {
                        wrong.push("history");
                    }
                }
                None => wrong.push("the record of the base, which cannot be read, so"),
            }
        } else {
            c.report.problems.push(
                Problem::warning(
                    "W_REMOVAL_UNVERIFIED",
                    "4.2",
                    &e.path,
                    "neither the object nor a removal record of it is in the base: this record cannot be confirmed, and \
                     its history counts only as declared",
                )
                .of(object.clone()),
            );
            continue;
        }
        if !wrong.is_empty() {
            c.report.problems.push(
                err("E_REMOVAL", "4.2", &e.path, format!("not true: {} not as in the base", wrong.join(", ")))
                    .of(object.clone()),
            );
        }
    }
}

/// The bytes of a file of a [`dir_listing`] of `root`, at most `max`.
pub fn read_in(root: &Path, e: &Listed, max: u64) -> Option<Vec<u8>> {
    crate::fs::read_plain(&root.join(&e.path), max).ok()
}

/// The names of the objects of a listing.
pub fn objects_of(listing: &[Listed]) -> BTreeSet<String> {
    library::objects(listing).into_iter().map(|f| f.name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4.2 with 3.4: a record copies base and history together, or neither.
    #[test]
    fn base_and_history_together() {
        let o = "ckt_0123456789abcdef0123456789abcdef01234567";
        let b = "ckt_1123456789abcdef0123456789abcdef01234567";
        let rec = |more: &str| format!("{{\"toa\": \"removed/2\", \"object\": \"{o}\", \"path\": \"x/{o}\"{more}}}\n");
        assert!(read_removal(rec("").as_bytes(), o).is_ok());
        let both = format!(", \"base\": \"{b}\", \"history\": [\"{b}\"]");
        assert!(read_removal(rec(&both).as_bytes(), o).is_ok());
        let alone = format!(", \"base\": \"{b}\"");
        let e = read_removal(rec(&alone).as_bytes(), o).unwrap_err();
        assert!(e.iter().any(|w| w.contains("together")), "{e:?}");
    }
}
