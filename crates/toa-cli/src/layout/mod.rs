//! Compile a local layout run, without invoking the evaluator or touching sources.
mod coverage;
mod gds;
mod inputs;
mod modules;
mod netlists;
mod preview;
mod registry;
mod sanitize;
mod spec;

use crate::{
    args::{value, Opt, Parsed},
    global::Global,
    out::Out,
};
use coverage::{Coverage, Origin};
pub(crate) use inputs::External;
use inputs::Inputs;
use registry::Registry;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use toa_core::{
    manifest::{self, Node},
    name, tree, Problem,
};
use toa_repo::rundir;

pub(crate) const USAGE: &str =
    "  toa-lay check TARGET... [--mount SLOT=LAY|DIR]...   fill declared external slots for this check only
  toa-lay assemble LAY [-o DIR] [-n] [--copy-netlists] [--require-locked-inputs] [--spec FILE.json]
    [--entry FILE:FUNC | --cell FILE:CELL --tech KEY|TARGET:FILE:CLASS --dbu UM --grid UM
      [--name STRNAME] [--args JSON] [--kwargs JSON] [--bind-netlist LOGICAL:SUBCKT]]
    [--mount [CALLER_ROOT:]SLOT=LAY|DIR]... [--override [CALLER_ROOT:]KEY=TARGET:FILE:CLASS]...
    [--raw-override CALLER_ROOT[:CALLER_FILE]:FROM_PATH:FROM_SYMBOL=TARGET:TO_PATH:TO_SYMBOL]...
    [--netlist LOGICAL=CKT|FILE]... [--gds-name ROOT=PATTERN:TEMPLATE]... [--gds-file RELPATH=LAY|FILE]...
  toa-lay export RUNDIR --mode mixed|web -o FILE [--map FILE] [-n]
  toa-lay export RUNDIR --mode embed --json [-n]
    Export a local layout run. Optional JSON map: {relative-file: HTTPS-URL or text}.
    Use -n to list virtual files without writing. See doc/lay-export.md.
  toa-lay sanitize LAY -o DRAFT_DIR [--redact-tech KEY]... [--strip-entries FILE]... [--drop-file DEP_FILE]...\n";
pub(crate) fn options(sub: &str) -> Option<&'static [Opt]> {
    const SANITIZE: &[Opt] =
        &[value(Some('o'), "out"), value(None, "redact-tech"), value(None, "strip-entries"), value(None, "drop-file")];
    match sub {
        "assemble" => Some(spec::OPTIONS),
        "export" => Some(preview::OPTIONS),
        "sanitize" => Some(SANITIZE),
        _ => None,
    }
}
pub(crate) fn run(out: &mut Out, sub: &str, p: &Parsed, g: &Global) -> Option<ExitCode> {
    let result = match sub {
        "sanitize" => sanitize::run(out, p, g),
        "export" => preview::run(out, p),
        _ => assemble(out, p, g, Assembly::Strict),
    };
    if let Err(e) = result {
        out.problem(&Problem::error("E_LAYOUT", "20", sub, e))
    }
    None
}
type Data = BTreeMap<String, Value>;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Assembly {
    Strict,
    Viewer,
}

struct Plan {
    assembly: Assembly,
    copy_netlists: bool,
    dir: PathBuf,
    config: Value,
    report: Value,
    files: Vec<(String, Vec<u8>)>,
}
fn pairs(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}
fn string(v: &Value) -> Result<&str, String> {
    v.as_str().ok_or_else(|| format!("expected a string, got {v}"))
}
// These strings are consumed as native filesystem paths. In particular, Windows
// verbatim paths require backslashes, including in their prefix.
fn json_path(path: &Path) -> Result<&str, String> {
    path.to_str().ok_or_else(|| format!("{}: path is not UTF-8", path.display()))
}

pub(crate) fn mount_object(path: &Path) -> Option<&str> {
    path.file_name()?.to_str().filter(|s| name::is_object_name(s) || name::is_draft_name(s))
}

pub(crate) fn check_mounts(
    p: &Parsed,
    finder: &mut toa_repo::find::Finder,
) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut mounts = BTreeMap::new();
    for raw in p.values("mount") {
        let (slot, target) = raw.split_once('=').ok_or("--mount expects SLOT=LAY|DIR")?;
        if slot == "workspace" || !modules::paths::slot_name(slot) || target.is_empty() || target.contains('=') {
            return Err(format!("invalid --mount {raw:?}, expected SLOT=LAY|DIR (workspace is reserved)"));
        }
        let path = Path::new(target);
        let dir = if mount_object(path) == Some(target) && !path.exists() {
            finder.find(target).ok_or_else(|| format!("--mount: missing object {target}"))?
        } else {
            path.to_owned()
        };
        if !toa_repo::fs::is_real_dir(&dir) {
            return Err(format!("--mount: expected a real directory at {target}"));
        }
        if let Some(id) = mount_object(&dir) {
            let valid = name::prefix_of(id) == Some("lay")
                && (name::is_draft_name(id)
                    || toa_repo::fs::verify_dir(&dir).is_ok_and(|v| !toa_core::problem::has_errors(&v.problems)))
                && toa_repo::fs::is_real_dir(&dir.join("src"))
                && toa_repo::fs::read_member(&dir, "lay.yaml", manifest::MAX_BYTES as u64)
                    .ok()
                    .flatten()
                    .and_then(|b| manifest::parse_as(&b, "lay.yaml").ok())
                    .is_some_and(|m| m.get("kind").and_then(Node::as_str) == Some("laylark"));
            if !valid {
                return Err(format!("--mount: expected a Laylark object at {target}"));
            }
        }
        let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
        if mounts.insert(slot.into(), dir).is_some() {
            return Err(format!("duplicate --mount slot {slot}"));
        }
    }
    Ok(mounts)
}

#[test]
fn check_mounts_resolve_distinct_slots_and_reject_duplicates() {
    let parse = |second: &str| {
        let args = ["--mount=first=.".to_owned(), format!("--mount={second}=.")];
        let p = crate::args::parse("check", &args, &[value(None, "mount")]).unwrap();
        check_mounts(&p, &mut toa_repo::find::Finder::default())
    };
    let mounts = parse("second").unwrap();
    assert_eq!(mounts.len(), 2);
    assert!(mounts.values().all(|path| path.is_absolute()));
    assert!(parse("first").unwrap_err().contains("duplicate"));
    assert!(parse("workspace").unwrap_err().contains("reserved"));
}

fn physical(p: &Path) -> Result<PathBuf, String> {
    p.canonicalize().map_err(|e| format!("{}: {e}", p.display()))
}
fn read(p: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}
fn safe(rel: &str) -> Result<(), String> {
    if let Some(why) = tree::rel_path_problem(rel) {
        return Err(format!("{rel}: {why}"));
    }
    if rel.split('/').any(|s| name::form(s) != name::Form::Other) {
        return Err(format!("object name in output path {rel}"));
    }
    Ok(())
}
fn destination(dir: &Path) -> Result<PathBuf, String> {
    let abs = std::path::absolute(dir).map_err(|e| e.to_string())?;
    for a in abs.ancestors() {
        if a.try_exists().map_err(|e| e.to_string())? {
            let p = physical(a)?.join(abs.strip_prefix(a).unwrap());
            if p.ancestors()
                .any(|d| d.file_name().and_then(|n| n.to_str()).is_some_and(|s| name::form(s) != name::Form::Other))
            {
                return Err("cannot write a layout run inside an object or draft".into());
            }
            return Ok(p);
        }
    }
    Err("cannot resolve output directory".into())
}
fn choose(plan: &mut Plan, entry: &str, d: &Value, spec: &Value) -> Result<Value, String> {
    if let Some(cell) = spec.get("single_cell") {
        plan.config["single_cell"] = cell.clone();
        plan.config["single_cell"]["root"] = json!(entry);
        return Ok(json!({}));
    }
    let entries = &d["entries"];
    let key = spec["entry"]
        .as_str()
        .or_else(|| {
            let mut keys = pairs(entries);
            let first = keys.next()?.0;
            keys.next().is_none().then_some(first)
        })
        .ok_or("select one --entry FILE:FUNC or --cell FILE:CELL")?;
    let selected = entries.get(key).ok_or_else(|| format!("unknown entry {key}"))?;
    let (file, func) = key.rsplit_once(':').ok_or("invalid entry")?;
    plan.report["entry"] = json!(key);
    plan.config["entry_root"] = json!(entry);
    plan.config["entry_file"] = json!(file);
    plan.config["entry_name"] = json!(func);
    Ok(selected["netlists"].clone())
}
fn assemble(out: &mut Out, p: &Parsed, g: &Global, assembly: Assembly) -> Result<(), String> {
    let [lay] = p.pos.as_slice() else { return Err("assemble takes one lay object or draft".into()) };
    let mut spec = spec::parse(p)?;
    let (mut db, entry) = Registry::load(g, lay, &mut spec)?;
    let draft = db.0.keys().any(|k| name::is_draft_name(k));
    let target =
        p.value("out").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("toa-runs").join(format!("layout-{entry}")));
    let prepared = rundir::prepare(&target, "layout")?;
    let mut plan = Plan {
        assembly,
        dir: destination(&target)?,
        copy_netlists: p.has("copy-netlists"),
        files: vec![],
        config: json!({"schema":"laylark.eval_config","schema_version":"0.2","roots":{}}),
        report: json!({"toa":"run/1","kind":"layout","draft":draft,"target":entry,"objects":db.0.keys().collect::<Vec<_>>(),"eval_config":"eval-config.json"}),
    };
    let data = db.register(&mut spec, &entry, &mut plan.config)?;
    let original = choose(&mut plan, &entry, &data[&entry], &spec)?;
    let mut inputs = Inputs::new(out, g, &db);
    if out.errors() > 0 {
        return Err("cannot read workspace".into());
    }
    netlists::prepare(&mut plan, &entry, &original, &spec["netlists"], &p.values("netlist"), &mut db, &mut inputs)?;
    let loaded =
        modules::resolve(assembly, &mut plan.config, &spec, &entry, &data, &mut |n, dep| inputs.private(n, dep))?;
    for (id, names) in pairs(&spec["gds_names"]) {
        if plan.config["roots"].get(id).is_none() {
            return Err(format!("unknown GDS naming root {id}"));
        }
        plan.config["roots"][id]["gds_names"] = names.clone();
    }
    for module in &loaded {
        for (dynamic, builtin) in [(module.dynamic_gds, "gds_file"), (module.dynamic_waiver, "waiver")] {
            if dynamic {
                out.unchecked(
                    format!("{}:{}", module.root, module.file),
                    format!("dynamic {builtin}: cannot enumerate all inputs statically"),
                );
            }
        }
    }
    inputs.secondary(&loaded, &plan.config, &data)?;
    gds::prepare(&mut plan, &loaded, &spec["gds_files"], &db, &data, &mut inputs)?;
    for (_, root) in pairs(&plan.config["roots"]) {
        if plan.dir.starts_with(physical(Path::new(string(&root["path"])?))?) {
            return Err("cannot write inside a source root".into());
        }
    }
    for k in ["roots", "load_overrides", "single_cell"] {
        if let Some(v) = plan.config.get(k) {
            plan.report[k] = v.clone()
        }
    }
    let coverage = inputs.coverage.finish();
    if p.has("require-locked-inputs") {
        for row in &coverage {
            if matches!(row["status"].as_str(), Some("draft" | "unlocked")) {
                let why = row["reason"].as_str().unwrap_or("draft");
                out.problem(&Problem::error(
                    "E_LAYOUT",
                    "20",
                    string(&row["path"])?,
                    format!("--require-locked-inputs: {why} input {row}"),
                ));
            }
        }
        for (what, why) in out.unchecked_items().to_owned() {
            out.problem(&Problem::error("E_LAYOUT", "20", what, format!("--require-locked-inputs: {why}")));
        }
        if out.errors() != 0 {
            return Ok(());
        }
    }
    plan.report["input_coverage"] = Value::Array(coverage);
    plan.report["verified_files"] = json!(inputs.records);
    plan.report["unlocked"] = json!(inputs.unlocked);
    let mut bytes = serde_json::to_vec_pretty(&plan.config).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    plan.files.push(("eval-config.json".into(), bytes));
    let mut written = vec![];
    for (rel, b) in &plan.files {
        safe(rel)?;
        written.push(json!({"path":rel,"sha256":rundir::sha256(b)}))
    }
    plan.report["written"] = json!(written);
    rundir::layout_preflight(&target, &prepared, &plan.files)?;
    let dry = p.has("dry-run");
    if draft {
        out.note("Draft layout for debugging only; seal drafts with toa seal for reproducibility.")
    }
    if !dry {
        crate::global::writing();
        #[cfg(not(target_os = "wasi"))]
        rundir::write(&target, &prepared, &plan.files, &plan.report)?;
        // The worker owns an empty in-memory run tree. WASI has no process
        // IDs or inter-process locks for the native atomic writer.
        #[cfg(target_os = "wasi")]
        {
            // The in-memory host accepts a deep mkdir even when its parents
            // are absent. Materialize each component for later read_member checks.
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            for (rel, b) in &plan.files {
                let mut file = target.clone();
                let mut parts = rel.split('/').peekable();
                while let Some(part) = parts.next() {
                    file.push(part);
                    if parts.peek().is_some() {
                        std::fs::create_dir_all(&file).map_err(|e| e.to_string())?;
                    }
                }
                std::fs::write(file, b).map_err(|e| e.to_string())?;
            }
            std::fs::write(target.join("toa-run.json"), plan.report.to_string()).map_err(|e| e.to_string())?;
        }
    }
    out.line(
        "layout",
        json!({"dir":rundir::shown(&target),"dry_run":dry,"run":plan.report}),
        format!("{}: {}layout run for {entry}", target.display(), if dry { "would prepare " } else { "prepared " }),
    );
    Ok(())
}

/// read_member guards every component against links. Also compare the actual
/// spellings, including on case-insensitive Windows and macOS volumes.
pub(crate) fn source_file(dir: &Path, name: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
    let missing = || format!("{name}/{path} is missing");
    let bytes = match toa_repo::fs::read_member(dir, path, u64::MAX) {
        Ok(None) => return Err(missing()),
        Ok(Some(b)) => b,
        Err(_) => return Ok(None),
    };
    let mut parent = dir.to_owned();
    for part in path.split('/') {
        let Ok(mut entries) = std::fs::read_dir(&parent) else { return Ok(None) };
        if !entries.any(|e| e.is_ok_and(|e| e.file_name() == part)) {
            return Err(missing());
        }
        parent.push(part);
    }
    Ok(Some(bytes))
}

pub(crate) fn handoff(
    target: String,
    run: String,
    mode: &str,
    entry: Option<&str>,
    g: &Global,
) -> Result<Value, String> {
    let mut args = vec![target, "--out".into(), run.clone()];
    if let Some(name) = entry {
        args.push(format!("--entry={name}"))
    }
    let p = crate::args::parse("assemble", &args, spec::OPTIONS)?;
    let mut out = Out::new(false);
    assemble(&mut out, &p, g, Assembly::Viewer)?;
    if mode == "config" {
        let dir = std::path::absolute(&run).map_err(|e| e.to_string())?;
        return Ok(json!({"eval_config": json_path(&dir.join("eval-config.json"))?, "run_dir": json_path(&dir)?}));
    }
    preview::handoff(&run, mode)
}
