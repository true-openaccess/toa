//! The subcommands of the type tools beyond `check`, `label`, `schema` and `template`
//! (docs/toa-commands.md 4.2 to 4.4): `toa-tpl tests` and `assemble`, `toa-ckt assemble`,
//! `toa-evd new`, `assemble` and `compare`. None of them runs a simulator or an analysis script
//! (4.5); assembling writes a run directory and its handoff file `toa-run.json` (4.3).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Map, Value};
use toa_core::manifest::{self, Key, Node};
use toa_core::{name, tree, Problem};
use toa_repo::assemble::{self, Assembled, Found, Hashes, Input, LocalFiles, Objects, Owner};
use toa_repo::find::Finder;
use toa_repo::run;
use toa_repo::rundir::{self, Prepared};

use crate::args::{flag, value, Opt, Parsed};
use crate::global::{self, Global};
use crate::out::{slashed, usage_error, Out};

/// The options of a subcommand of `toa-<prefix>` handled here.
pub(crate) fn options(prefix: &str, sub: &str) -> Option<&'static [Opt]> {
    const ASSEMBLE_TPL: &[Opt] = &[
        value(Some('t'), "test"),
        flag(Some('k'), "keep"),
        flag(Some('f'), "force"),
        flag(None, "no-plan"),
        value(Some('o'), "out"),
        flag(Some('n'), "dry-run"),
        value(None, "sample"),
        value(None, "mode"),
        flag(None, "lang-switch"),
    ];
    const ASSEMBLE_EVD: &[Opt] = &[
        value(Some('o'), "out"),
        flag(Some('n'), "dry-run"),
        value(None, "sample"),
        value(None, "mode"),
        flag(None, "lang-switch"),
    ];
    const ASSEMBLE_CKT: &[Opt] =
        &[value(Some('o'), "out"), flag(Some('n'), "dry-run"), flag(None, "relative"), value(None, "format")];
    const NEW: &[Opt] = &[value(Some('o'), "out")];
    Some(match (prefix, sub) {
        ("tpl", "tests") => &[],
        ("tpl", "assemble") => ASSEMBLE_TPL,
        ("ckt", "assemble") => ASSEMBLE_CKT,
        ("evd", "new") => NEW,
        ("evd", "assemble") => ASSEMBLE_EVD,
        ("evd", "compare") => &[],
        _ => return None,
    })
}

/// The usage lines of the subcommands of `toa-<prefix>` handled here.
pub(crate) fn usage_lines(prefix: &str) -> &'static str {
    match prefix {
        "tpl" => {
            "  toa-tpl tests PLAN        the tests the plan expands to, and the input of each, every value with the\n\
             \x20                          config it comes from\n\
             \x20 toa-tpl assemble PLAN [-t TEST]... [-k [-f] [--no-plan]] [-o DIR] [-n] [--sample K]\n\
             \x20                 [--mode each|batch] [--lang-switch]\n\
             \x20                          a run directory for each test (7.6, Annex D) and its toa-run.json; -k freezes\n\
             \x20                          the drafts first, so that the run may make an evidence record\n"
        }
        "ckt" => {
            "  toa-ckt assemble CKT [-o DIR] [-n] [--relative [--format spice|spectre|cdl]]\n\
             \x20                          the whole tree of the circuit as one set of netlists, renamed as 7.6 says,\n\
             \x20                          and its toa-run.json (kind circuit). --relative copies the netlists with portable includes\n"
        }
        "evd" => {
            "  toa-evd new RUNDIR [-o DIR]   the draft of the record of an official run, from its toa-run.json\n\
             \x20 toa-evd assemble RECORD [-o DIR] [-n] [--sample K] [--mode each|batch] [--lang-switch]\n\
             \x20                          the input of a record written out again, to run it again\n\
             \x20 toa-evd compare A B       two records compared as 16.4 says\n\
             \x20 toa-evd check --fix DRAFT...   the statistics of a Monte Carlo record computed from its\n\
             \x20                       samples.csv (16.3) and written into evd.yaml, nothing else changed; then checked\n"
        }
        _ => "",
    }
}

pub(crate) fn run(out: &mut Out, prefix: &str, sub: &str, p: &Parsed, g: &Global) -> Option<ExitCode> {
    let me = format!("toa-{prefix}");
    let r = match (prefix, sub) {
        ("tpl", "tests") => tests(out, p, g),
        ("tpl", "assemble") => tpl_assemble(out, p, g),
        ("ckt", "assemble") => ckt_assemble(out, p, g),
        ("evd", "new") => evd_new(out, p, g),
        ("evd", "assemble") => evd_assemble(out, p, g),
        _ => evd_compare(out, p, g),
    };
    match r {
        Ok(()) => None,
        Err(Fail::Usage(m)) => Some(usage_error(&me, &m)),
        Err(Fail::Incomplete(m)) => {
            out.incomplete(m);
            None
        }
        Err(Fail::Problems(ps)) => {
            out.problems(&ps);
            None
        }
    }
}

/// How a subcommand stops.
enum Fail {
    Usage(String),
    /// It cannot be done: a missing object, a directory it may not write.
    Incomplete(String),
    /// Problems found: nothing was written.
    Problems(Vec<Problem>),
}

fn incomplete(m: impl Into<String>) -> Fail {
    Fail::Incomplete(m.into())
}

// ------------------------------------------------------------------ finding

/// Objects found as 2.4 says (verified first), and drafts by the names sealing them now would
/// give (7.6), or by the objects frozen from them.
struct Objs {
    finder: RefCell<Finder>,
    /// Draft name -> its directory and its would-be name.
    drafts: BTreeMap<String, (PathBuf, String)>,
    /// Draft name -> the object frozen from it.
    frozen: BTreeMap<String, String>,
    found: BTreeMap<String, Found>,
    /// The files there and not read, each with why, to be said (code review E8).
    refused: Refused,
}

impl Objs {
    fn dir(&self, n: &str) -> Option<PathBuf> {
        self.finder.borrow_mut().find(n)
    }
}

/// The files of named objects or drafts that are there and are not read, each with why: kept
/// apart from those not there, which a lookup also answers with nothing (code review E8, codex-6).
#[derive(Default)]
struct Refused(RefCell<Vec<(String, String)>>);

impl Refused {
    /// The file `rel` of `n` in `dir`, never through a link: `None` when it is not there; when it
    /// is there and is not read, `None` too, and why is kept.
    fn read(&self, n: &str, dir: Option<PathBuf>, rel: &str, max: u64) -> Option<Vec<u8>> {
        match toa_repo::fs::read_member(&dir?, rel, max) {
            Ok(b) => b,
            Err(e) => {
                self.0.borrow_mut().push((format!("{n}/{rel}"), slashed(&e.to_string())));
                None
            }
        }
    }

    /// Said as what was not checked: what needs each file not read (as `toa-<prefix> check`).
    fn say(&self, out: &mut Out, of: &str) {
        for (f, why) in std::mem::take(&mut *self.0.borrow_mut()) {
            out.unchecked(format!("{of}: what needs {f}"), why);
        }
    }
}

impl Objects for Objs {
    fn find(&mut self, n: &str) -> Result<Found, String> {
        if let Some(f) = self.found.get(n) {
            return Ok(f.clone());
        }
        let f = if let Some(o) = self.frozen.get(n).cloned() {
            let d = self.dir(&o).ok_or_else(|| format!("the object {o} frozen from {n} is not found"))?;
            let mut f = assemble::read_found(&o, &o, &d)?;
            f.name = n.to_string();
            f
        } else if let Some((d, would)) = self.drafts.get(n) {
            assemble::read_found(n, would, d)?
        } else if name::is_draft_name(n) {
            return Err(format!("the draft {n} is not here (it is looked for beside the draft that names it)"));
        } else {
            let d = self.dir(n).ok_or_else(|| not_here(&mut self.finder.borrow_mut(), n))?;
            assemble::read_found(n, n, &d)?
        };
        self.found.insert(n.to_string(), f.clone());
        Ok(f)
    }
}

impl toa_types::Lookup for Objs {
    // never through a link; a file not read is kept to be said (code review E8)
    fn manifest(&self, n: &str) -> Option<Node> {
        let b = self.refused.read(n, self.dir(n), tree::MANIFEST, manifest::MAX_BYTES as u64)?;
        manifest::parse(&b).ok()
    }
    fn type_file(&self, n: &str) -> Option<Node> {
        let tf = tree::type_file(name::prefix_of(n)?);
        let b = self.refused.read(n, self.dir(n), &tf, manifest::MAX_BYTES as u64)?;
        manifest::parse_as(&b, &tf).ok()
    }
    fn file(&self, n: &str, path: &str) -> Option<Vec<u8>> {
        self.refused.read(n, self.dir(n), path, u64::MAX)
    }
}

/// Why an object is not found (2.4): here but not verifying, said with why; else not here.
fn not_here(finder: &mut Finder, n: &str) -> String {
    let r = finder.rejected(n);
    if r.is_empty() {
        format!("{n} is not on this machine: fetch it first (toa fetch {n})")
    } else {
        format!("{n} was found, but does not verify: {}", r.join("; "))
    }
}

/// What is given: an object or a draft as a directory, or an object by name. Its directory, and
/// the directory the drafts it names are in.
struct Given {
    name: String,
    dir: PathBuf,
    beside: PathBuf,
}

fn given(what: &str, prefix: &str, g: &Global) -> Result<(Given, Objs), Fail> {
    let p = Path::new(what);
    let (n, dir) = if p.is_dir() {
        let leaf = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if !(name::is_object_name(&leaf) || name::is_draft_name(&leaf)) {
            return Err(Fail::Usage(format!("{what}: the directory is named neither as an object nor as a draft")));
        }
        (leaf, p.to_path_buf())
    } else if name::is_object_name(what) {
        (what.to_string(), PathBuf::new())
    } else {
        return Err(Fail::Usage(format!("{what} is neither an object name nor a directory of an object or draft")));
    };
    if name::prefix_of(&n) != Some(prefix) {
        return Err(Fail::Usage(format!("{what} is not of the type {prefix}")));
    }
    let direct: Vec<PathBuf> = if p.is_dir() { vec![toa_repo::find::parent_of(p)] } else { Vec::new() };
    let finder = g.finder(direct).map_err(Fail::Usage)?;
    let objs = Objs {
        finder: RefCell::new(finder),
        drafts: BTreeMap::new(),
        frozen: BTreeMap::new(),
        found: BTreeMap::new(),
        refused: Refused::default(),
    };
    let dir = if dir.as_os_str().is_empty() {
        objs.dir(&n).ok_or_else(|| incomplete(not_here(&mut objs.finder.borrow_mut(), &n)))?
    } else {
        if name::is_object_name(&n) {
            let v = toa_repo::fs::verify_dir(&dir).map_err(|e| incomplete(format!("{what}: {e}")))?;
            if toa_core::problem::has_errors(&v.problems) {
                return Err(Fail::Problems(v.problems));
            }
        }
        dir
    };
    let beside = toa_repo::find::parent_of(&dir);
    Ok((Given { name: n, dir, beside }, objs))
}

/// The file lines of the workspace, matching file dependencies to this machine (7.6).
fn local_files(out: &mut Out, g: &Global) -> Option<LocalFiles> {
    let w = g.workspace().unwrap_or_default();
    let mut lf: Option<LocalFiles> = None;
    for l in crate::sources::read_lists(out, &w) {
        let more = LocalFiles::of_workspace(&l);
        match &mut lf {
            None => lf = Some(more),
            Some(x) => x.entries.extend(more.entries),
        }
    }
    lf
}

fn seal_options(
    g: &Global,
    select: Vec<String>,
    dry_run: bool,
    names_only: bool,
    force: bool,
) -> toa_repo::seal::SealOptions {
    let w = g.workspace().unwrap_or_default();
    toa_repo::seal::SealOptions {
        dry_run,
        names_only,
        lookup: w.deep(),
        lists: w.lists.clone(),
        select,
        force,
        tools: Some(g.tools()),
    }
}

fn stop_of(out: &mut Out, s: toa_repo::seal::Stop, what: &str) -> Fail {
    match s {
        toa_repo::seal::Stop::Problems(ps) => {
            out.note(format!("{what}: nothing was assembled"));
            Fail::Problems(ps)
        }
        e => incomplete(format!("{what}: {e}")),
    }
}

/// The names sealing the drafts now would give, for the draft `n` beside the others (7.6).
fn would_be(out: &mut Out, g: &Global, beside: &Path, n: &str) -> Result<BTreeMap<String, (PathBuf, String)>, Fail> {
    let git = g.sealing_git();
    let f = toa_repo::seal::freeze(git.as_ref(), beside, &seal_options(g, vec![n.to_string()], true, true, false))
        .map_err(|s| stop_of(out, s, "the names sealing the drafts now would give cannot be computed (7.6)"))?;
    Ok(f.objects
        .into_iter()
        .map(|(d, o, p, back)| (d.clone(), (if back { p } else { p.with_file_name(&d) }, o)))
        .collect())
}

// ------------------------------------------------------------------ toa-tpl tests

fn tpl_of(f: &Found) -> Result<(Vec<toa_types::Test>, Vec<Problem>), Fail> {
    let ty = f.type_file.as_ref().ok_or_else(|| incomplete(format!("{} has no tpl.yaml", f.name)))?;
    Ok(toa_types::expand(ty))
}

/// Each value of a test's input, with the config it comes from: maps are walked, other values
/// are leaves.
fn with_from(test: &toa_types::Test, configs: &[(Key, Node)]) -> Value {
    fn leaves(n: &Node, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        match n.as_map() {
            Some(m) if !m.is_empty() => {
                for (k, v) in m {
                    at.push(k.text.clone());
                    leaves(v, at, out);
                    at.pop();
                }
            }
            _ => out.push(at.clone()),
        }
    }
    let mut from: BTreeMap<Vec<String>, String> = BTreeMap::new();
    for c in &test.configs {
        let Some((_, n)) = configs.iter().find(|(k, _)| &k.text == c) else { continue };
        let mut ls = Vec::new();
        leaves(n, &mut Vec::new(), &mut ls);
        // rule 1 (15.2): a single value is the rightmost config's, so is where it comes from
        for l in ls {
            from.insert(l, c.clone());
        }
    }
    fn build(n: &Node, at: &mut Vec<String>, from: &BTreeMap<Vec<String>, String>) -> Value {
        match n.as_map() {
            Some(m) if !m.is_empty() => {
                let mut o = Map::new();
                for (k, v) in m {
                    at.push(k.text.clone());
                    o.insert(k.text.clone(), build(v, at, from));
                    at.pop();
                }
                Value::Object(o)
            }
            _ => json!({"value": manifest::to_json(n), "from": from.get(at)}),
        }
    }
    build(&test.input, &mut Vec::new(), &from)
}

fn tests(out: &mut Out, p: &Parsed, g: &Global) -> Result<(), Fail> {
    let [plan] = p.pos.as_slice() else { return Err(Fail::Usage("tests takes one test plan".into())) };
    let (gv, _) = given(plan, "tpl", g)?;
    let f = assemble::read_found(&gv.name, &gv.name, &gv.dir).map_err(incomplete)?;
    let (all, problems) = tpl_of(&f)?;
    let ps: Vec<Problem> = problems.into_iter().map(|x| x.of(&f.name)).collect();
    out.problems(&ps);
    let configs = f.type_file.as_ref().and_then(|t| t.get("configs")).and_then(Node::as_map).unwrap_or(&[]);
    for t in &all {
        let inputs = with_from(t, configs);
        let mut text = format!("{}  ({})", t.name, t.configs.join(" + "));
        for k in ["dut", "tbn", "adp"] {
            if let Some(v) = inputs.get(k) {
                let _ = write!(
                    text,
                    "\n  {k}: {} (from {})",
                    v["value"].as_str().unwrap_or(""),
                    v["from"].as_str().unwrap_or("?")
                );
            }
        }
        out.line("test", json!({"name": t.name, "configs": t.configs, "inputs": inputs}), text);
    }
    Ok(())
}

// ------------------------------------------------------------------ assembling

/// The options of assembling a run.
struct RunOpts {
    out: Option<PathBuf>,
    dry_run: bool,
    sample: Option<i64>,
    mode: Option<String>,
    lang_switch: bool,
}

impl RunOpts {
    fn of(p: &Parsed) -> Result<RunOpts, Fail> {
        let sample = match p.value("sample") {
            Some(k) => match k.parse::<i64>() {
                Ok(k) if k >= 1 => Some(k),
                _ => return Err(Fail::Usage(format!("--sample {k}: a sample number, from 1"))),
            },
            None => None,
        };
        let mode = p.value("mode").map(String::from);
        if let Some(m) = &mode {
            if !toa_types::MODES.contains(&m.as_str()) {
                return Err(Fail::Usage(format!("--mode {m}: each or batch")));
            }
        }
        Ok(RunOpts {
            out: p.value("out").map(PathBuf::from),
            dry_run: p.has("dry-run"),
            sample,
            mode,
            lang_switch: p.has("lang-switch"),
        })
    }
}

/// One run to assemble.
struct Job {
    /// The test's name in the plan, also with `--no-plan`; for a record, its test or its name.
    name: String,
    test: Option<String>,
    /// The plan named in the record (`references`), and in the handoff.
    plan: Option<String>,
    /// The record run again, for `toa-evd assemble`.
    record: Option<String>,
    title: String,
    input: Input,
    owner: Owner,
    /// The default directory: `toa-runs/<short title>/<test>/`.
    default_dir: PathBuf,
    /// The readable name of the plan (6.2), from the source list beside it.
    plan_label: Option<String>,
}

/// The `label` the source list beside an object gives it (5.1, 6.2).
fn label_beside(dir: &Path) -> Option<String> {
    let n = dir.file_name()?.to_str()?;
    let list = dir.with_file_name(format!("{n}{}", toa_core::source::SUFFIX));
    let b = std::fs::read(list).ok()?;
    let r = toa_core::source::read(&b, false, toa_core::source::Kind::Other, toa_core::source::MAX_SIDECAR_LIST, "");
    toa_core::source::merged_objects(&r.lines).into_iter().find(|o| o.object == n)?.label
}

/// The short name in a readable name `<module>/<short name>.g<n>` (15.6).
fn short_of_label(label: &str) -> Option<String> {
    toa_repo::derive::short_of_label(label)
}

/// The tag of the record's draft (docs/toa-commands.md 4.2): the short name of the plan's
/// readable name and the test's name made short; else, as 3.2 makes a tag, from the title.
fn record_tag(job: &Job, a: &Assembled) -> String {
    fit_tag(record_tag_whole(job, a))
}

/// The plan's short name and the test's: a test named after its plan (as Maestro exports them)
/// does not say the plan twice.
fn join_tag(plan: &str, test: &str) -> String {
    if test == plan || test.starts_with(&format!("{plan}-")) {
        test.to_string()
    } else {
        format!("{plan}-{test}")
    }
}

/// A tag short enough for `evd_draft-<tag>` to be a draft name (2.4, at most 64 characters): one
/// too long is cut, and the first 8 hexadecimal digits of the SHA-256 of the whole tag added, so
/// that two long tags stay apart.
fn fit_tag(tag: String) -> String {
    let room = toa_core::tree::MAX_COMPONENT - "evd_draft-".len();
    if tag.len() <= room {
        return tag;
    }
    let h = toa_core::hash::digest(toa_core::hash::Algorithm::Sha256, tag.as_bytes()).unwrap_or_default();
    let cut: String = tag.chars().take(room - 9).collect();
    format!("{}-{}", cut.trim_end_matches('-'), &toa_core::hash::hex(&h)[..8])
}

fn record_tag_whole(job: &Job, a: &Assembled) -> String {
    let test = job.test.as_deref().map(toa_repo::derive::short_title).filter(|t| !t.is_empty());
    let short = job.plan_label.as_deref().and_then(short_of_label);
    match (short, test) {
        (Some(p), Some(t)) => join_tag(&p, &t),
        (Some(p), None) => p,
        (None, t) => {
            let from = job.plan.clone().unwrap_or_else(|| a.dut.hashed.clone());
            let base = toa_repo::derive::default_tag(&from, &job.title);
            match t {
                Some(t) => format!("{base}-{t}"),
                None => base,
            }
        }
    }
}

/// The files the owner lists beyond those `models` use (7.6): for a plan, beyond those any test
/// of it uses.
fn extras(owner: &Found, used: &[String]) -> Vec<String> {
    toa_core::object::dependencies(&owner.manifest)
        .file
        .into_iter()
        .map(|f| f.file)
        .filter(|f| !used.contains(f))
        .collect()
}

fn title_of(f: &Found) -> String {
    f.manifest.get("title").and_then(Node::as_str).unwrap_or("").to_string()
}

fn short_dir(title: &str, fallback: &str) -> String {
    let s = toa_repo::derive::short_title(title);
    rundir::dir_names(&[if s.is_empty() { fallback.to_string() } else { s }]).remove(0)
}

/// The jobs of a plan: the tests selected (all when none is).
fn plan_jobs(plan: &Found, selected: &[String], with_plan: bool) -> Result<Vec<Job>, Fail> {
    let (all, problems) = tpl_of(plan)?;
    if let Some(e) = problems.iter().find(|p| p.is_error()) {
        return Err(Fail::Problems(vec![e.clone().of(&plan.name)]));
    }
    for t in selected {
        if !all.iter().any(|x| &x.name == t) {
            return Err(Fail::Usage(format!(
                "the plan has no test {t}; its tests: {}",
                all.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")
            )));
        }
    }
    let mut used: Vec<String> = Vec::new();
    for t in &all {
        for m in t.get("models").and_then(Node::as_seq).unwrap_or(&[]) {
            if let Some(f) = m.get("file").and_then(Node::as_str) {
                used.push(f.to_string());
            }
        }
    }
    let extra = extras(plan, &used);
    let title = title_of(plan);
    let base = PathBuf::from("toa-runs").join(short_dir(&title, "plan"));
    let names: Vec<String> = all.iter().map(|t| t.name.clone()).collect();
    let dirs = rundir::dir_names(&names);
    let mut out = Vec::new();
    for (t, d) in all.iter().zip(dirs) {
        if !selected.is_empty() && !selected.contains(&t.name) {
            continue;
        }
        let input = Input::of_test(t, &plan.type_bytes).map_err(|m| incomplete(format!("{}: {m}", t.name)))?;
        out.push(Job {
            name: t.name.clone(),
            test: with_plan.then(|| t.name.clone()),
            plan: with_plan.then(|| plan.hashed.clone()),
            record: None,
            title: if title.is_empty() { t.name.clone() } else { format!("{title}, {}", t.name) },
            input,
            owner: Owner { name: plan.name.clone(), manifest: plan.manifest.clone(), extras: extra.clone() },
            default_dir: base.join(d),
            plan_label: label_beside(&plan.dir),
        });
    }
    if out.is_empty() {
        return Err(incomplete("the plan has no test to assemble"));
    }
    Ok(out)
}

/// The mode of a Monte Carlo run: the plan's, else `--mode` (4.2).
fn mc_mode(job: &Job, o: &RunOpts) -> Result<Option<String>, Fail> {
    let Some(st) = &job.input.statistics else { return Ok(None) };
    match (st.mode.as_deref(), o.mode.as_deref()) {
        (Some(p), Some(u)) if p != u => {
            Err(Fail::Usage(format!("the input runs the samples {p}, and --mode says {u}")))
        }
        (Some(p), _) => Ok(Some(p.to_string())),
        (None, Some(u)) => Ok(Some(u.to_string())),
        // only showing: each and batch need the same files (4.2)
        (None, None) if o.dry_run => Ok(None),
        (None, None) => Err(Fail::Usage(
            "a Monte Carlo simulation that leaves how to run it to you: --mode each (one simulation for each sample) \
             or --mode batch (all in one)"
                .into(),
        )),
    }
}

fn metric_ids(a: &Assembled) -> Vec<String> {
    a.tbn
        .type_file
        .as_ref()
        .and_then(|t| t.get("metrics"))
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|m| m.get("id").and_then(Node::as_str).map(str::to_string))
        .collect()
}

/// `conditions` of the handoff: the record's conditions, the models with their files here, the
/// probes with their full paths (4.3).
fn conditions(a: &Assembled, mode: Option<&str>, sample: Option<i64>) -> Value {
    let mut c = a.conditions(mode);
    if let Some(ms) = c.get_mut("models").and_then(Value::as_array_mut) {
        for (m, u) in ms.iter_mut().zip(&a.models) {
            m["path"] = json!(rundir::shown(&u.path));
            m["sha256"] = json!(u.sha256);
        }
    }
    let mut probes = Vec::new();
    for (at, full) in &a.probes {
        let probe = at.split_once('.').map(|(_, p)| p).unwrap_or(at);
        let net = a.nets.iter().find(|(k, _)| k.eq_ignore_ascii_case(probe));
        probes.push(
            json!({"name": net.map(|(k, _)| k.as_str()).unwrap_or(probe), "net": net.map(|(_, v)| v), "path": full}),
        );
    }
    c["probes"] = Value::Array(probes);
    c["probe_nets"] = json!(a.probe_nets());
    if let Some(k) = sample {
        c["sample"] = json!(k);
    }
    c
}

fn objects_json(objects: &[(String, String, PathBuf)]) -> Value {
    Value::Array(
        objects
            .iter()
            .map(|(n, o, d)| {
                let d = std::path::absolute(d).unwrap_or_else(|_| d.clone());
                json!({"name": n, "object": o, "path": rundir::shown(&d)})
            })
            .collect(),
    )
}

fn files_json(a: &[assemble::UsedFile], check_only: &[assemble::CheckOnly]) -> (Value, Value) {
    let f = a
        .iter()
        .map(|u| json!({"path": u.path, "object": u.object, "file": u.file, "rewritten": u.rewritten}))
        .collect();
    let c = check_only
        .iter()
        .map(|c| json!({"what": c.what, "object": c.object, "file": c.file, "path": c.path, "sha256": c.sha256}))
        .collect();
    (Value::Array(f), Value::Array(c))
}

/// The handoff of a run (4.3), but `written`, which is added when the files are known.
fn handoff(a: &Assembled, job: &Job, kind: &str, frozen: &BTreeMap<String, String>, mode: Option<&str>) -> Value {
    let tbn_yaml = a.tbn.type_file.as_ref();
    let sim = run::simulator_of(a.lang);
    let flags = tbn_yaml.and_then(|t| run::flags_of(t, sim));
    let analyze = tbn_yaml.and_then(|t| t.get("analyze"));
    // only paths inside the testbench are joined to it (3.1, chapter 11)
    let inside = |p: &&str| toa_core::tree::rel_path_problem(p).is_none();
    let entry = analyze.and_then(|x| x.get("entry")).and_then(Node::as_str).filter(inside);
    let at = |p: &str| {
        let d = std::path::absolute(&a.tbn.dir).unwrap_or_else(|_| a.tbn.dir.clone());
        d.join(p)
    };
    let sha = |p: &Path| std::fs::read(p).ok().map(|b| rundir::sha256(&b));
    let packages = analyze.and_then(|x| x.get("packages")).and_then(Node::as_str).filter(inside);
    let (files, check_only) = files_json(&a.files, &a.check_only);
    let mut h = json!({
        "toa": rundir::FORMAT,
        "kind": kind,
        "inputs": {"dut": a.dut.hashed, "tbn": a.tbn.hashed},
        "frozen": frozen,
        "top": a.top,
        "files": files,
        "check_only": check_only,
        "simulator": {"name": sim, "flags": flags, "results": "results", "format": a.results},
        "analysis": {
            "entry": entry.map(|e| rundir::shown(&at(e))),
            "sha256": entry.and_then(|e| sha(&at(e))),
            "python": analyze.and_then(|x| x.get("python")).and_then(Node::as_str),
            "packages": packages.map(|e| rundir::shown(&at(e))),
            "packages_sha256": packages.and_then(|e| sha(&at(e))),
        },
        "conditions": conditions(a, mode, None),
        // conditions.json as 14.3 writes it, to be copied as it is; a Monte Carlo sample's
        // `sample` is added by whoever runs, in its directory
        "conditions_json": {"conditions": a.conditions(mode), "probes": a.probes},
        "declared_files": a.file_items.iter().map(|f| {
            let mut m = Map::new();
            m.insert("file".into(), json!(f.file));
            if !f.matches.is_empty() {
                m.insert("match".into(), json!(f.matches));
            }
            if let Some(s) = &f.sha256 {
                m.insert("sha256".into(), json!(s));
            }
            Value::Object(m)
        }).collect::<Vec<_>>(),
        "objects": objects_json(&a.objects),
    });
    if let Some(x) = &a.adp {
        h["inputs"]["adp"] = json!(x.hashed);
    }
    if let Some(pl) = &job.plan {
        h["plan"] = json!(pl);
    }
    if let Some(t) = &job.test {
        h["test"] = json!(t);
    }
    if let Some(r) = &job.record {
        h["record"] = json!(r);
    }
    if let Some(st) = &job.input.statistics {
        h["statistics"] = st.json(mode.unwrap_or("each"));
        if mode.is_none() {
            h["statistics"].as_object_mut().map(|o| o.remove("mode"));
        }
    }
    if !a.notices.is_empty() {
        h["notices"] = json!(a.notices);
    }
    h
}

/// The draft of the record (`toa-evd new` writes it after checking the run directory): its
/// name, and its two files.
fn record_draft(a: &Assembled, job: &Job, mode: Option<&str>, o: &RunOpts) -> Value {
    let r = run::Record {
        title: job.title.clone(),
        test: job.test.clone(),
        plan: job.plan.clone(),
        mode: mode.map(str::to_string),
        // --sample K: the draft writes the sample made, as the handoff and the netlist do
        range: o.sample.map(|k| (k, k)),
        simulator: run::simulator_of(a.lang).to_string(),
        note: o
            .lang_switch
            .then(|| "assembled with the language switched around the files of SPICE (Annex D.2)".to_string()),
        ..Default::default()
    };
    let (m, t) = run::draft_texts(a, &r, &metric_ids(a));
    json!({"draft": format!("evd_draft-{}", record_tag(job, a)), "toa.yaml": m, "evd.yaml": t})
}

/// Assemble one job into `dir`: for `mode: each`, a directory `sample-<k>/` for each sample.
#[allow(clippy::too_many_arguments)]
fn assemble_job(
    out: &mut Out,
    objs: &mut Objs,
    map: Option<&LocalFiles>,
    hashes: &mut Hashes,
    job: &Job,
    kind: &str,
    o: &RunOpts,
    dir: &Path,
) -> Result<Pending, Fail> {
    let mode = mc_usage(job, o)?;
    let prepared = rundir::prepare(dir, kind).map_err(incomplete)?;
    // --sample K: the input is that sample, one range for the netlist, the handoff and the draft
    // of the record alike (7.6)
    let mut narrowed = job.input.clone();
    if let (Some(k), Some(st)) = (o.sample, narrowed.statistics.as_mut()) {
        st.first = k;
        st.last = k;
    }
    let input = &narrowed;
    let opts =
        |samples: Option<(i64, i64)>, out: PathBuf| assemble::Options { out, lang_switch: o.lang_switch, samples };
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let (a, mc) = match (&input.statistics, mode.as_deref()) {
        (Some(st), Some("each")) => {
            // the samples one by one, never all their numbers at once (Gemini R8-41)
            let ks: Box<dyn Iterator<Item = i64>> = match o.sample {
                Some(k) => Box::new(std::iter::once(k)),
                None => Box::new(st.first..=st.last),
            };
            let mut first: Option<Assembled> = None;
            let mut samples = Vec::new();
            for k in ks {
                // each sample in its own directory: what its entry file names is in it (7.6)
                let sd = format!("sample-{k}");
                let a = assemble::assemble(input, &job.owner, objs, map, hashes, &opts(Some((k, 1)), dir.join(&sd)))
                    .map_err(Fail::Problems)?;
                for (p, t) in &a.written {
                    files.push((format!("{sd}/{p}"), t.clone().into_bytes()));
                }
                // the sample's own conditions.json, as 14.3 writes it with `sample`, to be copied
                // into its results as it is (Virtuoso line 20)
                samples.push(json!({"sample": k, "dir": sd, "top": format!("{sd}/{}", a.top),
                                    "conditions": conditions(&a, mode.as_deref(), Some(k)),
                                    "conditions_json": {"conditions": a.conditions(mode.as_deref()), "probes": a.probes, "sample": k}}));
                first.get_or_insert(a);
            }
            let a = first.ok_or_else(|| incomplete("no sample to assemble"))?;
            let (f, l) = o.sample.map(|k| (k, k)).unwrap_or((st.first, st.last));
            (a, Some(json!({"mode": "each", "first": f, "last": l, "samples": samples})))
        }
        (Some(st), _) => {
            if mode.is_none() {
                out.note_of(
                    &job.name,
                    "the plan leaves how to run the samples open; shown as one simulation of all (each and batch need the same files)",
                );
            }
            let range = o.sample.map(|k| (k, 1));
            let a = assemble::assemble(input, &job.owner, objs, map, hashes, &opts(range, dir.to_path_buf()))
                .map_err(Fail::Problems)?;
            for (p, t) in &a.written {
                files.push((p.clone(), t.clone().into_bytes()));
            }
            let (f, l) = o.sample.map(|k| (k, k)).unwrap_or((st.first, st.last));
            (a, Some(json!({"mode": "batch", "first": f, "last": l})))
        }
        (None, _) => {
            let a = assemble::assemble(input, &job.owner, objs, map, hashes, &opts(None, dir.to_path_buf()))
                .map_err(Fail::Problems)?;
            for (p, t) in &a.written {
                files.push((p.clone(), t.clone().into_bytes()));
            }
            (a, None)
        }
    };
    for n in &a.notices {
        out.note(n);
    }
    let mut h = handoff(&a, job, kind, &objs.frozen, mode.as_deref());
    // the statistics of the input as assembled: with --sample, that sample's range
    if let Some(st) = &input.statistics {
        h["statistics"] = st.json(mode.as_deref().unwrap_or("each"));
        if mode.is_none() {
            h["statistics"].as_object_mut().map(|o| o.remove("mode"));
        }
    }
    if let Some(mc) = mc {
        if mc["mode"] == "each" {
            h["top"] = Value::Null;
        }
        h["mc"] = mc;
    }
    if kind == "run" {
        h["record_draft"] = record_draft(&a, job, mode.as_deref(), o);
    }
    h["written"] = Value::Array(files.iter().map(|(p, b)| json!({"path": p, "sha256": rundir::sha256(b)})).collect());
    Ok(Pending { dir: dir.to_path_buf(), prepared, files, h, top: a.top.clone() })
}

/// How the samples of a job are run, and `--sample` within the range of its input, for each and
/// batch alike: the usage errors of a job, found before anything is frozen or written.
fn mc_usage(job: &Job, o: &RunOpts) -> Result<Option<String>, Fail> {
    let mode = mc_mode(job, o)?;
    if let Some(st) = &job.input.statistics {
        if let Some(k) = o.sample.filter(|k| *k < st.first || *k > st.last) {
            return Err(Fail::Usage(format!("--sample {k}: the samples are {} to {}", st.first, st.last)));
        }
    }
    Ok(mode)
}

/// `--sample` and `--mode` are for Monte Carlo tests: a usage error when no test of the call is one.
fn monte_carlo_options(jobs: &[Job], o: &RunOpts) -> Result<(), Fail> {
    if (o.sample.is_some() || o.mode.is_some()) && !jobs.iter().any(|j| j.input.statistics.is_some()) {
        return Err(Fail::Usage("--sample and --mode are for Monte Carlo tests, and none is assembled here".into()));
    }
    Ok(())
}

/// A run directory assembled in memory, to be written.
struct Pending {
    dir: PathBuf,
    prepared: Prepared,
    files: Vec<(String, Vec<u8>)>,
    h: Value,
    top: String,
}

/// Write the run directories of one call: all of them, or none (docs/toa-commands.md 2.8).
fn finish_write(out: &mut Out, all: &[Pending], dry: bool) -> Result<(), Fail> {
    for p in all {
        rundir::preflight(&p.dir, &p.prepared, &p.files).map_err(incomplete)?;
    }
    if !dry && !all.is_empty() {
        global::writing();
        let mut done: Vec<rundir::Undo> = Vec::new();
        for p in all {
            match rundir::write(&p.dir, &p.prepared, &p.files, &p.h) {
                Ok(u) => done.push(u),
                Err(m) => {
                    let left: Vec<String> = done.into_iter().rev().filter_map(|u| rundir::undo(u).err()).collect();
                    let tail = if left.is_empty() {
                        "the directories written before it in this call were taken back".to_string()
                    } else {
                        format!("TAKING BACK FAILED: {}", left.join("; "))
                    };
                    return Err(incomplete(format!("{m}; {tail}")));
                }
            }
        }
    }
    for p in all {
        let shown = slashed(&p.dir.to_string_lossy());
        let kind = p.h["kind"].as_str().unwrap_or("").to_string();
        out.line(
            "assembled",
            // one record, the handoff in `run` as it is (4.4)
            json!({"dir": shown, "dry_run": dry, "files": p.files.iter().map(|(f, _)| f.clone()).collect::<Vec<_>>(), "run": p.h}),
            format!(
                "{}{shown}/{} (kind {kind}{})",
                if dry { "would assemble " } else { "assembled " },
                p.top,
                if let Prepared::Again { .. } = p.prepared { ", assembled again" } else { "" }
            ),
        );
    }
    Ok(())
}

/// The directory of a job: `-o` (with several jobs, a directory for each under it), else the
/// default, `debug/` or the next `run-<n>/` (4.2).
fn dir_of(job: &Job, o: &RunOpts, many: bool, kind: &str) -> PathBuf {
    let base = match (&o.out, many) {
        (Some(d), false) => return d.clone(),
        (Some(d), true) => d.join(job.default_dir.file_name().unwrap_or_default()),
        (None, _) => job.default_dir.clone(),
    };
    match kind {
        "run" => rundir::next_run(&base),
        _ => base.join("debug"),
    }
}

fn tpl_assemble(out: &mut Out, p: &Parsed, g: &Global) -> Result<(), Fail> {
    let [plan] = p.pos.as_slice() else {
        return Err(Fail::Usage("assemble takes one test plan: a directory or an object name".into()));
    };
    let o = RunOpts::of(p)?;
    let keep = p.has("keep");
    let no_plan = p.has("no-plan");
    if p.has("force") && !keep {
        return Err(Fail::Usage("-f lets errors of content checks pass when freezing: only with -k".into()));
    }
    if no_plan && !keep {
        return Err(Fail::Usage("--no-plan freezes only the inputs of the tests: only with -k".into()));
    }
    let selected = p.values("test");
    let (gv, mut objs) = given(plan, "tpl", g)?;
    let plan_found = assemble::read_found(&gv.name, &gv.name, &gv.dir).map_err(incomplete)?;
    let problems = assemble::run_object_problems(&plan_found, &objs);
    objs.refused.say(out, &gv.name);
    if !problems.is_empty() {
        return Err(Fail::Problems(problems));
    }
    let draft_plan = name::is_draft_name(&gv.name);
    // the tests first, from the plan as it is, to know what --no-plan freezes
    let pre = plan_jobs(&plan_found, &selected, true)?;
    // the usage of --sample and --mode, before anything is frozen: freezing names no sample
    // (Gemini R8-41)
    monte_carlo_options(&pre, &o)?;
    for j in &pre {
        mc_usage(j, &o)?;
    }
    let input_drafts: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for j in &pre {
            for n in [Some(&j.input.dut), Some(&j.input.tbn), j.input.adp.as_ref()].into_iter().flatten() {
                if name::is_draft_name(n) && !v.contains(n) {
                    v.push(n.clone());
                }
            }
        }
        v
    };
    let has_drafts = draft_plan || !input_drafts.is_empty();
    let kind = if has_drafts && !keep { "debug" } else { "run" };
    let mut plan_found = plan_found;
    if has_drafts && keep {
        // freeze the drafts used, level by level down, then assemble from the objects (7.6)
        let select = if no_plan { input_drafts.clone() } else { vec![gv.name.clone()] };
        let select: Vec<String> = select.into_iter().filter(|n| name::is_draft_name(n)).collect();
        if !select.is_empty() {
            let git = g.sealing_git();
            if !o.dry_run {
                global::writing();
            }
            let f = toa_repo::seal::freeze(
                git.as_ref(),
                &gv.beside,
                &seal_options(g, select, o.dry_run, false, p.has("force")),
            )
            .map_err(|s| stop_of(out, s, "the drafts could not be frozen"))?;
            out.problems(&f.warnings);
            for (a, b) in &f.unchecked {
                out.unchecked(a.clone(), b.clone());
            }
            for n in &f.notices {
                out.note(n);
            }
            for (d, ob, at, there) in &f.objects {
                let how = if f.back.contains(d) {
                    "unchanged"
                } else if *there {
                    "existing"
                } else {
                    "new"
                };
                let shown = slashed(&at.to_string_lossy());
                out.line(
                    "frozen",
                    json!({"draft": d, "object": ob, "how": how, "path": shown}),
                    format!("{}{d} -> {ob} at {shown}", if o.dry_run { "would freeze " } else { "froze " }),
                );
                if o.dry_run {
                    objs.drafts.insert(d.clone(), (if *there { at.clone() } else { at.with_file_name(d) }, ob.clone()));
                } else {
                    objs.frozen.insert(d.clone(), ob.clone());
                }
            }
            // the objects frozen are beside the drafts: found there (2.4)
            let finder = g.finder(vec![gv.beside.clone()]).map_err(Fail::Usage)?;
            objs.finder = RefCell::new(finder);
            if !no_plan {
                if let Some(ob) = objs.frozen.get(&gv.name).cloned() {
                    let d =
                        objs.dir(&ob).ok_or_else(|| incomplete(format!("{ob} frozen from the plan is not found")))?;
                    plan_found = assemble::read_found(&ob, &ob, &d).map_err(incomplete)?;
                } else if let Some((d, would)) = objs.drafts.get(&gv.name).cloned() {
                    plan_found = assemble::read_found(&gv.name, &would, &d).map_err(incomplete)?;
                }
            }
        }
    } else if has_drafts {
        objs.drafts = would_be(out, g, &gv.beside, &gv.name)?;
        if let Some((_, h)) = objs.drafts.get(&gv.name) {
            plan_found.hashed.clone_from(h);
        }
    }
    let jobs = plan_jobs(&plan_found, &selected, !no_plan)?;
    let map = local_files(out, g);
    let mut hashes = Hashes::new();
    let many = jobs.len() > 1;
    monte_carlo_options(&jobs, &o)?;
    // every test assembled before any is written: all of them, or none (2.8)
    let mut pending = Vec::new();
    let mut failed = false;
    for j in &jobs {
        let dir = dir_of(j, &o, many, kind);
        match assemble_job(out, &mut objs, map.as_ref(), &mut hashes, j, kind, &o, &dir) {
            Ok(p) => pending.push(p),
            Err(Fail::Problems(ps)) => {
                failed = true;
                out.problems(
                    &ps.into_iter()
                        .map(|mut x| {
                            x.more.test = Some(j.name.clone());
                            x
                        })
                        .collect::<Vec<_>>(),
                );
            }
            Err(e) => return Err(e),
        }
    }
    if failed {
        if !o.dry_run && !pending.is_empty() {
            out.note("no run directory was written: a test above could not be assembled");
        }
        return Ok(());
    }
    finish_write(out, &pending, o.dry_run)
}

// ------------------------------------------------------------------ toa-ckt assemble

fn ckt_assemble(out: &mut Out, p: &Parsed, g: &Global) -> Result<(), Fail> {
    let [ckt] = p.pos.as_slice() else {
        return Err(Fail::Usage("assemble takes one circuit netlist: a directory or an object name".into()));
    };
    let dry = p.has("dry-run");
    let relative = p.has("relative");
    let format = match p.value("format") {
        Some(_) if !relative => return Err(Fail::Usage("--format requires --relative".into())),
        Some("spectre") => Some(assemble::RelativeFormat::Spectre),
        Some("spice") => Some(assemble::RelativeFormat::Spice),
        Some("cdl") => Some(assemble::RelativeFormat::Cdl),
        Some(_) => return Err(Fail::Usage("--format takes spice, spectre, or cdl".into())),
        None => None,
    };
    let (gv, mut objs) = given(ckt, "ckt", g)?;
    if name::is_draft_name(&gv.name) {
        objs.drafts = would_be(out, g, &gv.beside, &gv.name)?;
    }
    let f = objs.find(&gv.name).map_err(incomplete)?;
    let dir = p
        .value("out")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("toa-runs").join(short_dir(&title_of(&f), "circuit")).join("circuit"));
    let (c, relative_format) = if relative {
        let plan = assemble::assemble_circuit_relative(&gv.name, &mut objs, format).map_err(Fail::Problems)?;
        (plan.circuit, Some(plan.format))
    } else {
        let map = local_files(out, g);
        let c = assemble::assemble_circuit(&gv.name, &mut objs, map.as_ref(), &mut Hashes::new(), &dir)
            .map_err(Fail::Problems)?;
        (c, None)
    };
    for n in &c.notices {
        out.note(n);
    }
    let prepared = rundir::prepare(&dir, "circuit").map_err(incomplete)?;
    let files: Vec<(String, Vec<u8>)> = c.written.iter().map(|(p, t)| (p.clone(), t.clone().into_bytes())).collect();
    let (fj, cj) = files_json(&c.files, &c.check_only);
    let objects = if relative_format.is_some() {
        Value::Array(c.objects.iter().map(|(name, object, _)| json!({"name": name, "object": object})).collect())
    } else {
        objects_json(&c.objects)
    };
    let mut h = json!({
        "toa": rundir::FORMAT,
        "kind": "circuit",
        "inputs": {"ckt": c.hashed},
        "subckt": c.subckt,
        "top": c.top,
        "files": fj,
        "check_only": cj,
        "renamed": c.renamed.iter().map(|(o, a, b)| json!({"object": o, "name": a, "run": b})).collect::<Vec<_>>(),
        "objects": objects,
    });
    if let Some(format) = relative_format {
        h["relative"] = json!(true);
        h["format"] = json!(format.as_str());
    }
    if !c.notices.is_empty() {
        h["notices"] = json!(c.notices);
    }
    h["written"] = Value::Array(files.iter().map(|(p, b)| json!({"path": p, "sha256": rundir::sha256(b)})).collect());
    finish_write(out, &[Pending { dir, prepared, files, h, top: c.top.clone() }], dry)
}

// ------------------------------------------------------------------ toa-evd new

/// What checking the record's draft finds: the objects the handoff lists, by object name; what
/// it does not list, such as the test plan, as 2.4 finds it (the workspace, `-w` too).
struct Listed {
    listed: BTreeMap<String, PathBuf>,
    finder: RefCell<Finder>,
    refused: Refused,
}

impl Listed {
    fn dir(&self, n: &str) -> Option<PathBuf> {
        self.listed.get(n).cloned().or_else(|| self.finder.borrow_mut().find(n))
    }
}

impl toa_types::Lookup for Listed {
    // never through a link; a file not read is kept to be said (code review E8)
    fn manifest(&self, n: &str) -> Option<Node> {
        let b = self.refused.read(n, self.dir(n), tree::MANIFEST, manifest::MAX_BYTES as u64)?;
        manifest::parse(&b).ok()
    }
    fn type_file(&self, n: &str) -> Option<Node> {
        let tf = tree::type_file(name::prefix_of(n)?);
        let b = self.refused.read(n, self.dir(n), &tf, manifest::MAX_BYTES as u64)?;
        manifest::parse_as(&b, &tf).ok()
    }
    fn file(&self, n: &str, path: &str) -> Option<Vec<u8>> {
        self.refused.read(n, self.dir(n), path, u64::MAX)
    }
}

fn evd_problem(at: impl Into<String>, m: impl Into<String>) -> Problem {
    Problem::error("E_EVD_RUN", "7.6", at, m)
}

fn evd_new(out: &mut Out, p: &Parsed, g: &Global) -> Result<(), Fail> {
    let [rundir_arg] = p.pos.as_slice() else {
        return Err(Fail::Usage(
            "new takes one run directory, assembled by toa-tpl assemble -k or toa-evd assemble".into(),
        ));
    };
    let dir = PathBuf::from(rundir_arg);
    let shown = slashed(rundir_arg);
    let no_handoff = || Fail::Usage(format!("{shown} has no {} toa can read: not a run directory", rundir::HANDOFF));
    match toa_repo::fs::check_real_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(no_handoff()),
        Err(e) => return Err(Fail::Problems(vec![evd_problem(&shown, e.to_string())])),
    }
    let h: Value = toa_repo::fs::read_plain(&dir.join(rundir::HANDOFF), u64::MAX)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(no_handoff)?;
    if h["toa"] != rundir::FORMAT {
        return Err(incomplete(format!("{shown}/{}: not of the format {}", rundir::HANDOFF, rundir::FORMAT)));
    }
    match h["kind"].as_str().unwrap_or("") {
        "run" => {}
        "debug" => {
            return Err(Fail::Problems(vec![evd_problem(
                &shown,
                "assembled from drafts, only for debugging: a record is written only of a run of objects; assemble it \
                 again with toa-tpl assemble -k, which freezes the drafts first (7.6)",
            )]))
        }
        k => {
            return Err(Fail::Problems(vec![evd_problem(
                &shown,
                format!("a run directory of the kind {k}: no record is written of it"),
            )]))
        }
    }
    // the objects as listed, by their files; the files toa wrote, by their SHA-256
    let mut problems = Vec::new();
    let mut listed: BTreeMap<String, PathBuf> = BTreeMap::new();
    let handoff_at = format!("{shown}/{}", rundir::HANDOFF);
    for o in h["objects"].as_array().into_iter().flatten() {
        // read strictly: an entry without its object and path, or an object twice, is not as
        // toa wrote it
        let (Some(n), Some(at)) = (o["object"].as_str(), o["path"].as_str()) else {
            problems.push(evd_problem(&handoff_at, format!("an entry of objects without object and path: {o}")));
            continue;
        };
        if listed.contains_key(n) {
            problems.push(evd_problem(&handoff_at, format!("{n} is listed twice in objects")));
            continue;
        }
        let d = PathBuf::from(at);
        let leaf = d.file_name().and_then(|x| x.to_str()).unwrap_or("");
        match toa_repo::fs::verify_dir(&d) {
            Ok(v) if leaf == n && !toa_core::problem::has_errors(&v.problems) => {
                listed.insert(n.to_string(), d);
            }
            Ok(_) => problems
                .push(evd_problem(at, format!("{n} does not verify from its files: changed since it was assembled"))),
            Err(e) => problems.push(evd_problem(at, format!("{n}: {e}"))),
        }
    }
    for (path, why) in rundir::changed(&dir, &h) {
        problems.push(evd_problem(format!("{shown}/{path}"), why));
    }
    if !problems.is_empty() {
        out.note("the run directory is not as assembled: no record is written");
        return Err(Fail::Problems(problems));
    }
    let rd = &h["record_draft"];
    let (Some(draft), Some(m), Some(t)) = (rd["draft"].as_str(), rd["toa.yaml"].as_str(), rd["evd.yaml"].as_str())
    else {
        return Err(incomplete(format!("{shown}/{}: no record_draft", rundir::HANDOFF)));
    };
    // one name of a draft of a record, nothing else: never a path (chapter 11)
    if !(name::is_draft_name(draft) && name::prefix_of(draft) == Some("evd")) {
        return Err(Fail::Problems(vec![evd_problem(
            format!("{shown}/{}", rundir::HANDOFF),
            format!("record_draft.draft is {draft:?}, not the name of a draft of a record: not as toa wrote it"),
        )]));
    }
    // the draft names what the handoff says was run, among the objects just verified, under the
    // conditions it gives: a draft that came apart from the run is not written
    let mut mismatch = draft_against_run(t, &h, &listed);
    mismatch.extend(manifest_against_run(m, &h));
    if !mismatch.is_empty() {
        out.note("the draft of the record does not say what the run directory ran: it is not written");
        return Err(Fail::Problems(mismatch.into_iter().map(|m| evd_problem(&handoff_at, m)).collect()));
    }
    let finder = RefCell::new(g.finder(Vec::new()).map_err(Fail::Usage)?);
    let lookup = Listed { listed, finder, refused: Refused::default() };
    let (ps, fill) = run::check_draft(m.as_bytes(), t.as_bytes(), &lookup).map_err(incomplete)?;
    lookup.refused.say(out, draft);
    let ps: Vec<Problem> = ps.into_iter().map(|x| x.of(draft)).collect();
    if toa_core::problem::has_errors(&ps) {
        out.note("the draft of the record does not pass the checks of evd: it is not written (16.6)");
        return Err(Fail::Problems(ps));
    }
    out.problems(&ps);
    let into = p.value("out").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    if std::path::absolute(&into).ok().zip(std::path::absolute(&dir).ok()).is_some_and(|(a, b)| a.starts_with(&b)) {
        return Err(Fail::Usage("the draft is written outside the run directory (4.2): give another -o".into()));
    }
    // a name not taken, `-<k>` counted within the 64 characters of a draft name (2.4); never
    // over a link either
    let mut target = into.join(draft);
    let mut k = 2;
    while std::fs::symlink_metadata(&target).is_ok() {
        let suffix = format!("-{k}");
        let keep = 64usize.saturating_sub(suffix.len()).min(draft.len());
        let mut stem = draft[..keep].to_string();
        while stem.ends_with('-') {
            stem.pop();
        }
        let n = format!("{stem}{suffix}");
        if !name::is_draft_name(&n) {
            return Err(incomplete(format!("no draft name is left for {draft}")));
        }
        target = into.join(n);
        k += 1;
    }
    global::writing();
    std::fs::create_dir_all(&into).map_err(|e| incomplete(format!("{}: {e}", into.display())))?;
    let tmp = toa_repo::tmp::name_in(&into).map_err(|e| incomplete(format!("{}: {e}", into.display())))?;
    let r = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(&tmp)?;
        std::fs::write(tmp.join(tree::MANIFEST), m)?;
        std::fs::write(tmp.join("evd.yaml"), t)?;
        std::fs::rename(&tmp, &target)
    })();
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    toa_repo::tmp::done(&into);
    r.map_err(|e| incomplete(format!("{}: {e}", target.display())))?;
    let path = slashed(&target.to_string_lossy());
    let name = target.file_name().and_then(|x| x.to_str()).unwrap_or(draft).to_string();
    out.line(
        "record",
        json!({"draft": name, "path": path, "fill": fill}),
        format!(
            "wrote the draft {path}: fill in each {} as the run gave it ({}), add the evidence, then toa seal",
            run::FILL,
            fill.join(", ")
        ),
    );
    Ok(())
}

/// How the `evd.yaml` of a record's draft differs from the run its handoff describes: `dut`, `tbn`,
/// `adp` as in `inputs`, each an object verified from its files, and `conditions` (the
/// statistics of the samples run) as in `conditions_json`.
fn draft_against_run(evd_yaml: &str, h: &Value, listed: &BTreeMap<String, PathBuf>) -> Vec<String> {
    let mut out = Vec::new();
    let t = match manifest::parse_as(evd_yaml.as_bytes(), "evd.yaml") {
        Ok(t) => manifest::to_json(&t),
        Err(_) => return vec!["record_draft's evd.yaml cannot be read".into()],
    };
    for f in ["dut", "tbn", "adp"] {
        let (want, got) = (&h["inputs"][f], &t[f]);
        if want != got {
            out.push(format!("record_draft names {f} {got}, the run {want}"));
        }
        if let Some(n) = got.as_str() {
            if !listed.contains_key(n) {
                out.push(format!("{n}, the {f} of the record, is not among the objects of the run"));
            }
        }
    }
    let run = &h["conditions_json"]["conditions"];
    let mut drafted = t["conditions"].clone();
    // the draft writes every item, empty too (16.2); the run leaves empty ones out
    if let Some(m) = drafted.as_object_mut() {
        m.retain(|_, v| !(v.as_object().is_some_and(|o| o.is_empty()) || v.as_array().is_some_and(|a| a.is_empty())));
    }
    // the samples too: the handoff, the netlists and the draft say one range (7.6, --sample)
    if run != &drafted {
        out.push(format!("record_draft's conditions {drafted} are not the run's {run}"));
    }
    // the test, and the probes, as the run had them
    if t["test"] != h["test"] {
        out.push(format!("record_draft's test {} is not the run's {}", t["test"], h["test"]));
    }
    let run_probes: Map<String, Value> = h["conditions"]["probe_nets"].as_object().cloned().unwrap_or_else(|| {
        h["conditions"]["probes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p["name"].as_str()?.to_string(), p["net"].clone())))
            .collect()
    });
    let drafted_probes = t["probes"].as_object().cloned().unwrap_or_default();
    if run_probes != drafted_probes {
        out.push(format!(
            "record_draft's probes {} are not the run's {}",
            Value::Object(drafted_probes),
            Value::Object(run_probes)
        ));
    }
    out
}

/// How the `toa.yaml` of a record's draft differs from the run: its files depended on are the
/// ones declared for the run (`declared_files`), and it refers to the plan run.
fn manifest_against_run(toa_yaml: &str, h: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(m) = manifest::parse(toa_yaml.as_bytes()).map(|n| manifest::to_json(&n)) else {
        return vec!["record_draft's toa.yaml cannot be read".into()];
    };
    let files = m["dependencies"]["file"].as_array().cloned().unwrap_or_default();
    let want = h["declared_files"].as_array().cloned().unwrap_or_default();
    if files != want {
        out.push(format!(
            "record_draft's dependencies.file {} are not the run's {}",
            Value::Array(files),
            Value::Array(want)
        ));
    }
    if let Some(plan) = h["plan"].as_str() {
        let refs = m["references"]["toa"].as_array().cloned().unwrap_or_default();
        if !refs.iter().any(|r| r.as_str() == Some(plan)) {
            out.push(format!("record_draft does not refer to the plan {plan} run"));
        }
    }
    out
}

// ------------------------------------------------------------------ toa-evd assemble

fn evd_assemble(out: &mut Out, p: &Parsed, g: &Global) -> Result<(), Fail> {
    let [record] = p.pos.as_slice() else {
        return Err(Fail::Usage("assemble takes one evidence record: a directory or an object name".into()));
    };
    let o = RunOpts::of(p)?;
    let (gv, mut objs) = given(record, "evd", g)?;
    let f = assemble::read_found(&gv.name, &gv.name, &gv.dir).map_err(incomplete)?;
    let problems = assemble::run_object_problems(&f, &objs);
    objs.refused.say(out, &gv.name);
    if !problems.is_empty() {
        return Err(Fail::Problems(problems));
    }
    let ty = f.type_file.as_ref().ok_or_else(|| incomplete(format!("{} has no evd.yaml", f.name)))?;
    let input = Input::of_record(ty, &f.type_bytes).map_err(|m| incomplete(format!("{}: {m}", f.name)))?;
    let used: Vec<String> = input.models.iter().map(|m| m.file.clone()).collect();
    let plan =
        toa_core::object::references(&f.manifest).objects().into_iter().find(|n| name::prefix_of(n) == Some("tpl"));
    let test = ty.get("test").and_then(Node::as_str).map(str::to_string);
    let title = title_of(&f);
    let plan_label = plan.as_deref().and_then(|p| objs.dir(p)).and_then(|d| label_beside(&d));
    let job = Job {
        name: test.clone().unwrap_or_else(|| f.name.clone()),
        test,
        plan,
        record: Some(f.hashed.clone()),
        title: title.clone(),
        owner: Owner { name: f.name.clone(), manifest: f.manifest.clone(), extras: extras(&f, &used) },
        input,
        default_dir: PathBuf::from("toa-runs").join(short_dir(&title, "record")),
        plan_label,
    };
    let map = local_files(out, g);
    let mut hashes = Hashes::new();
    let dir = dir_of(&job, &o, false, "run");
    monte_carlo_options(std::slice::from_ref(&job), &o)?;
    let p = assemble_job(out, &mut objs, map.as_ref(), &mut hashes, &job, "run", &o, &dir)?;
    finish_write(out, &[p], o.dry_run)
}

// ------------------------------------------------------------------ toa-evd compare

fn evd_compare(out: &mut Out, p: &Parsed, g: &Global) -> Result<(), Fail> {
    use toa_repo::compare::{self, Outcome, StatRow};
    let [a, b] = p.pos.as_slice() else {
        return Err(Fail::Usage("compare takes two evidence records, each a directory or an object name".into()));
    };
    let mut recs = Vec::new();
    // the objects found from either record's place: the testbench may be beside either (2.4)
    let mut lookups: Vec<Objs> = Vec::new();
    for r in [a, b] {
        let (gv, objs) = given(r, "evd", g)?;
        let f = assemble::read_found(&gv.name, &gv.name, &gv.dir).map_err(incomplete)?;
        let evd = f.type_file.clone().ok_or_else(|| incomplete(format!("{} has no evd.yaml", f.name)))?;
        // samples.csv read as the check of a record reads it: one line for each sample of the
        // range, in order, a number twice refused (16.3)
        let range = {
            let st = evd.get("conditions").and_then(|c| c.get("statistics"));
            let int = |k: &str| {
                st.and_then(|s| s.get(k)).and_then(|n| match n.value {
                    toa_core::manifest::Value::Int(i) => Some(i),
                    _ => None,
                })
            };
            let first = int("first").unwrap_or(1);
            (first, int("last").or(int("points")).unwrap_or(first))
        };
        let samples = if evd.get("kind").and_then(Node::as_str) == Some("mc") {
            match toa_repo::fs::read_plain(&gv.dir.join("evidence/samples.csv"), u64::MAX) {
                Ok(b) => Some(
                    toa_types::mc::check_samples(&b, None, range.0, range.1)
                        .map_err(|m| incomplete(format!("{}: evidence/samples.csv: {m}", f.name)))?,
                ),
                Err(_) => None,
            }
        } else {
            None
        };
        recs.push(compare::Rec { name: f.name.clone(), manifest: f.manifest.clone(), evd, samples });
        lookups.push(objs);
    }
    let tbn = recs[0].evd.get("tbn").and_then(Node::as_str).unwrap_or("").to_string();
    let tbn_yaml = lookups.iter().find_map(|o| toa_types::Lookup::type_file(o, &tbn)).ok_or_else(|| {
        // there and not read is said so, never as not here (code review E8); so is a copy here
        // that does not verify, as `not_here` says it (codex-s5): fetching would not help
        if let Some((f, why)) = lookups.iter().find_map(|o| o.refused.0.borrow().first().cloned()) {
            return incomplete(format!("the testbench {tbn} is here, but {f} is not read: {why}"));
        }
        // each reason once, in the order first found, kept by a set (codex-t7)
        let mut why: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for o in &lookups {
            for r in o.finder.borrow_mut().rejected(&tbn) {
                if seen.insert(r.clone()) {
                    why.push(r);
                }
            }
        }
        if why.is_empty() {
            incomplete(format!("the testbench {tbn} is not on this machine: fetch it first (toa fetch {tbn})"))
        } else {
            incomplete(format!("the testbench {tbn} was found, but does not verify: {}", why.join("; ")))
        }
    })?;
    // records that cannot be compared are no usage error: the command was right, the records
    // are what they are (2.7)
    let c = compare::compare(&recs[0], &recs[1], &tbn_yaml).map_err(incomplete)?;
    let result = match c.verdict {
        Some(v) => v.word(),
        None => "statistics",
    };
    let mut text = format!("first: {}\nsecond: {}\ncompared: {}\nresult: {result}", recs[0].name, recs[1].name, c.how);
    for d in &c.differences {
        let _ = write!(text, "\n  differs: {}: {} | {}", d.field, d.a, d.b);
    }
    // numbers are compared by their exact values, and shown in the shortest form that reads back
    // as the same number, as 3.2.3 rule 9 writes one (Virtuoso line 20): never a long decimal
    let num = |x: Option<f64>| x.map(toa_core::manifest::float_text).unwrap_or_else(|| "-".into());
    // a metric's value as written: a whole number stays one
    let val = |x: &Option<Value>| match x {
        Some(Value::Number(n)) if n.is_f64() => n.as_f64().map(toa_core::manifest::float_text).unwrap_or_default(),
        Some(v) => v.to_string(),
        None => "-".into(),
    };
    let mut metrics = Vec::new();
    for (id, k, x, y, oc) in &c.metrics {
        let word = match oc {
            Some(Outcome::Agrees) => "within tolerance",
            Some(Outcome::Differs) => "differs",
            Some(Outcome::Neither) | None => "neither",
        };
        let _ = write!(
            text,
            "\n  {id}{}: {} | {}: {word}",
            k.map(|k| format!(" (sample {k})")).unwrap_or_default(),
            val(x),
            val(y)
        );
        metrics.push(json!({"metric": id, "sample": k, "a": x, "b": y, "outcome": word}));
    }
    let mut stats = Vec::new();
    for s in &c.stats {
        let side = |i: usize| {
            let pick = |p: (Option<f64>, Option<f64>)| if i == 0 { p.0 } else { p.1 };
            json!({"n": if i == 0 { s.n.0 } else { s.n.1 }, "failed_fraction": pick(s.failed_fraction),
                   "mean": pick(s.mean), "sigma": pick(s.sigma)})
        };
        let _ = write!(
            text,
            "\n  {}: n {} | {}, mean {} | {} (second minus first {}), sigma {} | {}",
            s.id,
            s.n.0,
            s.n.1,
            num(s.mean.0),
            num(s.mean.1),
            num(StatRow::diff(s.mean)),
            num(s.sigma.0),
            num(s.sigma.1)
        );
        stats.push(json!({"metric": s.id, "a": side(0), "b": side(1),
            "difference": {"failed_fraction": StatRow::diff(s.failed_fraction), "mean": StatRow::diff(s.mean), "sigma": StatRow::diff(s.sigma)}}));
    }
    for a in &c.advice {
        let _ = write!(text, "\n  note: {a}");
    }
    let mut rec = json!({
        "a": recs[0].name, "b": recs[1].name, "how": c.how, "result": result,
        "differences": c.differences.iter().map(|d| json!({"field": d.field, "a": d.a, "b": d.b})).collect::<Vec<_>>(),
        "metrics": metrics,
        "advice": c.advice,
    });
    if c.verdict.is_none() {
        rec["stats"] = Value::Array(stats);
    }
    out.line("compare", rec, text);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_with_their_configs() {
        let y = b"configs:\n  main: {tbn: tbn_x, dut: ckt_y, parameters: {vdd: 1.8}}\n  hot: {options: {temp: 125}, parameters: {vb: 0.5}}\ntests:\n- [main, hot]\n";
        let n = manifest::parse(y).unwrap();
        let (ts, ps) = toa_types::expand(&n);
        assert!(ps.is_empty(), "{ps:?}");
        let c = n.get("configs").and_then(Node::as_map).unwrap();
        let v = with_from(&ts[0], c);
        assert_eq!(v["tbn"], json!({"value": "tbn_x", "from": "main"}));
        assert_eq!(v["parameters"]["vb"], json!({"value": 0.5, "from": "hot"}));
        assert_eq!(v["options"]["temp"]["from"], "hot");
        // both write vdd: the right one's value, and it is where it comes from (15.2, rule 1)
        let y = b"configs:\n  main: {tbn: tbn_x, dut: ckt_y, parameters: {vdd: 1.8}}\n  low: {parameters: {vdd: 1.6}}\ntests:\n- [main, low]\n";
        let n = manifest::parse(y).unwrap();
        let (ts, _) = toa_types::expand(&n);
        let v = with_from(&ts[0], n.get("configs").and_then(Node::as_map).unwrap());
        assert_eq!(v["parameters"]["vdd"], json!({"value": 1.6, "from": "low"}));
    }

    /// A file there and not read is kept to be said, apart from one not there (code review E8):
    /// here a directory where a file is looked for.
    #[test]
    fn a_file_not_read_is_kept_apart() {
        let d = std::env::temp_dir().join(format!("toa-runs-refused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("tbn.yaml")).unwrap();
        std::fs::write(d.join("toa.yaml"), b"toa: 1\n").unwrap();
        let r = Refused::default();
        assert_eq!(r.read("tbn_x", Some(d.clone()), "toa.yaml", 100), Some(b"toa: 1\n".to_vec()));
        assert_eq!(r.read("tbn_x", Some(d.clone()), "none.yaml", 100), None);
        assert!(r.0.borrow().is_empty(), "not there is nothing to say");
        assert_eq!(r.read("tbn_x", Some(d.clone()), "tbn.yaml", 100), None);
        let kept = r.0.borrow().clone();
        assert!(kept.len() == 1 && kept[0].0 == "tbn_x/tbn.yaml" && kept[0].1.contains("not a plain file"), "{kept:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn record_tags_fit_a_draft_name() {
        // a long plan label and test name: cut, with a hash of the whole, still a draft name (2.4)
        let long = format!("{}-gain-tt-hot-and-much-more-of-a-test-name", "strongarm-comparator-signoff-plan");
        let t = fit_tag(long.clone());
        assert!(name::is_draft_name(&format!("evd_draft-{t}")), "{t}");
        assert_ne!(fit_tag(format!("{long}-2")), t, "two long tags stay apart");
        assert_eq!(fit_tag("short".into()), "short");
    }

    #[test]
    fn the_plan_once_in_a_tag() {
        // the plan once: tb-l3-comparator-1-nom, not tb-l3-comparator-tb-l3-comparator-1-nom
        let p = short_of_label("l3-comparator/tb-l3-comparator.g1").unwrap();
        assert_eq!(join_tag(&p, "tb-l3-comparator-1-nom"), "tb-l3-comparator-1-nom");
        assert_eq!(join_tag("plan", "gain-tt-hot"), "plan-gain-tt-hot");
    }
}
