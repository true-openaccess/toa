//! Sealing, freezing and copying out a draft (7.1).
//!
//! Sealing makes drafts objects; freezing copies drafts into objects and leaves the drafts as
//! they are; copying out makes a draft from an object, which stays as it is. Each completes or
//! changes nothing: every file written and every name changed is recorded in a journal, and undone
//! in reverse order when a later step fails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::draft::{self, Named};
use toa_core::manifest::{self, Node};
use toa_core::name;
use toa_core::object;
use toa_core::source::{self, Kind};
use toa_core::{library as lib, tree, Problem};

use crate::git::Git;

mod drafts;
mod freeze;
mod journal;
mod machine;
mod plan;

use drafts::{
    closure, git_passes, prepare, read_drafts, setting, topological, Draft, Pass, Prepared, Setting, Unchecked, Unread,
};
pub use drafts::{definition_problems, SealOptions, Sealed};
pub use freeze::{freeze, Frozen};
pub(crate) use journal::Journal;
pub(crate) use machine::{cached_line, known_at, needed, Known, Machine};
use machine::{source_list, spelled_as_git};
use plan::{plan_and_check, select, suggested_labels, tool_places, Outcome, Planned};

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
    let mut passes = Vec::new();
    for p in &j.planned {
        let d = &j.drafts[&p.draft];
        seal_one(&mut j.s, d, p, j.labels.get(&p.draft).cloned(), journal, &mut j.out, &mut passes)?;
        map.insert(p.draft.clone(), p.object.clone());
        if crate::interrupted() {
            return Err(Stop::Io { message: "interrupted".into(), restored: true });
        }
    }
    git_passes(git, j.s.root.as_deref(), &passes)?;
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
    let problems = |p: &Problem| (p.code.clone(), p.path.clone(), p.message.clone());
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

#[allow(clippy::too_many_arguments)]
fn seal_one<'a>(
    s: &mut Setting,
    d: &'a Draft,
    planned: &'a Planned,
    suggested: Option<String>,
    journal: &mut Journal,
    out: &mut Sealed,
    passes: &mut Vec<Pass<'a>>,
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
    // path of the object (with -n, of the files as they would be there): both once all are in
    // place
    passes.push(Pass {
        path: new_path.clone(),
        prepared: p,
        exe: &d.contents.executable,
        dry: journal.dry,
        still: (!journal.dry).then_some(d.path.as_path()),
    });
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
