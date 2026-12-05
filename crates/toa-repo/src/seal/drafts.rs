//! Drafts read and prepared for sealing: their files, what they name, and the order they need each
//! other in.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::draft::{self, Named};
use toa_core::history::History;
use toa_core::manifest::{self, Node};
use toa_core::name;
use toa_core::object;
use toa_core::{history, tree, Problem};

use crate::fs::{read_dir, DirContents};
use crate::git::{Git, GitError};
use crate::tools::{Definition, Tools};

use super::{differences, leaf, problem, shown, spelled_as_git, still_as_checked, Machine, Scan, Stop};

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
    /// With `dry_run` in [`freeze`](fn@super::freeze): only the names sealing would give now
    /// (7.6), by steps 3.1 and 3.2 and the hash, without the checks of step 3.3: what assembling a
    /// draft for debugging needs.
    pub names_only: bool,
    /// The type tools, and the field definitions of types other than the standard ones
    /// (docs/toa-commands.md 5.2). Without them, only the built-in field definitions are used, and
    /// no type tool is called.
    pub tools: Option<std::rc::Rc<Tools>>,
}

impl SealOptions {
    pub(super) fn tools(&self) -> std::rc::Rc<Tools> {
        self.tools.clone().unwrap_or_else(|| std::rc::Rc::new(Tools::in_dirs(Vec::new())))
    }
}

/// A draft as read.
pub(super) struct Draft {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) prefix: String,
    pub(super) contents: DirContents,
    pub(super) manifest_bytes: Vec<u8>,
    pub(super) type_bytes: Option<Vec<u8>>,
    /// The places of the manifest that sealing replaces: all, or only `base` for a type whose manifest
    /// must name objects already (`toaSealedManifest`).
    pub(super) named_sealing: Vec<Named>,
    /// The places of the type file sealing replaces (marked `object`).
    pub(super) named_type: Vec<Named>,
    /// The places of the type file that must name objects already (marked `sealed`): never
    /// replaced (chapter 9).
    sealed_type: Vec<Named>,
    /// The drafts it names that are sealed with it, first.
    pub(super) deps: Vec<String>,
    /// Every name at the places sealing replaces, objects and drafts.
    pub(super) deps_all: Vec<String>,
    /// The field definition of its type, or why there is none (chapter 9).
    def: Result<Definition, String>,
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
pub(super) struct Prepared {
    pub(super) files: Vec<(String, Vec<u8>)>,
    pub(super) manifest_bytes: Vec<u8>,
    pub(super) type_bytes: Option<Vec<u8>>,
    pub(super) history_bytes: Option<Vec<u8>>,
    pub(super) manifest: Node,
    pub(super) history: Option<History>,
    pub(super) hash: String,
    /// Warnings, and errors let pass with `-f`.
    pub(super) notes: Vec<Problem>,
    pub(super) unchecked: Vec<(String, String)>,
}

/// The checks a field definition makes, without knowing the type (docs/toa-commands.md 5.1,
/// chapter 9): the type file against the definition, the marks, and no draft name outside the
/// places. All hard rules: `-f` does not let them pass.
fn by_marks(d: &Draft, manifest: &Node, type_node: &Node, tf: &str, at: &str, ps: &mut Vec<Problem>) {
    toa_types::definitions::check_type_file(&d.prefix, d.def.as_deref().ok(), manifest, type_node, tf, at, false, ps);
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
    let def = tools.schema(prefix);
    toa_types::definitions::problems(prefix, def.as_deref().ok(), manifest, type_node, at, reading)
}

/// Steps 3.1 to 3.3 of 7.1 on a draft, in memory: names from `map` in place of draft names at the
/// places that name objects, `history.json` written, the checks the core makes. The checks of the
/// type tools are made on the whole batch afterwards (`plan::type_checks`). `Err` with the
/// problems.
pub(super) fn prepare(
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
    pub(super) fn back(manifest: Node) -> Self {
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
pub(super) type Unchecked = Vec<(String, String)>;

/// Drafts that cannot be read, by name: where, and why.
pub(super) type Unread = BTreeMap<String, (PathBuf, Vec<Problem>)>;

pub(super) fn read_drafts(found: &Scan, tools: &Tools) -> (BTreeMap<String, Draft>, Unread, Vec<Problem>) {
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
pub(super) fn closure(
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

pub(super) fn topological(
    drafts: &BTreeMap<String, Draft>,
    set: &BTreeSet<String>,
) -> Result<Vec<String>, Vec<String>> {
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
pub(super) struct Setting {
    pub(super) root: Option<PathBuf>,
    pub(super) base: PathBuf,
    pub(super) machine: Machine,
}

pub(super) fn setting(
    git: &dyn Git,
    dir: &Path,
    lookup: &[PathBuf],
    lists: &[PathBuf],
) -> Result<(Setting, PathBuf), Stop> {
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

/// Step 3.4 of one new object, done for all the new objects of a sealing at once once they are in
/// place (gemini-11): the second computation, by git with the settings of the repository, of the
/// directory `path`, on the path the object has, so that the ignore rules and attributes of that
/// path are the ones used.
pub(super) struct Pass<'a> {
    /// Where the object is, or would be (`dry`).
    pub(super) path: PathBuf,
    pub(super) prepared: &'a Prepared,
    /// The files of it that are executable.
    pub(super) exe: &'a [String],
    /// Nothing is written: git's tree of the files as they would be at `path`.
    pub(super) dry: bool,
    /// The draft it was, to be checked first: its content is still what was hashed and checked
    /// (sealing in place).
    pub(super) still: Option<&'a Path>,
}

/// Step 3.4 of every pass, in order: the first failure is the one that doing them one by one
/// would have found, and is what is said. Git computes all the trees in one batch.
pub(super) fn git_passes(git: &dyn Git, root: Option<&Path>, passes: &[Pass]) -> Result<(), Stop> {
    // before git: each object still as it was checked
    let stills: Vec<Result<(), Stop>> =
        passes.iter().map(|p| p.still.map_or(Ok(()), |d| still_as_checked(&p.path, d))).collect();
    let Some(root) = root else {
        return stills.into_iter().collect();
    };
    let rels: Vec<Result<String, Stop>> = passes.iter().map(|p| rel_in(root, &p.path)).collect();
    // git is asked for those before the first that fails without it
    let cut = stills.iter().zip(&rels).position(|(a, b)| a.is_err() || b.is_err()).unwrap_or(passes.len());
    let ok: Vec<String> = rels[..cut].iter().map(|r| r.as_ref().cloned().unwrap_or_default()).collect();
    let (dry, real): (Vec<usize>, Vec<usize>) = (0..cut).partition(|&i| passes[i].dry);
    let mut trees: Vec<Option<Result<crate::git::DirTree, GitError>>> = (0..cut).map(|_| None).collect();
    if !real.is_empty() {
        let rs: Vec<String> = real.iter().map(|&i| ok[i].clone()).collect();
        for (i, t) in real.iter().zip(git.trees_of_dirs(root, &rs)) {
            trees[*i] = Some(t);
        }
    }
    if !dry.is_empty() {
        let ds: Vec<crate::git::FilesAt> = dry
            .iter()
            .map(|&i| {
                let p = &passes[i];
                // the bytes borrowed, never copied again for git (codex-r6)
                let files =
                    p.prepared.files.iter().map(|(f, b)| (f.as_str(), b.as_slice(), p.exe.contains(f))).collect();
                (ok[i].clone(), files)
            })
            .collect();
        for (i, t) in dry.iter().zip(git.trees_of_files(root, &ds)) {
            trees[*i] = Some(t);
        }
    }
    let mut stills = stills.into_iter();
    let mut rels = rels.into_iter();
    for (i, p) in passes.iter().enumerate() {
        stills.next().expect("one a pass")?;
        rels.next().expect("one a pass")?;
        let t = trees[i].take().expect("asked of git");
        git_check(t, &p.path, &p.prepared.hash, &p.prepared.files)?;
    }
    Ok(())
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
