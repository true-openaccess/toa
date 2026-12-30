//! The type tools `toa-<prefix>` (docs/toa-commands.md 4): one for each standard type, the same
//! frame for all. Each has `check`, `schema` and `template`; the global options, finding objects,
//! the output and the exit codes are those of the core (2, 4.1).

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::json;
use toa_core::manifest::{self, Node};
use toa_core::{name, tree, Problem};

use crate::args::{self, Opt, Parsed};
use crate::global::{self, Global};
use crate::out::{slashed, usage_error, Out};

fn tool_name(prefix: &str) -> String {
    format!("toa-{prefix}")
}

fn usage_text(prefix: &str) -> String {
    let t = tool_name(prefix);
    let paths = if matches!(prefix, "ckt" | "ifc") { " [--rnl-path DIR]..." } else { "" };
    format!(
        "usage: {t} COMMAND [OPTION]... [TARGET]...\n\
         \n  {t} check TARGET...{paths}   the type check of chapter {} that needs the type: the hard rules of the text\n\
         \x20                       and the checks of content (the field definition the core checks itself)\n\
         \x20 {t} label TARGET...   the readable name suggested for each (6.2); a draft's tag is its short name\n\
         \x20 {t} schema           the field definition of {prefix} (JSON Schema), on standard output\n\
         \x20 {t} template         the files of an empty draft of {prefix}, on standard output\n\
         \x20 {t} -V               the version, and the version of TOA it implements\n\
         {}\nGlobal options as for toa: -C DIR, -w, --no-workspace, --offline, --allow-host, -y, --tool-timeout, --json, --git.",
        chapter(prefix),
        if prefix=="lay" {crate::layout::USAGE} else {crate::runs::usage_lines(prefix)}
    )
}

fn chapter(prefix: &str) -> &'static str {
    match prefix {
        "ifc" => "12",
        "ckt" => "13",
        "tbn" => "14",
        "tpl" => "15",
        "evd" => "16",
        "adp" => "17",
        "doc" => "18",
        "lib" => "19",
        "lay" => "20",
        _ => "?",
    }
}

fn options(prefix: &str, sub: &str) -> Option<&'static [Opt]> {
    const FIX: &[Opt] = &[args::flag(None, "fix")];
    Some(match sub {
        // B55: the statistics of a Monte Carlo record written into its draft
        "check" if prefix == "evd" => FIX,
        "check" if matches!(prefix, "ckt" | "ifc") => {
            const PATHS: &[Opt] = &[args::value(None, "rnl-path")];
            PATHS
        }
        "check" if prefix == "lay" => {
            const MOUNT: &[Opt] = &[args::value(None, "mount")];
            MOUNT
        }
        "check" | "label" | "schema" | "template" => &[],
        _ if prefix == "lay" => return crate::layout::options(sub),
        _ => return crate::runs::options(prefix, sub),
    })
}

/// The objects on this machine, for the type checks: found as 2.4 says; with the files of them
/// that were there and not read (a link, not a plain file, too large), to be said.
pub(crate) struct Lookup(
    RefCell<toa_repo::find::Finder>,
    RefCell<Vec<(String, String)>>,
    Option<crate::layout::External>,
    std::collections::BTreeMap<String, PathBuf>,
);

impl Lookup {
    pub(crate) fn new(finder: toa_repo::find::Finder) -> Lookup {
        Lookup(RefCell::new(finder), RefCell::new(Vec::new()), None, Default::default())
    }

    // Only make siblings of an explicitly used object available for its nested uses.
    fn external_slot(&self, slot: &str) -> Option<&PathBuf> {
        let dir = self.3.get(slot)?;
        if crate::layout::mount_object(dir).is_some() {
            self.0.borrow_mut().look_first(toa_repo::find::parent_of(dir));
        }
        Some(dir)
    }

    pub(crate) fn dir(&self, n: &str) -> Option<PathBuf> {
        self.0.borrow_mut().find(n)
    }

    /// A file of a named object or draft, never through a link (code review E8): `None` when it
    /// is not there, and when it is there and is not read, which is kept to be said.
    fn read(&self, n: &str, rel: &str, max: u64) -> Option<Vec<u8>> {
        let d = self.dir(n)?;
        match toa_repo::fs::read_member(&d, rel, max) {
            Ok(b) => b,
            Err(e) => {
                self.1.borrow_mut().push((format!("{n}/{rel}"), slashed(&e.to_string())));
                None
            }
        }
    }

    /// The files not read since the last time, each with why.
    fn not_read(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *self.1.borrow_mut())
    }
}

impl toa_types::Lookup for Lookup {
    fn lay_mount(&self, slot: &str) -> Option<(Option<String>, String)> {
        let dir = self.external_slot(slot)?;
        let object = crate::layout::mount_object(dir);
        let root = if object.is_some() { dir.join("src") } else { dir.clone() };
        Some((object.map(str::to_owned), root.canonicalize().ok()?.to_str()?.to_owned()))
    }
    fn lay_mounted_file(&self, slot: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(dir) = self.3.get(slot) else { return Ok(None) };
        crate::layout::source_file(dir, slot, path)
    }

    fn lay_source_root(&self, name: Option<&str>) -> Option<String> {
        let dir = match name {
            Some(name) => self.dir(name)?,
            None => self.2.as_ref()?.dir.clone(),
        };
        dir.join("src").canonicalize().ok()?.to_str().map(str::to_owned)
    }

    fn lay_source_file(&self, name: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(dir) = self.dir(name) else { return Ok(None) };
        crate::layout::source_file(&dir, name, path)
    }

    fn lay_external_file(
        &self,
        owner: Option<&str>,
        dependency: &str,
        path: Option<&str>,
    ) -> Result<Option<toa_types::lay::ExternalFile>, String> {
        let Some(external) = &self.2 else { return Ok(None) };
        external.read(self, owner, dependency, path)
    }
    fn manifest(&self, n: &str) -> Option<Node> {
        manifest::parse(&self.read(n, tree::MANIFEST, manifest::MAX_BYTES as u64)?).ok()
    }

    fn type_file(&self, n: &str) -> Option<Node> {
        let tf = tree::type_file(name::prefix_of(n)?);
        manifest::parse_as(&self.read(n, &tf, manifest::MAX_BYTES as u64)?, &tf).ok()
    }

    fn file(&self, n: &str, path: &str) -> Option<Vec<u8>> {
        self.read(n, path, u64::MAX)
    }
}

/// The `main` of `toa-<prefix>`.
pub fn main(prefix: &'static str) -> ExitCode {
    crate::out::guarded(|| run(prefix))
}

fn run(prefix: &'static str) -> ExitCode {
    global::catch_interrupt();
    let me = tool_name(prefix);
    let mut all: Vec<String> = std::env::args().skip(1).collect();
    crate::out::set_json(all.iter().take_while(|a| *a != "--").any(|a| a == "--json"));
    let Some(at) = args::command_at(&all) else {
        let p = match args::parse(&me, &all, &[]) {
            Ok(p) => p,
            Err(m) => return usage_error(&me, &m),
        };
        if p.has("version") {
            return version(prefix, p.has("json"));
        }
        if all.is_empty() || p.has("help") {
            crate::outln!("{}", usage_text(prefix));
            return ExitCode::SUCCESS;
        }
        return usage_error(&me, &format!("no command: {me} --help lists them"));
    };
    let sub = all.remove(at);
    let Some(opts) = options(prefix, &sub) else {
        return usage_error(&me, &format!("unknown command '{sub}'"));
    };
    let p = match args::parse(&format!("{me} {sub}"), &all, opts) {
        Ok(p) => p,
        Err(m) => return usage_error(&me, &m),
    };
    if p.has("help") {
        crate::outln!("{}", usage_text(prefix));
        return ExitCode::SUCCESS;
    }
    if p.has("version") {
        return version(prefix, p.has("json"));
    }
    let g = match Global::of(&p) {
        Ok(g) => g,
        Err(m) => return usage_error(&me, &m),
    };
    if prefix != "lay" || sub != "export" {
        if let Err(m) = g.workspace() {
            return usage_error(&me, &m);
        }
    }
    let mut out = Out::new(g.json);
    out.tool = Some(me.clone());
    let code = match sub.as_str() {
        "schema" => schema(&out, prefix, &p),
        "template" => template(&out, prefix, &p),
        "label" => label(&mut out, prefix, &p, &g),
        "check" => check(&mut out, prefix, &p, &g),
        _ if prefix == "lay" => crate::layout::run(&mut out, &sub, &p, &g),
        _ => crate::runs::run(&mut out, prefix, &sub, &p, &g),
    };
    // as toa does: the locks of this run given up before it ends (gemini-r2)
    toa_repo::tmp::release_all();
    match code {
        Some(c) => c,
        None => out.finish(),
    }
}

fn version(prefix: &str, json: bool) -> ExitCode {
    let v = env!("CARGO_PKG_VERSION");
    let toa = toa_repo::tools::TOA_VERSION;
    if json {
        crate::outln!("{}", json!({"kind": "version", "name": tool_name(prefix), "version": v, "toa": toa}));
        crate::out::done_line();
    } else {
        crate::outln!("{} {v} (TOA {toa})", tool_name(prefix));
    }
    ExitCode::SUCCESS
}

fn schema(out: &Out, prefix: &str, p: &Parsed) -> Option<ExitCode> {
    if !p.pos.is_empty() {
        return Some(usage_error(&tool_name(prefix), "schema takes no arguments"));
    }
    let text = toa_types::definition_text(prefix);
    let j: serde_json::Value = text.and_then(|t| serde_json::from_str(t).ok()).unwrap_or(serde_json::Value::Null);
    if out.json {
        out.record("schema", json!({"prefix": prefix, "schema": j}));
    } else {
        match text {
            Some(t) => crate::out_raw!("{t}"),
            None => eprintln!("{}: the type {prefix} has no type file, and so no field definition", tool_name(prefix)),
        }
    }
    None
}

fn template(out: &Out, prefix: &str, p: &Parsed) -> Option<ExitCode> {
    if !p.pos.is_empty() {
        return Some(usage_error(&tool_name(prefix), "template takes no arguments"));
    }
    for (path, content) in toa_types::templates::files(prefix).unwrap_or_default() {
        if out.json {
            out.record("file", json!({"path": path, "content": content}));
        } else {
            crate::outln!("== {path}");
            crate::out_raw!("{content}");
        }
    }
    None
}

/// The UTC time now as `YYYYMMDDTHHMMZ` (16.7). No environment variable sets it: the tool reads
/// none of its own (docs/toa-commands.md 9).
fn utc_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}Z", rem / 3600, (rem % 3600) / 60)
}

/// The objects and drafts given, as directories, those given by name found as 2.4 says; and
/// what finds the objects they name.
fn targets(out: &mut Out, prefix: &str, p: &Parsed, g: &Global) -> Result<(Vec<PathBuf>, Lookup), ExitCode> {
    let me = tool_name(prefix);
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for a in &p.pos {
        let d = PathBuf::from(a);
        let leaf = d.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if d.is_dir() && (name::is_object_name(&leaf) || name::is_draft_name(&leaf)) {
            if name::prefix_of(&leaf) != Some(prefix) {
                return Err(usage_error(&me, &format!("{a} is not of the type {prefix}")));
            }
            dirs.push(d);
        } else if name::is_object_name(a) && name::prefix_of(a) == Some(prefix) {
            names.push(a.clone());
        } else {
            return Err(usage_error(&me, &format!("{a} is not an object or draft of the type {prefix}")));
        }
    }
    let direct: Vec<PathBuf> = dirs.iter().map(|d| toa_repo::find::parent_of(d)).collect();
    let finder = g.finder(direct).map_err(|m| usage_error(&me, &m))?;
    let lookup = Lookup::new(finder);
    for n in names {
        match lookup.dir(&n) {
            Some(d) => dirs.push(d),
            None => out.incomplete(format!("{n} is not on this machine: fetch it first (toa fetch {n})")),
        }
    }
    Ok((dirs, lookup))
}

/// `label TARGET...`: the readable name the type specification suggests (6.2), for each target
/// it can be made for. The short name the specifications ask of the user is a draft's tag; an
/// object has none, so only names without one are made for it.
fn label(out: &mut Out, prefix: &str, p: &Parsed, g: &Global) -> Option<ExitCode> {
    if p.pos.is_empty() {
        return Some(usage_error(&tool_name(prefix), "label takes objects or drafts: names or directories"));
    }
    let (dirs, lookup) = match targets(out, prefix, p, g) {
        Ok(x) => x,
        Err(c) => return Some(c),
    };
    let stamp = utc_stamp();
    for d in dirs {
        let n = d.file_name().and_then(|x| x.to_str()).unwrap_or("").to_string();
        let Some(m) = std::fs::read(d.join(tree::MANIFEST)).ok().and_then(|b| manifest::parse(&b).ok()) else {
            continue;
        };
        let tf = tree::type_file(prefix);
        let t = std::fs::read(d.join(&tf)).ok().and_then(|b| manifest::parse_as(&b, &tf).ok());
        let h = std::fs::read(d.join(tree::HISTORY)).ok().and_then(|b| toa_core::history::read(&b).ok());
        let short = n.split_once("_draft-").map(|(_, t)| t.to_string());
        let gen = toa_types::readable::generation(h.as_ref());
        if let Some(l) =
            toa_types::readable::label(prefix, &m, t.as_ref(), short.as_deref(), gen, Some(&stamp), &lookup)
        {
            out.line("label", json!({"object": n, "label": l}), format!("{n}: {l}"));
        }
    }
    None
}

/// One draft and the exact inputs used to compute its proposed replacement.
struct StatisticsEdit {
    dir: PathBuf,
    text: Vec<u8>,
    samples: Vec<u8>,
    new: Vec<u8>,
    fixed: Vec<toa_types::evd::Fixed>,
}

fn draft_path(dir: &std::path::Path) -> std::io::Result<PathBuf> {
    let dir = std::path::absolute(dir)?;
    toa_repo::fs::check_real_dir(&dir)?;
    Ok(dir)
}

fn statistics_inputs(dir: &std::path::Path) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let dir = draft_path(dir)?;
    toa_repo::fs::check_real_dir(&dir.join("evidence"))?;
    let text = toa_repo::fs::read_plain(&dir.join("evd.yaml"), toa_core::manifest::MAX_BYTES as u64)?;
    let samples = toa_repo::fs::read_plain(&dir.join(toa_types::mc::SAMPLES), u64::MAX)?;
    Ok((text, samples))
}

fn plan_statistics(dir: PathBuf, lookup: &Lookup) -> Result<StatisticsEdit, String> {
    let (text, samples) = statistics_inputs(&dir).map_err(|e| e.to_string())?;
    lookup.0.borrow_mut().look_first(toa_repo::find::parent_of(&dir));
    // the metrics of the testbench, when it is here: the columns samples.csv must have
    let ids: Option<Vec<String>> = manifest::parse_as(&text, "evd.yaml")
        .ok()
        .and_then(|t| t.get("tbn").and_then(Node::as_str).map(String::from))
        .and_then(|tbn| toa_types::Lookup::type_file(lookup, &tbn))
        .map(|ty| {
            ty.get("metrics")
                .and_then(Node::as_seq)
                .unwrap_or(&[])
                .iter()
                .filter_map(|m| m.get("id").and_then(Node::as_str).map(str::to_string))
                .collect()
        });
    let (new, fixed) = toa_types::evd::fix_statistics(&text, &samples, ids.as_deref())?;
    Ok(StatisticsEdit { dir, text, samples, new, fixed })
}

fn fix_statistics(out: &mut Out, dirs: &[PathBuf], lookup: &Lookup) {
    use std::fs;
    use toa_repo::tmp::TempDir;

    let preflight = || -> Result<_, String> {
        let mut seen = std::collections::BTreeSet::new();
        let mut edits = Vec::new();
        for dir in dirs {
            let error_at = |e| format!("{}: {e}", dir.display());
            let path = draft_path(dir).map_err(error_at)?;
            // Use the resolved path only to identify repeated inputs. Read and write through the given path.
            let key = fs::canonicalize(&path).map_err(error_at)?;
            if !seen.insert(key) {
                continue;
            }
            let edit = plan_statistics(path, lookup).map_err(|e| format!("{}: {e}", dir.display()))?;
            edits.push(edit);
        }
        let staged = edits
            .iter()
            .map(|edit| -> std::io::Result<_> {
                if edit.fixed.is_empty() {
                    return Ok(None);
                }
                draft_path(&edit.dir)?;
                let tmp = TempDir::new_in(&edit.dir)?;
                fs::write(tmp.path().join("new"), &edit.new)?;
                fs::write(tmp.path().join("old"), &edit.text)?;
                Ok(Some(tmp))
            })
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|e| format!("cannot stage the batch: {e}"))?;
        for edit in &edits {
            edit.confirm()?;
        }
        Ok((edits, staged))
    };
    let (edits, staged) = match preflight() {
        Ok(plan) => plan,
        Err(e) => {
            out.incomplete(format!("not fixed, nothing written: {e}"));
            return;
        }
    };
    let mut written: Vec<(&StatisticsEdit, &TempDir)> = Vec::new();
    for (edit, tmp) in edits.iter().zip(&staged) {
        let Some(tmp) = tmp else { continue };
        let result = edit.confirm().and_then(|()| {
            if toa_repo::interrupted() {
                return Err("--fix interrupted".into());
            }
            fs::rename(tmp.path().join("new"), edit.dir.join("evd.yaml"))
                .map_err(|e| format!("{}: evd.yaml could not be written: {e}", edit.dir.display()))
        });
        if let Err(e) = result {
            out.incomplete(e);
            for (earlier, stage) in written.into_iter().rev() {
                let at = earlier.dir.join("evd.yaml");
                let restore = draft_path(&earlier.dir)
                    .and_then(|_| toa_repo::fs::read_plain(&at, toa_core::manifest::MAX_BYTES as u64))
                    .and_then(|now| {
                        if now == earlier.new {
                            fs::rename(stage.path().join("old"), &at)
                        } else {
                            Err(std::io::Error::other("evd.yaml changed after it was written"))
                        }
                    });
                if let Err(e) = restore {
                    out.incomplete(format!("{}: could not restore evd.yaml: {e}", earlier.dir.display()));
                }
            }
            return;
        }
        written.push((edit, tmp));
    }
    for edit in &edits {
        edit.report(out);
    }
}

impl StatisticsEdit {
    fn confirm(&self) -> Result<(), String> {
        let (text, samples) = statistics_inputs(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        if text != self.text || samples != self.samples {
            return Err(format!("{}: evd.yaml or samples.csv changed during --fix", self.dir.display()));
        }
        Ok(())
    }

    fn report(&self, out: &mut Out) {
        let n = self.dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let fixed = &self.fixed;
        let changes: Vec<serde_json::Value> =
            fixed.iter().map(|f| json!({"metric": f.metric, "field": f.field, "from": f.from, "to": f.to})).collect();
        if fixed.is_empty() {
            out.line(
                "fixed",
                json!({"object": n, "changes": changes}),
                format!("{n}: nothing to fix: the statistics are as samples.csv gives them"),
            );
            return;
        }
        let lines: Vec<String> = fixed
            .iter()
            .map(|f| {
                format!(
                    "{n}: metrics/{}/{}: {} -> {}",
                    f.metric,
                    f.field,
                    f.from.as_deref().unwrap_or("(none)"),
                    f.to.as_deref().unwrap_or("(taken out)")
                )
            })
            .collect();
        out.line("fixed", json!({"object": n, "changes": changes}), lines.join("\n"));
    }
}

fn layout_roots(lookup: &Lookup, root: PathBuf, layout: &Node) -> toa_repo::tools::CheckRoots {
    use toa_types::Lookup as _;
    let mut graph = toa_repo::tools::CheckRoots::default();
    graph.paths.insert("workspace".into(), root.canonicalize().unwrap_or(root));
    let mut pending = vec![("workspace".to_string(), None::<String>, layout.clone())];
    while let Some((caller, owner, metadata)) = pending.pop() {
        for (key, value) in metadata.get("uses").and_then(Node::as_map).unwrap_or_default() {
            let slot = &key.text;
            let mounted = if value.as_str() == Some("external") { lookup.external_slot(slot) } else { None };
            let binding = match value.as_str() {
                Some("external") => mounted.and_then(|d| crate::layout::mount_object(d)).or(Some("external")),
                other => other,
            };
            let path = match binding {
                _ if slot == "workspace" => None,
                Some("external") => mounted.cloned(),
                Some(id) if name::prefix_of(id) == Some("lay") => lookup.dir(id).map(|d| d.join("src")),
                _ => value
                    .get("file")
                    .and_then(Node::as_str)
                    .and_then(|f| lookup.2.as_ref()?.mount(lookup, owner.as_deref(), f)),
            };
            let Some(dir) = path.filter(|d| toa_repo::fs::is_real_dir(d)) else {
                graph.missing.insert((caller.clone(), slot.clone()));
                continue;
            };
            let mut id = slot.clone();
            if caller != "workspace" {
                let mut index = graph.paths.len();
                loop {
                    id = format!("nested_{index}");
                    if !graph.paths.contains_key(&id) {
                        break;
                    }
                    index += 1;
                }
            }
            let physical = dir.canonicalize().unwrap_or(dir);
            let existing = graph.paths.iter().find(|(_, p)| **p == physical).map(|(id, _)| id.clone());
            graph
                .mounts
                .entry(caller.clone())
                .or_default()
                .insert(slot.clone(), existing.clone().unwrap_or_else(|| id.clone()));
            if existing.is_some() {
                continue;
            }
            graph.paths.insert(id.clone(), physical);
            if let Some(object) = binding.filter(|n| name::prefix_of(n) == Some("lay")) {
                if let Some(child) = lookup.type_file(object) {
                    pending.push((id, Some(object.into()), child));
                }
            }
        }
    }
    graph
}

fn check_layout_sources<'a>(
    out: &mut Out,
    shown: &str,
    sources: impl Iterator<Item = &'a str>,
    mut check: impl FnMut(&str) -> Result<Option<String>, String>,
) {
    for rel in sources {
        match check(rel) {
            Ok(None) => {}
            Ok(Some(problem)) => out.problem(&Problem::content("E_LAYOUT", "20", format!("{shown}/{rel}"), problem)),
            Err(why) => out.unchecked(format!("{shown}/{rel}: Laylark 0.2 static check"), why),
        }
    }
}

#[test]
fn unchecked_layout_module_does_not_hide_later_errors() {
    let mut out = Out::new(false);
    check_layout_sources(&mut out, "design", ["src/a.lyk", "src/b.lyk"].into_iter(), |rel| {
        if rel == "src/a.lyk" {
            Err("E4-9: unmounted slot pdk".into())
        } else {
            Ok(Some("E3-1: undefined name".into()))
        }
    });
    assert_eq!(out.errors(), 1);
}

/// `check TARGET...`: the type check of the type's chapter that needs the type (5.1). Only
/// reads; with `--fix` (toa-evd), writes the statistics into a draft first.
fn check(out: &mut Out, prefix: &str, p: &Parsed, g: &Global) -> Option<ExitCode> {
    let me = tool_name(prefix);
    if p.pos.is_empty() {
        return Some(usage_error(&me, "check takes objects or drafts: names or directories"));
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let fix = p.has("fix");
    for a in &p.pos {
        let d = PathBuf::from(a);
        let leaf = d.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        // --fix writes into a draft; an object is what it is, never changed (B55)
        if fix && !(name::is_draft_name(&leaf) && draft_path(&d).is_ok()) {
            return Some(usage_error(
                &me,
                &format!("--fix writes into a draft only, by its directory: {a} is not one"),
            ));
        }
        if d.is_dir() && (name::is_object_name(&leaf) || name::is_draft_name(&leaf)) {
            if name::prefix_of(&leaf) != Some(prefix) {
                return Some(usage_error(&me, &format!("{a} is not of the type {prefix}")));
            }
            dirs.push(d);
        } else if name::is_object_name(a) && name::prefix_of(a) == Some(prefix) {
            names.push(a.clone());
        } else {
            return Some(usage_error(&me, &format!("{a} is not an object or draft of the type {prefix}")));
        }
    }
    let direct: Vec<PathBuf> = dirs.iter().map(|d| toa_repo::find::parent_of(d)).collect();
    let finder = match g.finder(direct) {
        Ok(f) => f,
        Err(m) => return Some(usage_error(&me, &m)),
    };
    let mut lookup = Lookup::new(finder);
    lookup.3 = match crate::layout::check_mounts(p, &mut lookup.0.borrow_mut()) {
        Ok(m) => m,
        Err(e) => return Some(usage_error(&me, &e)),
    };
    for n in names {
        match lookup.dir(&n) {
            Some(d) => dirs.push(d),
            None => out.incomplete(format!("{n} is not on this machine: fetch it first (toa fetch {n})")),
        }
    }
    if fix {
        crate::global::writing();
        fix_statistics(out, &dirs, &lookup);
    }
    let tools = g.tools();
    for d in dirs {
        lookup.0.borrow_mut().look_first(toa_repo::find::parent_of(&d));
        let shown = slashed(&d.to_string_lossy());
        let n = d.file_name().and_then(|x| x.to_str()).unwrap_or("").to_string();
        let c = match toa_repo::fs::read_dir(&d) {
            Ok(c) => c,
            Err(e) => {
                out.incomplete(format!("{shown}: {e}"));
                continue;
            }
        };
        let Some(m) = c.files.iter().find(|(f, _)| f == tree::MANIFEST).and_then(|(_, b)| manifest::parse(b).ok())
        else {
            out.incomplete(format!("{shown}: its toa.yaml cannot be read"));
            continue;
        };
        let tf = toa_repo::fs::type_file(prefix, &c.files);
        let o = toa_types::Object { manifest: &m, type_file: tf.as_ref(), files: &c.files };
        // a sealed object is read as readers read it: fields of its type file this tool does
        // not know are let pass (3.2.4, 6.4 item 4); a draft is checked for sealing
        let sealed = toa_core::name::is_object_name(&n);
        // run on its own, the tool checks by the field definition too, as the core does at
        // sealing (5.1): the hard rules written there; draft names stand where drafts may
        let what = if sealed { toa_types::Checked::Object } else { toa_types::Checked::Draft };
        if prefix == "lay" {
            lookup.2 = Some(crate::layout::External::new(&d, &n, &m, g, out));
            for (item, why) in toa_types::lay_unchecked(&o, &lookup) {
                out.unchecked(item, why);
            }
            if let Some(layout) = tf.as_ref().filter(|t| t.get("kind").and_then(Node::as_str) == Some("laylark")) {
                let roots = layout_roots(&lookup, d.join("src"), layout);
                let mut sources = c
                    .files
                    .iter()
                    .map(|(rel, _)| rel.as_str())
                    .filter(|rel| rel.starts_with("src/") && rel.ends_with(".lyk"))
                    .peekable();
                if sources.peek().is_some() {
                    match tools.laylark_checker() {
                        Err(why) => out.unchecked(format!("{shown}: Laylark 0.2 static check"), why),
                        Ok(checker) => {
                            check_layout_sources(out, &shown, sources, |rel| checker.check(&d.join(rel), &roots))
                        }
                    }
                }
            }
        }
        let mut ps: Vec<Problem> = toa_types::check(prefix, &o, &lookup, what)
            .into_iter()
            .map(|mut x| {
                x.path = if x.path.is_empty() { shown.clone() } else { format!("{shown}/{}", x.path) };
                x.more.object = Some(n.clone());
                x.more.tool = Some(me.clone());
                x
            })
            .collect();
        crate::out::one_for_statistics(&mut ps);
        ps.retain(|problem| {
            if problem.code == "W_SUBCKT_PORTS" {
                out.unchecked(&problem.path, &problem.message);
                false
            } else {
                true
            }
        });
        out.problems(&ps);
        // a file of what it names that is there and was not read: what needs it was not checked
        for (f, why) in lookup.not_read() {
            out.unchecked(format!("{n}: what needs {f}"), why);
        }
        // what it names that is not here: the checks that need it were not made, said so
        for x in toa_core::object::dependencies(&m).objects() {
            if lookup.dir(&x).is_none() {
                out.unchecked(format!("{n}: what needs {x}"), format!("{x} is not on this machine (toa fetch {x})"));
            }
        }
        // a netlist not in UTF-8 is not read: what it includes, defines and instantiates is not
        // checked, said so
        if prefix == "ckt" || prefix == "tbn" {
            for (f, b) in &c.files {
                let ext = f.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
                let netlist = matches!(
                    ext.as_str(),
                    "scs" | "sp" | "spi" | "spice" | "cir" | "ckt" | "net" | "inc" | "va" | "vams" | "lib"
                );
                if netlist && std::str::from_utf8(b).is_err() {
                    out.unchecked(
                        format!("{n}: {f}"),
                        format!("{f} is not UTF-8: what it includes and defines is not read"),
                    );
                }
            }
        }
        if prefix == "ckt" {
            read_with_rnl(out, &tools, &d, &n, tf.as_ref(), &c.files, &lookup);
        }
        if prefix == "ifc" && c.files.iter().any(|(f, _)| f == "symbol.rnl") {
            read_symbol(out, &tools, &d, &n, &c.files);
        }
    }
    None
}

/// The symbol of a module definition read by `rnl` (4.2): its errors are content checks. No `rnl`,
/// or an `rnl` older than 0.6.5: written into `unchecked`.
fn read_symbol(
    out: &mut Out,
    tools: &toa_repo::tools::Tools,
    dir: &std::path::Path,
    n: &str,
    files: &[(String, Vec<u8>)],
) {
    let what = format!("{n}: symbol.rnl read by RNL (12.4)");
    match tools.rnl_read("symbol.rnl", files, &[]) {
        Err(toa_repo::tools::RnlError::Unavailable(why)) => out.unchecked(what, why),
        // rnl is here and did not read it: the check was not made, and nothing lets that pass
        Err(toa_repo::tools::RnlError::Failed(why)) => out.incomplete(format!("{what}: {why}")),
        Ok(ds) => {
            let shown = slashed(&dir.to_string_lossy());
            for d in ds.into_iter().filter(|d| d.severity == "error") {
                let mut x = Problem::error(
                    "E_IFC_RNL",
                    "12.4",
                    format!("{shown}/symbol.rnl"),
                    format!("RNL reads it so: {} {}", d.code, d.message),
                );
                x.forceable = true;
                x.more.line = d.line;
                x.more.object = Some(n.to_string());
                x.more.tool = Some(tool_name("ifc"));
                out.problem(&x);
            }
        }
    }
}

/// 13.4 item 8: the netlists that hold RNL records, read by `rnl` (5.2), with the symbols of the
/// module definitions as the packages of their names (12.3): its errors are content checks. No
/// `rnl`, or an `rnl` older than 0.6.5: written into `unchecked`.
fn read_with_rnl(
    out: &mut Out,
    tools: &toa_repo::tools::Tools,
    dir: &std::path::Path,
    n: &str,
    tf: Option<&Node>,
    files: &[(String, Vec<u8>)],
    lookup: &Lookup,
) {
    let Some(t) = tf else { return };
    if !files.iter().any(|(_, b)| b.windows(4).any(|w| w == b"@RNL")) {
        return;
    }
    if let Err(err) = tools.rnl_available() {
        let what = format!("{n}: the netlists read by RNL (13.4 item 8)");
        match err {
            toa_repo::tools::RnlError::Unavailable(why) => out.unchecked(what, why),
            toa_repo::tools::RnlError::Failed(why) => out.incomplete(format!("{what}: {why}")),
        }
        return;
    }
    // the symbols: of this circuit's module definition, and of those of the circuits it uses
    let mut ifcs: Vec<String> = t.get("ifc").and_then(Node::as_str).map(str::to_string).into_iter().collect();
    for (_, c) in t.get("uses").and_then(Node::as_map).unwrap_or(&[]) {
        if let Some(i) = c
            .as_str()
            .and_then(|c| toa_types::Lookup::type_file(lookup, c))
            .and_then(|y| y.get("ifc").and_then(Node::as_str).map(str::to_string))
        {
            ifcs.push(i);
        }
    }
    let packages: Vec<_> = ifcs
        .iter()
        .filter_map(|i| lookup.dir(i))
        .filter(|d| toa_repo::fs::is_real_dir(d) && toa_repo::fs::is_real_file(&d.join("symbol.rnl")))
        .filter_map(|d| toa_repo::fs::read_dir(&d).ok())
        .collect();
    let me = tool_name("ckt");
    let shown = slashed(&dir.to_string_lossy());
    for root in t.get("files").and_then(|f| f.get("netlist")).and_then(Node::as_seq).unwrap_or(&[]) {
        let Some(root) = root.as_str() else { continue };
        if toa_types::netlist::lang(root) == toa_types::netlist::Lang::VerilogA {
            continue;
        }
        // only a file of the object, by a path inside it, and given whole, so that it is never
        // read as an option (chapter 11)
        if toa_core::tree::rel_path_problem(root).is_some() || !files.iter().any(|(f, _)| f == root) {
            out.unchecked(format!("{n}: {root} read by RNL (13.4 item 8)"), "not a file of the object");
            continue;
        }
        match tools.rnl_read(root, files, &packages) {
            Err(toa_repo::tools::RnlError::Unavailable(why)) => {
                out.unchecked(format!("{n}: {root} read by RNL (13.4 item 8)"), why);
            }
            Err(toa_repo::tools::RnlError::Failed(why)) => {
                out.incomplete(format!("{n}: {root} read by RNL (13.4 item 8): {why}"));
            }
            Ok(ds) => {
                for d in ds.into_iter().filter(|d| d.severity == "error") {
                    let leaf =
                        std::path::Path::new(&d.file).file_name().and_then(|x| x.to_str()).unwrap_or(root).to_string();
                    let mut x = Problem::error(
                        "E_CKT_RNL",
                        "13.4",
                        format!("{shown}/{}", if d.file.is_empty() { root.to_string() } else { leaf }),
                        format!("RNL reads it so: {} {}", d.code, d.message),
                    );
                    x.forceable = true;
                    x.more.line = d.line;
                    x.more.object = Some(n.to_string());
                    x.more.tool = Some(me.clone());
                    out.problem(&x);
                }
            }
        }
    }
}
