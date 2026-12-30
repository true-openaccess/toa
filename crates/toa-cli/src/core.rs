//! `toa`, the core (docs/toa-commands.md 3): `new`, `draft`, `seal`, `verify`, `source`, `fetch`,
//! `check`, `index`, `export`. `toa <prefix> ...` hands on to the type tool `toa-<prefix>` (4.1).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::json;
use toa_core::problem::{has_errors, Problem};
use toa_core::{draft, manifest, name, object, source, tree};

use crate::args::{self, flag, value, Opt, Parsed};
use crate::global::{self, Global};
use crate::out::{slashed, usage_error, Out};

const USAGE: &str = include_str!("usage.txt");

fn usage(msg: &str) -> ExitCode {
    usage_error("toa", msg)
}

/// The options of each command, besides the global ones.
fn options(cmd: &str) -> Option<&'static [Opt]> {
    Some(match cmd {
        "new" => {
            const O: &[Opt] = &[
                value(Some('o'), "out"),
                value(None, "name"),
                value(None, "reason"),
                value(None, "commit"),
                value(None, "to"),
            ];
            O
        }
        "draft" => {
            const O: &[Opt] = &[
                flag(Some('r'), "recursive"),
                flag(None, "replace"),
                value(Some('o'), "out"),
                value(None, "name"),
                flag(Some('n'), "dry-run"),
            ];
            O
        }
        "seal" => {
            const O: &[Opt] = &[
                flag(Some('k'), "keep"),
                flag(Some('f'), "force"),
                flag(Some('n'), "dry-run"),
                value(None, "rnl-path"),
            ];
            O
        }
        "verify" => {
            const O: &[Opt] =
                &[flag(None, "types"), flag(None, "sha256"), value(None, "mount"), value(None, "rnl-path")];
            O
        }
        "source" => {
            const O: &[Opt] = &[
                flag(Some('d'), "deps"),
                flag(Some('r'), "recursive"),
                flag(Some('c'), "check"),
                flag(Some('u'), "updates"),
                value(Some('o'), "out"),
                flag(None, "publish"),
                value(None, "to"),
                flag(None, "new-address"),
                value(None, "base"),
                flag(None, "latest"),
                value(None, "mark"),
                value(None, "unmark"),
                flag(Some('n'), "dry-run"),
            ];
            O
        }
        "fetch" => {
            const O: &[Opt] = &[
                flag(Some('r'), "recursive"),
                value(Some('o'), "out"),
                value(Some('p'), "print"),
                flag(Some('n'), "dry-run"),
            ];
            O
        }
        "check" => {
            const O: &[Opt] =
                &[value(None, "base"), flag(None, "types"), value(None, "rules"), value(None, "rnl-path")];
            O
        }
        "export" => {
            const O: &[Opt] = &[
                value(Some('o'), "out"),
                value(None, "title"),
                value(None, "entry"),
                value(None, "leaf"),
                flag(Some('n'), "dry-run"),
            ];
            O
        }
        "index" => {
            const O: &[Opt] = &[value(Some('o'), "out"), flag(None, "full"), flag(None, "follow-includes")];
            O
        }
        _ => return None,
    })
}

/// The version of git installed, if any.
fn git_version() -> Option<String> {
    let o = std::process::Command::new("git").arg("--version").stdin(std::process::Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// `toa -V`: this tool, the TOA it implements, git, and every type tool found (5.2).
fn version(json: bool) -> ExitCode {
    let tools = toa_repo::tools::Tools::from_env();
    let found = tools.all();
    let git = git_version();
    // programs named toa-… that are no type tools: only a hint (2.1)
    let (others, found): (Vec<_>, Vec<_>) =
        found.into_iter().partition(|t| matches!(t, Err((_, why)) if why.ends_with(toa_repo::tools::NOT_A_TOOL)));
    let others: Vec<(String, String)> = others.into_iter().filter_map(Result::err).collect();
    if json {
        let list: Vec<serde_json::Value> = found
            .iter()
            .map(|t| match t {
                Ok(t) => json!({"prefix": t.prefix, "path": slashed(&t.path.to_string_lossy()), "version": t.version, "toa": t.toa}),
                Err((p, why)) => json!({"prefix": p, "error": why}),
            })
            .collect();
        let not_tools: Vec<serde_json::Value> =
            others.iter().map(|(p, why)| json!({"name": format!("toa-{p}"), "why": slashed(why)})).collect();
        crate::outln!(
            "{}",
            json!({"kind": "version", "name": "toa", "version": env!("CARGO_PKG_VERSION"), "toa": toa_repo::tools::TOA_VERSION,
                "git": git, "tools": list, "not_tools": not_tools})
        );
        crate::out::done_line();
    } else {
        crate::outln!("toa {} (TOA {})", env!("CARGO_PKG_VERSION"), toa_repo::tools::TOA_VERSION);
        crate::outln!(
            "git: {}",
            git.as_deref().unwrap_or("not installed (the built-in one fetches; sealing in a repository needs it)")
        );
        for t in &found {
            match t {
                Ok(t) => crate::outln!("toa-{} {} (TOA {}): {}", t.prefix, t.version, t.toa, t.path.display()),
                Err((p, why)) => crate::outln!("toa-{p}: {why}"),
            }
        }
        for (_, why) in &others {
            eprintln!("note: {}", slashed(why));
        }
    }
    ExitCode::SUCCESS
}

/// `toa <prefix> ...`: hand on to `toa-<prefix>`, with every argument but the prefix (4.1).
fn hand_on(prefix: &str, args: &[String]) -> ExitCode {
    let tools = toa_repo::tools::Tools::from_env();
    let t = match tools.find(prefix) {
        Ok(t) => t,
        Err(why) => return usage(&format!("unknown command '{prefix}' ({why})")),
    };
    match std::process::Command::new(&t.path).args(args).status() {
        Ok(s) => ExitCode::from(s.code().map(|c| u8::try_from(c.clamp(0, 255)).unwrap_or(u8::MAX)).unwrap_or(1)),
        Err(e) => {
            eprintln!("toa: {} could not be run: {e}", t.path.display());
            ExitCode::from(1)
        }
    }
}

pub fn main() -> ExitCode {
    crate::out::guarded(run)
}

fn run() -> ExitCode {
    global::catch_interrupt();
    let mut all: Vec<String> = std::env::args().skip(1).collect();
    crate::out::set_json(all.iter().take_while(|a| *a != "--").any(|a| a == "--json"));
    let Some(at) = args::command_at(&all) else {
        // options and no command: they are read all the same, and an option not known is a usage
        // error (2.7)
        let p = match args::parse("toa", &all, &[]) {
            Ok(p) => p,
            Err(m) => return usage(&m),
        };
        if p.has("version") {
            return version(p.has("json"));
        }
        if all.is_empty() || p.has("help") {
            crate::outln!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        return usage("no command: toa --help lists them");
    };
    let cmd = all.remove(at);
    if cmd == "help" {
        crate::outln!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Some(opts) = options(&cmd) else {
        if name::is_prefix(&cmd) {
            return hand_on(&cmd, &all);
        }
        return usage(&format!("unknown command '{cmd}'"));
    };
    let p = match args::parse(&cmd, &all, opts) {
        Ok(p) => p,
        Err(m) => return usage(&m),
    };
    if p.has("help") {
        crate::outln!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if p.has("version") {
        return version(p.has("json"));
    }
    if matches!(cmd.as_str(), "verify" | "check") && p.value("rnl-path").is_some() && !p.has("types") {
        return usage("--rnl-path requires --types");
    }
    let g = match Global::of(&p) {
        Ok(g) => g,
        Err(m) => return usage(&m),
    };
    // a -w that names nothing is a usage error for every command, not left to those that read it
    if let Err(m) = g.workspace() {
        return usage(&m);
    }
    let mut out = Out::new(g.json);
    let code = match cmd.as_str() {
        "new" => new(&mut out, &p, &g),
        "draft" => draft_cmd(&mut out, &p, &g),
        "seal" => seal(&mut out, &p, &g),
        "verify" => verify(&mut out, &p, &g),
        "source" => crate::sources::source_cmd(&mut out, &p, &g),
        "fetch" => crate::sources::fetch(&mut out, &p, &g),
        "check" => crate::checking::check(&mut out, &p, &g),
        "export" => crate::export::command(&mut out, &p, &g),
        "index" => crate::checking::index(&mut out, &p, &g),
        _ => unreachable!("every command has options"),
    };
    toa_repo::tmp::release_all();
    match code {
        Some(c) => c,
        None => out.finish(),
    }
}

// ------------------------------------------------------------------ arguments

/// What an argument names (2.3).
enum Given {
    /// An object or draft directory.
    Dir(PathBuf),
    /// Another directory.
    OtherDir(PathBuf),
    /// A source list.
    List(PathBuf),
    /// An object name not found as a directory here.
    Name(String),
}

fn given(a: &str) -> Given {
    let p = PathBuf::from(a);
    if p.is_dir() {
        let leaf = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name::is_object_name(leaf) || name::is_draft_name(leaf) {
            return Given::Dir(p);
        }
        return Given::OtherDir(p);
    }
    if a.ends_with(source::SUFFIX) && p.is_file() {
        return Given::List(p);
    }
    Given::Name(a.to_string())
}

fn leaf(p: &Path) -> String {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string()
}

/// The objects a source list lists, its include lines on this machine expanded (5.1).
fn list_objects(file: &Path) -> Result<Vec<String>, String> {
    let w = toa_repo::fetch::read_workspace(file).map_err(|e| format!("{}: {e}", file.display()))?;
    // merged_objects names each object once
    Ok(source::merged_objects(&w.lines).into_iter().map(|o| o.object).collect())
}

/// The objects the arguments name, for `draft`, `new removal` and `new TYPE TARGET...`: object
/// names, object (and, with `drafts`, draft) directories, source lists; never another directory
/// (2.3). Each as its name and, where it was given as a directory, that directory.
fn targets(cmd: &str, args: &[String], drafts: bool) -> Result<Vec<(String, Option<PathBuf>)>, String> {
    let mut out: Vec<(String, Option<PathBuf>)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut add = |n: String, p: Option<PathBuf>| {
        if seen.insert(n.clone()) {
            out.push((n, p));
        }
    };
    for a in args {
        match given(a) {
            Given::Dir(p) => {
                let n = leaf(&p);
                if name::is_draft_name(&n) && !drafts {
                    return Err(format!("{cmd}: {a} is a draft; give an object"));
                }
                add(n, Some(p));
            }
            Given::OtherDir(_) => {
                return Err(format!(
                    "{cmd} takes objects, not other directories ({a}): give a source list that lists them, or each one"
                ))
            }
            Given::List(l) => {
                for n in list_objects(&l)? {
                    add(n, None);
                }
            }
            Given::Name(n) => {
                if !(name::is_object_name(&n) || drafts && name::is_draft_name(&n)) {
                    return Err(format!("{cmd}: '{n}' is neither an object name nor a directory or source list here"));
                }
                add(n, None);
            }
        }
    }
    Ok(out)
}

/// The directories of the arguments given as directories: where 2.4 looks first.
fn dirs_of(ts: &[(String, Option<PathBuf>)]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for (_, p) in ts {
        if let Some(p) = p {
            let d = toa_repo::find::parent_of(p);
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

/// Write `files` as a new directory `target`, atomically: into a temporary directory beside it,
/// then renamed (1.2).
fn write_dir(target: &Path, files: &[(String, Vec<u8>)]) -> std::io::Result<()> {
    let parent = toa_repo::find::parent_of(target);
    std::fs::create_dir_all(&parent)?;
    let tmp = toa_repo::tmp::name_in(&parent)?;
    let r = (|| {
        for (p, b) in files {
            let to = tmp.join(p);
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(to, b)?;
        }
        if std::fs::symlink_metadata(target).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} is there already", target.display()),
            ));
        }
        std::fs::rename(&tmp, target)
    })();
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    toa_repo::tmp::done(&parent);
    r
}

// ------------------------------------------------------------------ toa new

fn new(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    let Some((what, rest)) = p.pos.split_first() else {
        return Some(usage("new takes a TYPE (a prefix such as ckt) or removal"));
    };
    if what == "removal" {
        return new_removal(out, p, g, rest);
    }
    for o in ["reason", "commit", "to"] {
        if p.value(o).is_some() {
            return Some(usage(&format!("--{o} is for toa new removal")));
        }
    }
    let prefix = what.as_str();
    if !name::is_prefix(prefix) {
        return Some(usage(&format!(
            "'{prefix}' is not a prefix (2.1): a lowercase letter, then 1 to 7 letters or digits"
        )));
    }
    let ts = match targets("new", rest, true) {
        Ok(t) => t,
        Err(m) => return Some(usage(&m)),
    };
    let tag = p.value("name").unwrap_or("new").to_string();
    let draft_name = format!("{prefix}_draft-{tag}");
    if !name::is_draft_name(&draft_name) {
        return Some(usage(&format!("'{tag}' is not a draft tag (2.4): lowercase letters, digits and hyphens")));
    }
    let dir = PathBuf::from(p.value("out").unwrap_or("."));
    let target = dir.join(&draft_name);
    if std::fs::symlink_metadata(&target).is_ok() {
        out.problem(&Problem::error(
            "E_NEW_EXISTS",
            "2.4",
            slashed(&target.to_string_lossy()),
            format!("{draft_name} is there already; give another tag with --name"),
        ));
        return None;
    }
    let tools = g.tools();
    // the template: built in for the standard types, else from the type tool
    let mut files: Vec<(String, Vec<u8>)> = match toa_types::templates::files(prefix) {
        Some(f) => f.into_iter().map(|(p, t)| (p.to_string(), t.into_bytes())).collect(),
        None => match tools.template(prefix) {
            Ok(f) => f,
            Err(why) => {
                out.unchecked(format!("the template of {prefix}"), why);
                vec![(tree::MANIFEST.to_string(), format!("toa: 1\ntype: {prefix}\ntitle: TOA-FILL-IN\n").into_bytes())]
            }
        },
    };
    let names: Vec<String> = ts.iter().map(|(n, _)| n.clone()).collect();
    if !names.is_empty() {
        let Some(m) = files.iter_mut().find(|(p, _)| p == tree::MANIFEST) else {
            out.incomplete(format!("the template of {prefix} has no toa.yaml"));
            return None;
        };
        let parsed = manifest::parse(&m.1).ok();
        if parsed.as_ref().is_some_and(|r| r.get("dependencies").is_some()) {
            out.incomplete(format!("the template of {prefix} has dependencies already; add these by hand"));
            return None;
        }
        let mut text = String::from_utf8_lossy(&m.1).to_string();
        text.push_str("dependencies:\n  toa:\n");
        for n in &names {
            let _ = writeln!(text, "  - {n}");
        }
        m.1 = text.into_bytes();
        // the single places of the type file that name one prefix of those given (3.1)
        let tf = tree::type_file(prefix);
        if let (Ok(def), Some(t)) = (tools.schema(prefix), files.iter_mut().find(|(p, _)| *p == tf)) {
            if let Ok(root) = manifest::parse(&t.1) {
                // each place with its own target: the same text (TOA-FILL-IN) may stand in several
                let mut named: Vec<(draft::Named, String)> = Vec::new();
                for (path, prefixes) in def.single_places() {
                    let fit: Vec<&String> =
                        names.iter().filter(|n| name::prefix_of(n).is_some_and(|x| prefixes.contains(x))).collect();
                    let [one] = fit.as_slice() else { continue };
                    let mut node = Some(&root);
                    for k in &path {
                        node = node.and_then(|n| n.get(k));
                    }
                    let Some(n) = node.filter(|n| n.as_str().is_some()) else { continue };
                    let text = n.as_str().unwrap_or("").to_string();
                    named.push((draft::Named { path: path.join("/"), text, span: n.span }, (*one).clone()));
                }
                // replaced from the last place in the file to the first, so that the places not
                // yet replaced keep where they are
                named.sort_by_key(|(n, _)| std::cmp::Reverse(n.span.start));
                let mut bytes = t.1.clone();
                for (n, target) in &named {
                    let one: BTreeMap<String, String> = [(n.text.clone(), target.clone())].into();
                    if let Ok(Some(b)) = draft::replace_at(&bytes, std::slice::from_ref(n), &one, &tf) {
                        bytes = b;
                    }
                }
                t.1 = bytes;
            }
        }
    }
    // what is still to fill in, and whatever else the field definition finds
    let mut fill = Vec::new();
    for (path, b) in &files {
        if path.ends_with(".yaml") {
            if let Ok(root) = manifest::parse(b) {
                fill.extend(draft::to_fill(&root).into_iter().map(|x| format!("{path}:{x}")));
            }
        }
    }
    // filled in, the draft is checked by its field definition again (3.1): what it finds beyond
    // the places still to fill in, and the drafts it may name, is said as a warning
    let tf = tree::type_file(prefix);
    let m = files.iter().find(|(p, _)| p == tree::MANIFEST).and_then(|(_, b)| manifest::parse(b).ok());
    let t = files.iter().find(|(p, _)| *p == tf).and_then(|(_, b)| manifest::parse_as(b, &tf).ok());
    if let (Some(m), Some(t)) = (&m, &t) {
        let left: Vec<Problem> = toa_repo::seal::definition_problems(prefix, &tools, m, t, &draft_name, false)
            .into_iter()
            .filter(|p| p.code != "E_SEAL_UNKNOWN_DRAFT" && !fill.iter().any(|f| p.path.ends_with(f.as_str())))
            .map(|mut p| {
                p.level = toa_core::problem::Level::Warning;
                p
            })
            .collect();
        out.problems(&left);
    }
    global::writing();
    if let Err(e) = write_dir(&target, &files) {
        out.incomplete(format!("writing {}: {e}", target.display()));
        return None;
    }
    let shown = slashed(&target.to_string_lossy());
    out.line(
        "written",
        json!({"path": shown, "what": "draft", "fill": fill}),
        format!("{shown}: fill in {}", if fill.is_empty() { "nothing".into() } else { fill.join(", ") }),
    );
    None
}

fn new_removal(out: &mut Out, p: &Parsed, g: &Global, rest: &[String]) -> Option<ExitCode> {
    if p.value("name").is_some() || p.value("out").is_some() {
        return Some(usage("toa new removal writes the record beside the object: no --name, no -o"));
    }
    if rest.is_empty() {
        return Some(usage("toa new removal takes the objects to remove"));
    }
    let ts = match targets("new removal", rest, false) {
        Ok(t) => t,
        Err(m) => return Some(usage(&m)),
    };
    if let Some(c) = p.value("commit") {
        if !(c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())) {
            return Some(usage("--commit takes 40 lowercase hexadecimal digits"));
        }
    }
    if let Some(a) = p.value("to") {
        if toa_core::source::address_problem(a).is_some() {
            return Some(usage(&format!("--to {a}: an https:// or ssh:// address (5.1)")));
        }
    }
    let mut finder = match g.finder(dirs_of(&ts)) {
        Ok(f) => f,
        Err(m) => return Some(usage(&m)),
    };
    let opts = toa_repo::removal::Options {
        reason: p.value("reason").map(String::from),
        commit: p.value("commit").map(String::from),
        to: p.value("to").map(String::from),
    };
    let mut records = Vec::new();
    let mut missing = false;
    for (n, dir) in &ts {
        let Some(at) = dir.clone().or_else(|| finder.find(n)) else {
            out.incomplete(format!("{n} is not here: give its directory in the library"));
            missing = true;
            continue;
        };
        match toa_repo::removal::record(&at, &opts) {
            Ok((path, bytes)) => {
                if std::fs::symlink_metadata(&path).is_ok() {
                    out.problem(&Problem::error(
                        "E_REMOVAL_EXISTS",
                        "4.2",
                        slashed(&path.to_string_lossy()),
                        "a removal record is there already; it is not overwritten",
                    ));
                    continue;
                }
                records.push((path, bytes));
            }
            Err(pr) => out.problem(&pr),
        }
    }
    // all of them, or none (docs/toa-commands.md 2.8)
    if out.errors() > 0 || missing {
        return None;
    }
    global::writing();
    let mut done: Vec<PathBuf> = Vec::new();
    for (path, bytes) in &records {
        let parent = toa_repo::find::parent_of(path);
        let r = toa_repo::tmp::name_in(&parent).and_then(|tmp| {
            let r = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path));
            if r.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            toa_repo::tmp::done(&parent);
            r
        });
        if let Err(e) = r {
            for d in &done {
                let _ = std::fs::remove_file(d);
            }
            out.incomplete(format!("writing {}: {e}; nothing was written", path.display()));
            return None;
        }
        done.push(path.clone());
    }
    for (path, _) in &records {
        let shown = slashed(&path.to_string_lossy());
        out.line("written", json!({"path": shown, "what": "removal", "fill": []}), &shown);
    }
    if !records.is_empty() && !out.json {
        eprintln!(
            "toa: now remove the object directories and the source lists beside them (git rm), then toa source LIBDIR --publish"
        );
    }
    None
}

// ------------------------------------------------------------------ toa draft

fn draft_cmd(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    if p.pos.is_empty() {
        return Some(usage("draft takes objects: names, object directories or source lists"));
    }
    let ts = match targets("draft", &p.pos, false) {
        Ok(t) => t,
        Err(m) => return Some(usage(&m)),
    };
    let mut finder = match g.finder(dirs_of(&ts)) {
        Ok(f) => f,
        Err(m) => return Some(usage(&m)),
    };
    let tools = g.tools();
    let into = PathBuf::from(p.value("out").unwrap_or("."));
    let dry = p.has("dry-run");
    let replace = p.has("replace");
    // the objects, found, and with -r the trees below them
    let mut objects: Vec<(String, PathBuf)> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut todo: Vec<(String, Option<PathBuf>)> = ts.clone();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    while let Some((n, dir)) = (!todo.is_empty()).then(|| todo.remove(0)) {
        if !seen.insert(n.clone()) {
            continue;
        }
        let found = match dir {
            Some(d) => Some(d),
            None => finder.find(&n),
        };
        let Some(at) = found else {
            missing.push(n);
            continue;
        };
        if p.has("recursive") {
            let deps = std::fs::read(at.join(tree::MANIFEST))
                .ok()
                .and_then(|b| manifest::parse(&b).ok())
                .map(|m| object::dependencies(&m).objects())
                .unwrap_or_default();
            for d in deps {
                if !seen.contains(&d) {
                    todo.push((d, None));
                }
            }
        }
        objects.push((n, at));
    }
    for n in &missing {
        out.incomplete(format!("{n} is not on this machine: fetch it first (toa fetch -r {n})"));
    }
    if !missing.is_empty() {
        return None;
    }
    // the tags: --name for one draft, a prefix of each tag for several
    let tag_of = |n: &str, at: &Path| -> String {
        let title = std::fs::read(at.join(tree::MANIFEST))
            .ok()
            .and_then(|b| manifest::parse(&b).ok())
            .and_then(|m| m.get("title").and_then(manifest::Node::as_str).map(String::from))
            .unwrap_or_default();
        let base = toa_repo::derive::draft_tag(at, n, &title);
        match p.value("name") {
            Some(t) if objects.len() == 1 => t.to_string(),
            Some(t) => format!("{t}-{base}"),
            None => base,
        }
    };
    let tags: Vec<String> = objects.iter().map(|(n, at)| tag_of(n, at)).collect();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    if p.has("recursive") {
        for ((n, _), t) in objects.iter().zip(&tags) {
            let pre = name::prefix_of(n).unwrap_or("");
            names.insert(n.clone(), format!("{pre}_draft-{t}"));
        }
    }
    // every draft first as a dry run: nothing is written when one cannot be
    let mut plans = Vec::new();
    for ((n, at), t) in objects.iter().zip(&tags) {
        let opts = toa_repo::derive::Options {
            tag: Some(t.clone()),
            into: into.clone(),
            dry_run: true,
            replace,
            names: names.clone(),
        };
        match toa_repo::derive::derive(at, &opts, &tools) {
            Ok(d) => plans.push((at.clone(), opts, d)),
            Err(toa_repo::derive::DeriveError::BadTag(t)) => {
                return Some(usage(&format!("'{t}' is not a draft tag (2.4): lowercase letters, digits and hyphens")))
            }
            Err(toa_repo::derive::DeriveError::Problems(ps)) => out.problems(&ps),
            Err(toa_repo::derive::DeriveError::Io(m)) => out.incomplete(format!("{n}: {m}")),
        }
    }
    let draft_names: Vec<&String> = plans.iter().map(|(_, _, d)| &d.draft).collect();
    for (i, d) in draft_names.iter().enumerate() {
        if draft_names[..i].contains(d) {
            out.problem(&Problem::error(
                "E_DERIVE_EXISTS",
                "2.4",
                d.as_str(),
                "two objects would get the same draft name; give --name",
            ));
        }
    }
    if out.errors() > 0 || plans.len() != objects.len() {
        return None;
    }
    if !dry {
        global::writing();
    }
    let mut written: Vec<PathBuf> = Vec::new();
    for (at, mut opts, d) in plans {
        let d = if dry {
            d
        } else {
            opts.dry_run = false;
            match toa_repo::derive::derive(&at, &opts, &tools) {
                Ok(d) => d,
                Err(e) => {
                    for w in &written {
                        let _ = std::fs::remove_dir_all(w);
                    }
                    out.incomplete(format!("{}: {e}; nothing was written", d.object));
                    return None;
                }
            }
        };
        written.push(d.path.clone());
        let shown = slashed(&d.path.to_string_lossy());
        out.line(
            "draft",
            json!({"from": d.object, "draft": d.draft, "path": shown}),
            format!("{}{} -> {} at {shown}", if dry { "would copy " } else { "" }, d.object, d.draft),
        );
        // copying the base of the object: telling whether it changed needs that base here (7.1)
        if replace {
            if let Some(b) = d.base.as_ref().filter(|b| name::is_object_name(b)) {
                if finder.find(b).is_none() {
                    out.note(format!(
                        "{}: its base {b} is not on this machine; sealing it needs it: toa fetch {b}",
                        d.draft
                    ));
                }
            }
        }
    }
    None
}

// ------------------------------------------------------------------ toa seal

fn seal(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    if p.pos.is_empty() {
        return Some(usage("seal takes drafts, or directories holding drafts (toa seal ./ for this one)"));
    }
    // by directory: the drafts chosen there, or all of them (2.3: those placed right in it)
    let mut groups: BTreeMap<PathBuf, Option<Vec<String>>> = BTreeMap::new();
    for a in &p.pos {
        let path = PathBuf::from(a);
        let l = leaf(&path);
        if path.is_dir() && name::is_draft_name(&l) {
            let dir = toa_repo::find::parent_of(&path);
            let e = groups.entry(dir).or_insert_with(|| Some(Vec::new()));
            if let Some(v) = e {
                v.push(l);
            }
        } else if path.is_dir() && !name::is_object_name(&l) {
            groups.insert(path, None);
        } else if name::is_draft_name(a) {
            return Some(usage(&format!("{a} is not a draft directory here")));
        } else {
            return Some(usage(&format!("seal takes drafts or directories holding drafts, not {a}")));
        }
    }
    let w = match g.workspace() {
        Ok(w) => w,
        Err(m) => return Some(usage(&m)),
    };
    // sealing and freezing use the git installed, whatever --git says (2.1)
    let git = g.sealing_git();
    let dry = p.has("dry-run");
    let keep = p.has("keep");
    if !dry {
        global::writing();
    }
    let opts = toa_repo::seal::SealOptions {
        dry_run: dry,
        lookup: w.deep(),
        lists: w.lists.clone(),
        select: Vec::new(),
        force: p.has("force"),
        names_only: false,
        tools: Some(g.tools()),
    };
    // warnings, what was not checked, and notices
    type Said = (Vec<Problem>, Vec<(String, String)>, Vec<String>);
    let report = |out: &mut Out, r: Result<Said, toa_repo::seal::Stop>| match r {
        Ok((warnings, unchecked, notices)) => {
            out.problems(&warnings);
            for (a, b) in unchecked {
                out.unchecked(a, b);
            }
            for n in notices {
                out.note(n);
            }
        }
        Err(toa_repo::seal::Stop::Problems(ps)) => out.problems(&ps),
        Err(e) => out.incomplete(e.to_string()),
    };
    if keep {
        // freezing removes nothing: each directory on its own (7.1)
        for (dir, select) in groups {
            let opts = toa_repo::seal::SealOptions { select: select.unwrap_or_default(), ..opts.clone() };
            let r = toa_repo::seal::freeze(git.as_ref(), &dir, &opts).map(|f| {
                for (d, o, at, there) in &f.objects {
                    let how = if f.back.contains(d) {
                        "unchanged"
                    } else if *there {
                        "existing"
                    } else {
                        "new"
                    };
                    report_sealed(out, "frozen", d, o, how, at, dry);
                }
                (f.warnings, f.unchecked, f.notices)
            });
            report(out, r);
        }
        return None;
    }
    // one sealing, however many directories: all of it, or nothing (7.1)
    let dirs: Vec<(PathBuf, Vec<String>)> = groups.into_iter().map(|(d, s)| (d, s.unwrap_or_default())).collect();
    match toa_repo::seal::seal_dirs(git.as_ref(), &dirs, &opts) {
        Ok(all) => {
            for (_, s) in all {
                for (d, o, at) in &s.objects {
                    report_sealed(out, "sealed", d, o, "new", at, dry);
                }
                for (d, o, at) in &s.back {
                    report_sealed(out, "sealed", d, o, "unchanged", at, dry);
                }
                for (d, o, at) in &s.merged {
                    report_sealed(out, "sealed", d, o, "existing", at, dry);
                }
                for at in &s.renamed_in {
                    let shown = slashed(&at.to_string_lossy());
                    out.line(
                        "renamed",
                        json!({"path": shown}),
                        format!("{}{shown}: the new names put in", if dry { "would change " } else { "" }),
                    );
                }
                report(out, Ok((s.warnings, s.unchecked, s.notices)));
            }
        }
        Err(e) => report(out, Err(e)),
    }
    None
}

fn report_sealed(out: &Out, kind: &str, d: &str, o: &str, how: &str, at: &Path, dry: bool) {
    let shown = slashed(&at.to_string_lossy());
    let verb = match (kind, dry) {
        ("frozen", true) => "would freeze",
        ("frozen", false) => "froze",
        (_, true) => "would seal",
        _ => "sealed",
    };
    let why = match how {
        "unchanged" => " (not changed: its base)",
        "existing" => " (there already)",
        _ => "",
    };
    out.line(
        kind,
        json!({"draft": d, "object": o, "how": how, "path": shown}),
        format!("{verb} {d} -> {o}{why} at {shown}"),
    );
}

// ------------------------------------------------------------------ toa verify

fn verify(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    if p.pos.is_empty() {
        return Some(usage("verify takes objects, drafts, directories or source lists"));
    }
    let types = p.has("types");
    let sha256 = p.has("sha256");
    let mut tools = g.tools();
    let direct: Vec<PathBuf> =
        p.pos.iter().map(PathBuf::from).filter(|x| x.is_dir()).map(|x| toa_repo::find::parent_of(&x)).collect();
    let mut finder = match g.finder(direct) {
        Ok(f) => f,
        Err(m) => return Some(usage(&m)),
    };
    if p.value("mount").is_some() {
        if !types {
            return Some(usage("--mount requires --types"));
        }
        let mut dirs = finder.direct().to_vec();
        dirs.extend(p.pos.iter().map(PathBuf::from).filter(|d| d.is_dir() && crate::layout::mount_object(d).is_none()));
        let mut mount_finder = toa_repo::find::Finder::new(dirs, finder.deep().to_vec());
        let mounts = match crate::layout::check_mounts(p, &mut mount_finder) {
            Ok(m) => m,
            Err(e) => return Some(usage(&e)),
        };
        for (slot, dir) in mounts {
            let mut arg = std::ffi::OsString::from(format!("{slot}="));
            arg.push(dir);
            std::rc::Rc::get_mut(&mut tools).expect("fresh tools").lay_mounts.push(arg);
        }
    }
    let git = Some(g.sealing_git());
    for a in &p.pos {
        match given(a) {
            Given::Dir(d) if name::is_object_name(&leaf(&d)) => verify_object(out, &d, types, sha256, &tools, None),
            Given::Dir(d) => verify_draft(out, &d, types, git.as_deref(), g, &tools),
            Given::OtherDir(d) => verify_tree(out, &d, types, sha256, &tools, git.as_deref(), g),
            Given::List(l) => verify_list(out, &l, &mut finder, types, sha256, &tools),
            Given::Name(n) if name::is_object_name(&n) => match finder.find(&n) {
                Some(d) => verify_object(out, &d, types, sha256, &tools, None),
                None if finder.candidates(&n).is_empty() => {
                    out.incomplete(format!("{n} is not on this machine: fetch it first (toa fetch {n})"))
                }
                None => {
                    for c in finder.candidates(&n) {
                        verify_object(out, &c, types, sha256, &tools, None);
                    }
                }
            },
            Given::Name(n) => {
                return Some(usage(&format!("'{n}' is not an object name, a directory or a source list here")))
            }
        }
    }
    None
}

/// An object directory: its tree, manifest, `type` and name (7.4); with `--types`, by its field
/// definition and its type tool, whose checks of content are only hints.
fn verify_object(
    out: &mut Out,
    d: &Path,
    types: bool,
    sha256: bool,
    tools: &toa_repo::tools::Tools,
    referenced: Option<bool>,
) {
    let n = leaf(d);
    let shown = slashed(&d.to_string_lossy());
    let v = match toa_repo::fs::verify_dir(d) {
        Ok(v) => v,
        Err(e) => {
            out.incomplete(format!("{shown}: {e}"));
            return;
        }
    };
    let mut ps: Vec<Problem> = v.problems.iter().cloned().map(|p| at_dir(p, &shown, &n)).collect();
    if types && !has_errors(&ps) {
        ps.extend(type_problems(out, d, &n, tools));
    }
    out.problems(&ps);
    let ok = !has_errors(&ps);
    let mut rec = json!({"name": n, "path": shown, "ok": ok});
    if let Some(r) = referenced {
        rec["referenced"] = r.into();
    }
    if sha256 {
        if let Some(h) = sha256_of(d) {
            rec["sha256"] = h.into();
        }
    }
    let note = match referenced {
        Some(false) => " (nothing here names it)",
        _ => "",
    };
    out.line("object", rec, format!("{} {shown}{note}", if ok { "ok  " } else { "FAIL" }));
}

fn at_dir(mut p: Problem, shown: &str, n: &str) -> Problem {
    if !p.path.starts_with(shown) {
        p.path = if p.path.is_empty() { shown.to_string() } else { format!("{shown}/{}", p.path) };
    }
    if p.more.object.is_none() {
        p.more.object = Some(n.to_string());
    }
    p
}

/// `--types`: the field definition (hard rules), then the type tool, whose checks of content are
/// hints here (3.4).
fn type_problems(out: &mut Out, d: &Path, n: &str, tools: &toa_repo::tools::Tools) -> Vec<Problem> {
    let shown = slashed(&d.to_string_lossy());
    let prefix = name::prefix_of(n).unwrap_or("").to_string();
    let mut ps = Vec::new();
    let tf = tree::type_file(&prefix);
    // read as plain files, never through a link, within the size a manifest has (3.2.3)
    let m = toa_repo::fs::read_plain(&d.join(tree::MANIFEST), manifest::MAX_BYTES as u64)
        .ok()
        .and_then(|b| manifest::parse(&b).ok());
    if let (Some(m), Ok(b)) = (&m, toa_repo::fs::read_plain(&d.join(&tf), manifest::MAX_BYTES as u64)) {
        if let Ok(t) = manifest::parse_as(&b, &tf) {
            // a sealed object is read; a draft is checked as sealing will, but the drafts it
            // names beside it stand where drafts may (they are sealed with it, 7.1)
            let reading = name::is_object_name(n);
            ps.extend(
                toa_repo::seal::definition_problems(&prefix, tools, m, &t, &shown, reading)
                    .into_iter()
                    .filter(|x| reading || x.code != "E_SEAL_UNKNOWN_DRAFT"),
            );
            if let Err(why) = tools.schema(&prefix) {
                out.unchecked(format!("{n}: {tf} by its field definition"), why);
            }
        }
    }
    match tools.check(&prefix, &[], &[d.to_path_buf()]) {
        Err(why) => out.unchecked(format!("the type check of {n}"), why),
        Ok(c) => {
            let typed: Vec<Problem> = c
                .problems
                .into_iter()
                .map(|mut x| {
                    if x.forceable && x.is_error() {
                        x.level = toa_core::problem::Level::Info;
                    }
                    x
                })
                .collect();
            // the tool checks by the field definition too: what the core said already is said
            // once
            ps = crate::out::type_checked(ps, typed);
            for (a, b) in c.unchecked {
                out.unchecked(a, b);
            }
            if let Some(why) = c.incomplete {
                out.incomplete(format!("the type check of {n}: {why}"));
            }
        }
    }
    let mut ps: Vec<Problem> = ps.into_iter().map(|p| at_dir(p, &shown, n)).collect();
    // a metric whose statistics are given whole is said once (Virtuoso line 20)
    crate::out::one_for_statistics(&mut ps);
    ps
}

fn sha256_of(d: &Path) -> Option<String> {
    let c = toa_repo::fs::read_dir(d).ok()?;
    let files: Vec<(&str, &[u8])> = c.files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha256, &files).ok()
}

/// A draft: its tree and manifest as sealing reads them (draft names may stand where objects are
/// named), with `--types` its field definition and type tool, and the name it would get sealed now
/// (3.4, 7.6). Checks of content are hints, as for objects.
fn verify_draft(
    out: &mut Out,
    d: &Path,
    types: bool,
    git: Option<&dyn toa_repo::git::Git>,
    g: &Global,
    tools: &std::rc::Rc<toa_repo::tools::Tools>,
) {
    let n = leaf(d);
    let shown = slashed(&d.to_string_lossy());
    let v = match toa_repo::fs::verify_dir(d) {
        Ok(v) => v,
        Err(e) => {
            out.incomplete(format!("{shown}: {e}"));
            return;
        }
    };
    let mut ps: Vec<Problem> = v
        .problems
        .into_iter()
        .map(|mut p| {
            if p.forceable && p.is_error() {
                p.level = toa_core::problem::Level::Warning;
            }
            at_dir(p, &shown, &n)
        })
        .collect();
    if types && !has_errors(&ps) {
        ps.extend(type_problems(out, d, &n, tools));
    }
    out.problems(&ps);
    let mut would_be: Option<String> = None;
    if let (Some(git), false) = (git, has_errors(&ps)) {
        let w = g.workspace().unwrap_or_default();
        let opts = toa_repo::seal::SealOptions {
            dry_run: true,
            names_only: true,
            lookup: w.deep(),
            lists: w.lists.clone(),
            select: vec![n.clone()],
            tools: Some(tools.clone()),
            ..Default::default()
        };
        match toa_repo::seal::freeze(git, &toa_repo::find::parent_of(d), &opts) {
            Ok(f) => would_be = f.objects.iter().find(|(x, ..)| *x == n).map(|(_, o, ..)| o.clone()),
            Err(toa_repo::seal::Stop::Problems(ps)) => {
                for p in
                    ps.iter().filter(|p| matches!(&*p.code, "E_SEAL_BASE" | "E_SEAL_UNKNOWN_DRAFT" | "E_SEAL_NO_GIT"))
                {
                    out.note(format!("{n}: no name yet: {}", p.message));
                }
            }
            Err(e) => out.note(format!("{n}: no name yet: {e}")),
        }
    }
    out.line(
        "draft",
        json!({"name": n, "path": shown, "would_be": would_be}),
        format!("draft {shown}{}", would_be.as_ref().map(|w| format!(" -> {w}")).unwrap_or_default()),
    );
}

/// Another directory: every object and draft at any depth (6.2), what nothing names, and what
/// killed runs left (1.2). `.git`, objects, drafts and sidecar directories are not walked into.
fn verify_tree(
    out: &mut Out,
    root: &Path,
    types: bool,
    sha256: bool,
    tools: &std::rc::Rc<toa_repo::tools::Tools>,
    git: Option<&dyn toa_repo::git::Git>,
    g: &Global,
) {
    let scan = match toa_repo::seal::scan(root) {
        Ok(s) => s,
        Err(e) => {
            out.incomplete(format!("{}: {e}", root.display()));
            return;
        }
    };
    // what the objects and drafts here name
    let mut named: BTreeSet<String> = BTreeSet::new();
    for d in scan.objects.iter().chain(&scan.drafts) {
        let n = leaf(d);
        let prefix = name::prefix_of(&n).unwrap_or("").to_string();
        let Some(m) = std::fs::read(d.join(tree::MANIFEST)).ok().and_then(|b| manifest::parse(&b).ok()) else {
            continue;
        };
        for x in object::naming(&m) {
            named.insert(x.text);
        }
        let tf = tree::type_file(&prefix);
        if let (Ok(def), Some(t)) =
            (tools.schema(&prefix), std::fs::read(d.join(&tf)).ok().and_then(|b| manifest::parse_as(&b, &tf).ok()))
        {
            for x in def.marks(&t).places {
                named.insert(x.text);
            }
        }
    }
    for o in &scan.objects {
        verify_object(out, o, types, sha256, tools, Some(named.contains(&leaf(o))));
    }
    for d in &scan.drafts {
        verify_draft(out, d, types, git, g, tools);
    }
    for l in leftovers(root) {
        let shown = slashed(&l.to_string_lossy());
        out.problem(&Problem::warning(
            "W_LEFTOVER",
            "1.2",
            shown.clone(),
            "left by a run of toa that was killed; the next command that writes here removes it",
        ));
        out.record("leftover", json!({"path": shown}));
    }
}

/// The `.toa-tmp-*` entries of killed runs under `root`, where objects may be.
fn leftovers(root: &Path) -> Vec<PathBuf> {
    let mut out = toa_repo::tmp::leftovers(root);
    let Ok(rd) = std::fs::read_dir(root) else { return out };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        let walk = e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink())
            && n != ".git"
            && !n.starts_with(".toa-")
            && name::form(&n) == name::Form::Other
            && !n.contains(".notes")
            && !n.contains(".stamps");
        if walk {
            out.extend(leftovers(&e.path()));
        }
    }
    out
}

/// A source list (3.4): by its reading, and every object it lists on this machine verified. Only
/// its include lines of this machine are expanded; those that lead elsewhere are listed.
fn verify_list(
    out: &mut Out,
    l: &Path,
    finder: &mut toa_repo::find::Finder,
    types: bool,
    sha256: bool,
    tools: &std::rc::Rc<toa_repo::tools::Tools>,
) {
    let shown = slashed(&l.to_string_lossy());
    let bytes = match std::fs::read(l) {
        Ok(b) => b,
        Err(e) => {
            out.incomplete(format!("{shown}: {e}"));
            return;
        }
    };
    let f = leaf(l);
    // read as the kind of list it is, by its name without regard to case and by where it is
    let (kind, limit) = toa_repo::fetch::list_kind_of(l);
    // lists in a library by the strict reading; the user's own allow file lines and local paths
    let r = source::read(&bytes, true, kind, limit, "");
    let ps: Vec<Problem> = r.problems.iter().cloned().map(|p| at_dir(p, &shown, &f)).collect();
    out.problems(&ps);
    let ok = !has_errors(&ps);
    out.line("list", json!({"path": shown, "ok": ok}), format!("{} {shown}", if ok { "ok  " } else { "FAIL" }));
    // the object lines of this list and of the lists it includes on this machine (3.4)
    let (objects, elsewhere, unread) = toa_repo::fetch::local_objects(l);
    for i in elsewhere {
        out.unchecked(format!("{shown}: the include line {i}"), "it leads elsewhere; verify does not connect");
    }
    for u in unread {
        out.unchecked(format!("{shown}: a list it includes"), format!("it cannot be read: {u}"));
    }
    // the lines of one object, from all the lists, merged first: each local source is tried
    // with the directory of its own list, wherever the object is named again (5.1)
    let mut merged: Vec<(source::ObjectLine, Vec<(source::Source, PathBuf)>)> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (o, base) in objects {
        let srcs: Vec<(source::Source, PathBuf)> = o.sources.iter().map(|s| (s.clone(), base.clone())).collect();
        match at.get(&o.object) {
            Some(&i) => merged[i].1.extend(srcs),
            None => {
                at.insert(o.object.clone(), merged.len());
                merged.push((o, srcs));
            }
        }
    }
    for (o, srcs) in merged {
        // a local source holds the object the line names, or it is said
        let mut at = None;
        for (s, base) in &srcs {
            let source::Source::Local(p) = s else { continue };
            let d = if source::is_absolute_local(p) { PathBuf::from(p) } else { base.join(p) };
            if !d.is_dir() {
                continue;
            }
            if leaf(&d) == o.object {
                at = Some(d);
                break;
            }
            out.problem(&Problem::error(
                "E_SOURCE_NAME",
                "5.1",
                slashed(&d.to_string_lossy()),
                format!("{shown} gives it for {}, and it is {}", o.object, leaf(&d)),
            ));
        }
        match at.or_else(|| finder.find(&o.object)) {
            Some(d) => verify_object(out, &d, types, sha256, tools, None),
            None => out.unchecked(format!("{shown}: {}", o.object), "not on this machine"),
        }
    }
}
