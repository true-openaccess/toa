//! Freezing (7.1): drafts copied into objects, the drafts left as they are.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::source::{self, Kind};
use toa_core::Problem;

use crate::git::Git;

use super::{
    git_passes, io, known_at, no_second_pass, plan_and_check, problem, select, setting, shown, source_list,
    suggested_labels, tool_places, Draft, Journal, Known, Outcome, Pass, Planned, SealOptions, Setting, Stop,
};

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
    let mut passes = Vec::new();
    let mut held = Vec::new();
    let mut r = Ok(());
    for p in &planned {
        let d = &drafts[&p.draft];
        let label = labels.get(&p.draft).cloned();
        r = freeze_one(&mut s, d, p, label, names_only, &mut journal, &mut out, &mut passes, &mut held);
        if r.is_ok() && crate::interrupted() {
            r = Err(Stop::Io { message: "interrupted".into(), restored: true });
        }
        if r.is_err() {
            break;
        }
    }
    if r.is_ok() {
        r = git_passes(git, s.root.as_deref(), &passes);
    }
    // a stop asked for while git checked the objects undoes them too, as one asked for before
    // (codex-r3): nothing is kept once the user asked to stop
    if r.is_ok() && crate::interrupted() {
        r = Err(Stop::Io { message: "interrupted".into(), restored: true });
    }
    let r = match r {
        Ok(()) => Ok(()),
        Err(Stop::Problems(ps)) => {
            let failed = journal.undo();
            if failed.is_empty() {
                Err(Stop::Problems(ps))
            } else {
                Err(Stop::Io { message: failed.join("; "), restored: false })
            }
        }
        Err(Stop::Io { message, .. }) => Err(journal.fail(message)),
        Err(Stop::Git(m) | Stop::Incomplete(m)) => Err(journal.fail(m)),
    };
    // the names taken are given up once the journal has kept or undone what it holds, on every
    // way out (codex-r9, gemini-r2)
    for parent in &held {
        crate::tmp::done(parent);
    }
    r?;
    for f in journal.finish() {
        out.notices.push(f);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn freeze_one<'a>(
    s: &mut Setting,
    d: &'a Draft,
    planned: &'a Planned,
    suggested: Option<String>,
    names_only: bool,
    journal: &mut Journal,
    out: &mut Frozen,
    passes: &mut Vec<Pass<'a>>,
    held: &mut Vec<PathBuf>,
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
        passes.push(Pass { path: target.clone(), prepared: p, exe: &d.contents.executable, dry: true, still: None });
    }
    if !journal.dry {
        // a copy (never a link) of the bytes checked, written in a temporary directory beside the
        // draft and renamed into place; then 3.4, on the path of the object
        let parent = d.path.parent().unwrap_or(Path::new("."));
        // the name is held from here: on a failure, here or later, until the journal has undone
        // what it holds (Gemini R8-38), so that no other run takes it for a leftover in between;
        // given up by the caller on every way out (codex-r9)
        let tmp = crate::tmp::name_in(parent).map_err(io)?;
        held.push(parent.to_path_buf());
        for (f, b) in &p.files {
            journal.write(&tmp.join(f), b).map_err(io)?;
        }
        journal.rename(&tmp, &target).map_err(io)?;
        // 3.4 once all are in place
        passes.push(Pass { path: target.clone(), prepared: p, exe: &d.contents.executable, dry: false, still: None });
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
