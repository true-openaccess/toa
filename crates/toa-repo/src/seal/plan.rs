//! Planning: what each draft becomes, and the checks done before anything is written.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::name;
use toa_core::Problem;

use crate::tools::Tools;

use super::{
    closure, io, original, prepare, problem, read_drafts, shown, topological, Draft, Known, Prepared, Scan,
    SealOptions, Setting, Stop, Unchecked, Unread,
};

/// What becomes of a draft.
pub(super) enum Outcome {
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
pub(super) struct Planned {
    pub(super) draft: String,
    pub(super) object: String,
    pub(super) prepared: Prepared,
    pub(super) outcome: Outcome,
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
pub(super) fn suggested_labels(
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
pub(super) fn tool_places(s: &Setting, dir: &Path, opts: &SealOptions) -> Vec<PathBuf> {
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
pub(super) fn plan_and_check(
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
pub(super) fn select(dir: &Path, opts: &SealOptions, check_objects: bool) -> Result<Selected, Stop> {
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
                        v.problems.iter()
                            .find(|p| p.code == "E_NAME_MISMATCH")
                            .or_else(|| v.problems.first())
                            .map(|p| p.to_string())
                            .unwrap_or_default()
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
pub(crate) fn scan_direct(dir: &Path) -> std::io::Result<Scan> {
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
