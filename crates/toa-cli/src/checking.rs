//! `toa check LIBDIR [--base DIR] [--types] [--rules FILE]...` (docs/toa-commands.md 3.7, 6): the
//! library check by TOA's own rules, on a checkout; it reads no git. What only git can check is
//! said in `unchecked`; the CI of a library runs those lines of git (docs/toa-commands.md 7, item
//! 11).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::json;
use toa_core::problem::{Level, Problem};
use toa_core::{manifest, name, tree};
use toa_repo::library;
use toa_repo::rules::{self, Table};

use crate::args::Parsed;
use crate::global::Global;
use crate::out::{slashed, usage_error, Out};

fn usage(msg: &str) -> ExitCode {
    usage_error("toa", msg)
}

pub(crate) fn check(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    let [libdir] = p.pos.as_slice() else {
        return Some(usage("check takes one directory: a checkout of the library (toa check .)"));
    };
    let root = PathBuf::from(libdir);
    if !root.is_dir() {
        return Some(usage(&format!("{libdir} is not a directory")));
    }
    let base = p.value("base").map(PathBuf::from);
    if let Some(b) = &base {
        if !b.is_dir() {
            return Some(usage(&format!("--base {}: not a directory", b.display())));
        }
    }
    // the tables first: one that cannot be read means no check at all (6.2.5)
    let mut tables: Vec<Table> = Vec::new();
    for f in p.values("rules") {
        let bytes = match std::fs::read(&f) {
            Ok(b) => b,
            Err(e) => {
                return Some(usage(&format!("the rules table {f}: {e}; nothing was checked")));
            }
        };
        let leaf = Path::new(&f).file_name().and_then(|n| n.to_str()).unwrap_or(&f).to_string();
        match rules::read(&leaf, &bytes) {
            Ok(t) => tables.push(t),
            Err(m) => {
                return Some(usage(&format!("the rules table {f} cannot be read: {m}; nothing was checked (6.2.5)")));
            }
        }
    }
    let limits = library::Limits::default();
    // each directory read once, for the check and for what follows (gemini-16)
    let read = library::dir_listing(&root, &limits).and_then(|l| match &base {
        Some(b) => library::dir_listing(b, &limits)
            .map(|bl| (l, Some(bl)))
            .map_err(|e| format!("the base {}: {e}", b.display())),
        None => Ok((l, None)),
    });
    let (listing, base_listing) = match read {
        Ok(x) => x,
        Err(m) => {
            out.incomplete(m);
            return None;
        }
    };
    let (report, listing) = library::check_listed(&root, listing, base.as_deref().zip(base_listing.as_deref()));
    let mut problems = report.problems.clone();
    for (a, b) in &report.unchecked {
        out.unchecked(a.clone(), b.clone());
    }
    let mut missing_tools = BTreeSet::new();
    // --types (3.7): the field definitions, then the type tools; checks of content are warnings
    if p.has("types") {
        problems.extend(types(g, &root, &report).report(out, &mut missing_tools));
    }
    // the same files without a declared lineage (8.3): with a base, what it holds is earlier
    if let (Some(b), Some(bl)) = (&base, &base_listing) {
        let had: BTreeSet<String> = library::objects_of(bl);
        let mut found = toa_repo::same::Found::default();
        let read_new = |e: &toa_core::library::Listed, max: u64| library::read_in(&root, e, max);
        let order = |n: &str| Some(if had.contains(n) { 0 } else { 1 });
        toa_repo::same::read_listing(&listing, &read_new, "this library", &order, &mut found);
        let read_old = |e: &toa_core::library::Listed, max: u64| library::read_in(b, e, max);
        // the base is this library before: one library, its objects the earlier, so that an
        // object removed since still tells what came first
        toa_repo::same::read_listing(bl, &read_old, "this library", &|_| Some(0), &mut found);
        for h in toa_repo::same::hints(&found) {
            problems.push(h);
        }
    }
    // rules tables (6.3)
    let mut info = Vec::new();
    if !tables.is_empty() {
        let read = |e: &toa_core::library::Listed| {
            toa_repo::fs::read_plain(&root.join(&e.path), rules::MAX_FILE).map_err(|x| x.to_string())
        };
        let stream = |e: &toa_core::library::Listed| -> Result<Box<dyn std::io::BufRead>, String> {
            toa_repo::fs::open_plain(&root.join(&e.path))
                .map(|f| Box::new(std::io::BufReader::new(f)) as Box<dyn std::io::BufRead>)
                .map_err(|x| x.to_string())
        };
        let (changed, base_objects, before) = match (&base, &base_listing) {
            (Some(b), Some(bl)) => {
                let old: std::collections::BTreeMap<&str, &str> =
                    bl.iter().map(|e| (e.path.as_str(), e.id.as_str())).collect();
                let changed: BTreeSet<String> = listing
                    .iter()
                    .filter(|e| e.is_blob() && old.get(e.path.as_str()) != Some(&e.id.as_str()))
                    .map(|e| e.path.clone())
                    .collect();
                let objects = library::objects_of(bl);
                // the base checked as the checkout is, the type checks too when asked: only what
                // is new is raised (6.3)
                let mut then = Vec::new();
                let (r, _) = library::check_listed(b, bl.clone(), None);
                if p.has("types") {
                    then.extend(types(g, b, &r).report(out, &mut missing_tools));
                }
                then.extend(r.problems);
                let keys: BTreeSet<(String, String, String)> = then.iter().map(rules::key_of).collect();
                (Some(changed), Some(objects), Some(keys))
            }
            _ => (None, None, None),
        };
        let lib = rules::Library {
            listing: &listing,
            read: &read,
            stream: &stream,
            changed: changed.as_ref(),
            base_objects: base_objects.as_ref(),
        };
        for t in &tables {
            let (ps, unread) = rules::apply(t, &lib);
            problems.extend(ps);
            for (a, why) in unread {
                out.unchecked(a, why);
            }
            info.push(json!({"file": t.file, "title": t.title, "version": t.version, "rules": t.count()}));
        }
        rules::raise(&tables, &mut problems, before.as_ref());
        out.extra("rules", serde_json::Value::Array(info));
    }
    if p.has("types") {
        out.extra("missing_tools", json!(missing_tools));
    }
    out.problems(&problems);
    let errors = problems.iter().filter(|x| x.level == Level::Error).count();
    out.say(format!(
        "{} {}: {} object director{}{}",
        if errors == 0 { "ok  " } else { "FAIL" },
        slashed(libdir),
        report.objects,
        if report.objects == 1 { "y" } else { "ies" },
        base.as_ref().map(|b| format!(", against {}", slashed(&b.to_string_lossy()))).unwrap_or_default()
    ));
    None
}

#[derive(Default)]
struct TypeChecks {
    problems: Vec<Problem>,
    unchecked: Vec<(String, String)>,
    incomplete: Vec<String>,
    missing_tools: BTreeSet<String>,
}

impl TypeChecks {
    fn report(self, out: &mut Out, missing: &mut BTreeSet<String>) -> Vec<Problem> {
        for (what, why) in self.unchecked {
            out.unchecked(what, why);
        }
        for why in self.incomplete {
            out.incomplete(why);
        }
        missing.extend(self.missing_tools);
        self.problems
    }
}

/// `--types`: every object's type file by its field definition (hard rules: errors), then by its
/// type tool: the hard rules of the text are errors, the checks of content warnings (3.7).
fn types(g: &Global, root: &Path, report: &library::Report) -> TypeChecks {
    let mut checked = TypeChecks::default();
    let tools = g.tools();
    let mut by_prefix: std::collections::BTreeMap<String, Vec<PathBuf>> = std::collections::BTreeMap::new();
    for (n, paths) in &report.here {
        let prefix = name::prefix_of(n).unwrap_or("").to_string();
        let dir = root.join(&paths[0]);
        let tf = tree::type_file(&prefix);
        // read as plain files, never through a link, within the size a manifest has (3.2.3)
        let m = toa_repo::fs::read_plain(&dir.join(tree::MANIFEST), manifest::MAX_BYTES as u64)
            .ok()
            .and_then(|b| manifest::parse(&b).ok());
        if let (Some(m), Ok(b)) = (&m, toa_repo::fs::read_plain(&dir.join(&tf), manifest::MAX_BYTES as u64)) {
            if let Ok(t) = manifest::parse_as(&b, &tf) {
                // the objects of a library are read: fields their definitions do not know pass
                for mut x in toa_repo::seal::definition_problems(&prefix, &tools, m, &t, &paths[0], true) {
                    x.more.object = Some(n.clone());
                    checked.problems.push(x);
                }
                if let Err(why) = tools.schema(&prefix) {
                    checked.unchecked.push((format!("{n}: {tf} by its field definition"), why));
                }
            }
        }
        by_prefix.entry(prefix).or_default().push(dir);
    }
    let mut typed: Vec<Problem> = Vec::new();
    for (prefix, dirs) in by_prefix {
        let tool = toa_repo::tools::file_name(&prefix);
        match tools.check(&prefix, &[root.to_path_buf()], &dirs) {
            Err(why) if tools.locate(&prefix).is_none() => {
                if toa_types::is_known(&prefix) {
                    checked.missing_tools.insert(tool.clone());
                }
                checked.unchecked.push((format!("the type check of the objects of {prefix} by {tool}"), why));
            }
            Err(why) => checked.incomplete.push(format!("the type check by {tool}: {why}")),
            Ok(c) => {
                for mut x in c.problems {
                    if x.forceable && x.level == Level::Error {
                        x.level = Level::Warning;
                    }
                    if let Ok(rel) = Path::new(&x.path).strip_prefix(root) {
                        x.path = slashed(&rel.to_string_lossy());
                    }
                    typed.push(x);
                }
                // Identify the RNL dependency when rnl is missing or older than 0.6.5.
                if c.unchecked
                    .iter()
                    .any(|(_, why)| why == "rnl is not installed" || why.contains("rnl 0.6.5 or later"))
                    && matches!(tools.rnl_available(), Err(toa_repo::tools::RnlError::Unavailable(_)))
                {
                    checked.missing_tools.insert("rnl".to_string());
                }
                checked.unchecked.extend(c.unchecked);
                if let Some(why) = c.incomplete {
                    checked.incomplete.push(format!("the type check by {tool}: {why}"));
                }
            }
        }
    }
    // what the core said already by the field definition is said once
    checked.problems = crate::out::type_checked(std::mem::take(&mut checked.problems), typed);
    checked
}

/// `toa index [-o DIR] [--full] [--follow-includes]` (docs/toa-commands.md 3.8): the index of
/// every library the workspace includes, written into DIR (the current directory by default).
pub(crate) fn index(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    use std::io::IsTerminal;
    if !p.pos.is_empty() {
        return Some(usage("index takes no other arguments: the libraries are those of the workspace (-w)"));
    }
    let w = match g.workspace() {
        Ok(w) => w,
        Err(m) => return Some(usage(&m)),
    };
    if w.lists.is_empty() && w.dirs.is_empty() && w.libraries.is_empty() && w.addresses.is_empty() {
        return Some(usage("no workspace: no workspace.source.jsonl in the current directory, and no -w"));
    }
    let git = match g.open_git() {
        Ok(x) => x,
        Err(m) => {
            out.incomplete(m);
            return None;
        }
    };
    // a directory given with -w is a library; its own list is not read as a workspace list
    let dirs = w.library_dirs();
    let opts = toa_repo::index::Options {
        lists: w.lists,
        dirs,
        addresses: w.addresses.clone(),
        out: p.value("out").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")),
        full: p.has("full"),
        follow_includes: p.has("follow-includes"),
        offline: g.offline,
        allowed: g.hosts.iter().cloned().collect(),
        tool: format!("toa {}", env!("CARGO_PKG_VERSION")),
        store_in: std::env::temp_dir(),
        now: None,
    };
    let ask: Option<toa_repo::index::Ask> = if g.yes {
        Some(Box::new(|_: &str| true))
    } else if !g.json && std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        Some(Box::new(|host: &str| {
            eprint!("toa: connect to {host}? It is not in your own workspace. [y/N] ");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).is_ok() && matches!(line.trim(), "y" | "Y" | "yes")
        }))
    } else {
        None
    };
    crate::global::writing();
    let r = match toa_repo::index::build(git.as_ref(), &opts, ask) {
        Ok(r) => r,
        Err(m) => {
            out.incomplete(m);
            return None;
        }
    };
    if let Some(why) = &r.dates_lost {
        out.problem(&Problem::warning("W_INDEX_DATES", "8.3", "state.json", why.clone()));
    }
    for l in &r.libraries {
        let shown = l.address.clone().unwrap_or_else(|| l.key.clone());
        let text = if l.ok {
            format!("{shown}: {} objects, {} new, {} gone", l.objects, l.new, l.gone)
        } else {
            format!("{shown}: not read ({}); what was read last time is kept", l.why.as_deref().unwrap_or(""))
        };
        out.line(
            "library",
            json!({"key": l.key, "address": l.address, "ok": l.ok, "objects": l.objects, "new": l.new, "gone": l.gone}),
            text,
        );
        if !l.ok {
            let mut x = Problem::error("E_INDEX_LIBRARY", "8.3", l.key.clone(), l.why.clone().unwrap_or_default());
            x.more.host.clone_from(&l.host);
            out.problem(&x);
            out.incomplete(format!("the library {shown} could not be read"));
        }
    }
    out.say(format!(
        "{} librar{}, {} objects ({} valid) -> {}",
        r.libraries.len(),
        if r.libraries.len() == 1 { "y" } else { "ies" },
        r.objects,
        r.valid,
        slashed(&opts.out.to_string_lossy())
    ));
    None
}
