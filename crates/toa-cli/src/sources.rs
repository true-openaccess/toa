//! `toa fetch` and `toa source` (docs/toa-commands.md 3.5, 3.6): where objects are, fetching
//! them, writing a local source list, and tidying a library before it is published.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::json;
use toa_core::problem::Problem;
use toa_core::{manifest, name, object, source, tree};
use toa_repo::assemble::{self, Hashes, LocalFiles};
use toa_repo::fetch::{FetchError, Fetcher, Located, Workspace};
use toa_repo::needs::{self, Depth, Lookup};

use crate::args::Parsed;
use crate::global::{self, Global};
use crate::out::{slashed, usage_error, Out};

fn usage(msg: &str) -> ExitCode {
    usage_error("toa", msg)
}

fn shown(p: &Path) -> String {
    slashed(&p.to_string_lossy())
}

/// The workspace lists, read; what cannot be read is said.
pub(crate) fn read_lists(out: &mut Out, w: &crate::global::Workspace) -> Vec<Workspace> {
    let mut v = Vec::new();
    for l in &w.lists {
        match toa_repo::fetch::read_workspace(l) {
            Ok(x) => {
                for m in &x.warnings {
                    out.problem_later(list_warning(l, m));
                }
                v.push(x)
            }
            Err(e) => out.note(format!("the list {} cannot be read: {e}", l.display())),
        }
    }
    for l in &w.libraries {
        match toa_repo::fetch::read_library_as_workspace(l) {
            Ok(x) => {
                for m in &x.warnings {
                    out.problem_later(list_warning(l, m));
                }
                v.push(x)
            }
            Err(e) => out.note(format!("the list {} cannot be read: {e}", l.display())),
        }
    }
    v
}

/// The fetcher of a command: finding as 2.4 says, then where the workspace leads; asking before
/// connecting to a host the user did not write, only in a terminal and without `--json` (2.5).
fn fetcher<'a>(
    out: &mut Out,
    g: &Global,
    git: &'a dyn toa_repo::git::Git,
    direct: Vec<PathBuf>,
    store_in: PathBuf,
) -> Result<Fetcher<'a>, String> {
    use std::io::IsTerminal;
    let w = g.workspace()?;
    let finder = g.finder(direct)?;
    let mut f = Fetcher::new(git, finder, store_in);
    f.set_lists(read_lists(out, &w));
    f.addresses.clone_from(&w.addresses);
    f.offline = g.offline;
    f.allowed.extend(g.hosts.iter().cloned());
    if g.yes {
        f.ask = Some(Box::new(|_: &str| true));
    } else if !g.json && std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        f.ask = Some(Box::new(|host: &str| {
            eprint!("toa: connect to {host}? It is not in your own workspace. [y/N] ");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).is_ok() && matches!(line.trim(), "y" | "Y" | "yes")
        }));
    }
    Ok(f)
}

/// The hosts not allowed this time, as problems (2.5): the command could not finish.
fn denied(out: &mut Out, f: &Fetcher) {
    for h in f.denied() {
        let mut p = Problem::warning(
            "W_HOST",
            "11",
            "",
            format!(
                "{h} was not connected to: allow it with --allow-host {h} or -y, or write it into your workspace list"
            ),
        );
        p.more.host = Some(h.clone());
        out.problem(&p);
        out.incomplete(format!("not connected to {h}"));
    }
    for m in &f.warnings {
        let m = slashed(m);
        out.problem_later(toa_core::Problem::warning(
            "W_SOURCE_LIST",
            "5.1",
            "",
            m.strip_suffix(" (5.1)").unwrap_or(&m),
        ));
    }
    for m in &f.notes {
        out.note(m);
    }
}

/// What reading a list of the workspace left out or could not follow (5.1): a warning, a `diag`
/// record under `--json`, never only a line on standard error (2.6).
fn list_warning(list: &Path, m: &str) -> toa_core::Problem {
    toa_core::Problem::warning("W_SOURCE_LIST", "5.1", shown(list), list_message(list, m))
}

/// The message of such a warning: the list, which is its path, and the section, which is its
/// `spec`, not said again in it; paths with `/` (Virtuoso line 20).
fn list_message(list: &Path, m: &str) -> String {
    let m = slashed(m);
    let m = m.strip_prefix(&format!("{}: ", shown(list))).unwrap_or(&m);
    m.strip_suffix(" (5.1)").unwrap_or(m).to_string()
}

/// What [`names_of`] has taken so far: every name, the names taken without a directory, and each
/// name with its directory.
#[derive(Default)]
struct Names {
    all: std::collections::HashSet<String>,
    bare: std::collections::HashSet<String>,
    at: std::collections::HashSet<(String, Option<PathBuf>)>,
}

impl Names {
    /// Add `n` (at `p`) to `out`: once by its name; for `fetch`, once for each directory it is
    /// given at, and then not without one.
    fn add(&mut self, fetch: bool, n: String, p: Option<PathBuf>, out: &mut Vec<(String, Option<PathBuf>)>) {
        if fetch && p.is_some() {
            if self.bare.remove(&n) {
                out.retain(|(name, at)| *name != n || at.is_some());
            }
            if self.at.insert((n.clone(), p.clone())) {
                self.all.insert(n.clone());
                out.push((n, p));
            }
        } else if self.all.insert(n.clone()) {
            match &p {
                None => self.bare.insert(n.clone()),
                Some(d) => self.at.insert((n.clone(), Some(d.clone()))),
            };
            out.push((n, p));
        }
    }
}

/// The names `fetch` and `source` take: object names and source lists (their objects); with
/// `dirs`, object and draft directories too, and other directories (their objects and drafts at
/// any depth, 2.3). Each as its name and, when given as a directory, that directory.
fn names_of(cmd: &str, f: &mut Fetcher, args: &[String], dirs: bool) -> Result<Vec<(String, Option<PathBuf>)>, String> {
    let mut out: Vec<(String, Option<PathBuf>)> = Vec::new();
    // what `out` holds, to add without a search through it (gemini-12): every name, the names
    // given without a directory, and each name with a directory
    let mut seen = Names::default();
    let mut add =
        |n: String, p: Option<PathBuf>, out: &mut Vec<(String, Option<PathBuf>)>| seen.add(cmd == "fetch", n, p, out);
    for a in args {
        let p = PathBuf::from(a);
        let leaf = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if p.is_dir() && !dirs && name::is_object_name(&leaf) {
            // an object directory already here: its name, and the copy here is verified
            add(leaf, Some(p), &mut out);
        } else if p.is_dir() {
            if !dirs {
                return Err(format!("{cmd} takes object names or source lists, not directories ({a}) (2.3)"));
            }
            if name::is_object_name(&leaf) || name::is_draft_name(&leaf) {
                add(leaf, Some(p), &mut out);
            } else {
                let s = toa_repo::seal::scan(&p).map_err(|e| format!("{a}: {e}"))?;
                for d in s.objects.into_iter().chain(s.drafts) {
                    let n = d.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    add(n, Some(d), &mut out);
                }
            }
        } else if a.ends_with(source::SUFFIX) && p.is_file() {
            // a list given by name is read as written: a broken one is said, not taken for empty
            // as the kind of list it is: a library's list, with its `latest` and `removed`, is a
            // library's, never the user's own (5.1)
            let (kind, limit) = toa_repo::fetch::list_kind_of(&p);
            let bytes = toa_repo::fs::read_plain(&p, limit as u64).map_err(|e| format!("{a}: {e}"))?;
            let r = source::read(&bytes, true, kind, limit, a);
            if let Some(pr) = r.problems.iter().find(|x| x.is_error()) {
                return Err(format!("{a} cannot be read as a source list: {pr}"));
            }
            let w = if toa_repo::fetch::is_others_list(&p) {
                toa_repo::fetch::read_library_as_workspace(&p)
            } else {
                toa_repo::fetch::read_workspace(&p)
            }
            .map_err(|e| format!("{a}: {e}"))?;
            for n in f.list_objects(&w) {
                add(n, None, &mut out);
            }
        } else if name::is_object_name(a) {
            add(a.clone(), None, &mut out);
        } else {
            return Err(format!("{cmd}: '{a}' is neither an object name nor a source list here"));
        }
    }
    Ok(out)
}

fn deps_of(dir: &Path) -> Vec<String> {
    std::fs::read(dir.join(tree::MANIFEST))
        .ok()
        .and_then(|b| manifest::parse(&b).ok())
        .map(|m| object::dependencies(&m).objects())
        .unwrap_or_default()
}

/// Read and verify the exact directory named by the caller before using its bytes.
fn verified_directory(dir: &Path) -> Result<(toa_repo::fs::DirContents, Vec<String>), String> {
    let contents = toa_repo::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let verified = toa_repo::fs::verify_contents(dir, &contents);
    if let Some(p) = verified.problems.iter().find(|p| p.is_error()) {
        return Err(p.to_string());
    }
    let deps = verified.manifest.as_ref().map(|m| object::dependencies(m).objects()).unwrap_or_default();
    Ok((contents, deps))
}

// ------------------------------------------------------------------ toa fetch

pub(crate) fn fetch(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    if p.pos.is_empty() {
        return Some(usage("fetch takes object names, or source lists that list them"));
    }
    let print = p.value("print").map(String::from);
    let recursive = p.has("recursive");
    let dry = p.has("dry-run");
    let into = PathBuf::from(p.value("out").unwrap_or("."));
    let copy = p.value("out").is_some();
    if print.is_some() && (g.json || recursive || copy || dry || p.pos.len() != 1) {
        return Some(usage("fetch -p FILE writes one file of one object: one name, without -r, -o, -n or --json"));
    }
    let git = match g.open_git() {
        Ok(x) => x,
        Err(m) => {
            out.incomplete(m);
            return None;
        }
    };
    let store_in = if dry || print.is_some() { std::env::temp_dir() } else { into.clone() };
    let mut f = match fetcher(out, g, git.as_ref(), Vec::new(), store_in) {
        Ok(f) => f,
        Err(m) => return Some(usage(&m)),
    };
    let names = match names_of("fetch", &mut f, &p.pos, false) {
        Ok(n) => n,
        Err(m) => return Some(usage(&m)),
    };
    // an object given as its directory is found there (2.4 step 1), wherever that is
    for (_, at) in &names {
        if let Some(d) = at {
            f.finder.look_first(toa_repo::find::parent_of(d));
        }
    }
    if let Some(rel) = print {
        // one object, after source lists are read
        return match names.as_slice() {
            [(n, at)] => Some(print_file(out, &mut f, n, at.as_deref(), &rel)),
            _ => Some(usage(&format!("fetch -p FILE writes one file of one object; this names {}", names.len()))),
        };
    }
    if !dry {
        global::writing();
        if let Some(lib) = into_library(&into) {
            out.note(format!(
                "{} is in the library {}: what is fetched there becomes part of it, and toa source --publish lists it",
                shown(&into),
                shown(&lib)
            ));
        }
    }
    let mut todo = names;
    let mut i = 0;
    while i < todo.len() {
        let (n, at) = todo[i].clone();
        i += 1;
        let below: Vec<String> = if let Some(dir) = at {
            match verified_directory(&dir) {
                Ok((snapshot, deps)) => {
                    let result = if dry {
                        Ok(toa_repo::fetch::Fetched { name: n.clone(), path: dir, from: "here".into() })
                    } else {
                        f.from_here(&n, &dir, &into, copy, Some(&snapshot))
                    };
                    match result {
                        Ok(found) => {
                            let path = shown(&found.path);
                            out.line(
                                "fetched",
                                json!({"name": n, "path": path, "from": found.from}),
                                format!("{n}: {path}"),
                            );
                            deps
                        }
                        Err(e) => {
                            out.incomplete(format!("{n}: {e}"));
                            Vec::new()
                        }
                    }
                }
                Err(e) => {
                    out.incomplete(format!("{n}: {e}"));
                    Vec::new()
                }
            }
        } else if dry {
            match f.locate(&n) {
                Ok(Located::Here(path)) => {
                    let shown_path = shown(&path);
                    out.line(
                        "fetched",
                        json!({"name": n, "path": shown_path, "from": "here"}),
                        format!("{n}: here, {shown_path}"),
                    );
                    deps_of(&path)
                }
                Ok(Located::There { from, dependencies, .. }) => {
                    out.line(
                        "fetched",
                        json!({"name": n, "path": null, "from": from}),
                        format!("would fetch {n} from {from}"),
                    );
                    if recursive && dependencies.is_none() {
                        out.unchecked(format!("what {n} depends on"), "known only once it is fetched");
                    }
                    dependencies.unwrap_or_default()
                }
                Err(e) => {
                    out.incomplete(format!("{n}: {e}"));
                    Vec::new()
                }
            }
        } else {
            match f.fetch(&n, &into, copy) {
                Ok(x) => {
                    let path = shown(&x.path);
                    out.line(
                        "fetched",
                        json!({"name": x.name, "path": path, "from": x.from}),
                        format!("{}  {path}  (from {})", x.name, x.from),
                    );
                    deps_of(&x.path)
                }
                Err(FetchError::Local(m)) => {
                    out.incomplete(format!("{n}: {m}"));
                    Vec::new()
                }
                Err(e) => {
                    out.incomplete(format!("{n}: {e}"));
                    Vec::new()
                }
            }
        };
        if recursive {
            for d in below {
                if !todo.iter().any(|(n, _)| *n == d) {
                    todo.push((d, None));
                }
            }
        }
        if toa_repo::interrupted() {
            break;
        }
    }
    denied(out, &f);
    None
}

/// The library a directory is in: the first directory from it up that holds
/// `library.source.jsonl`.
fn into_library(dir: &Path) -> Option<PathBuf> {
    let abs = std::path::absolute(dir).ok()?;
    abs.ancestors().find(|d| d.join(source::LIBRARY_LIST).is_file()).map(Path::to_path_buf)
}

/// `toa fetch NAME -p FILE`: one file of an object to standard output, as raw bytes; nothing is
/// written to disk.
fn print_file(out: &mut Out, f: &mut Fetcher, n: &str, at: Option<&Path>, rel: &str) -> ExitCode {
    use std::io::Write;
    let ok =
        !rel.is_empty() && !rel.contains('\\') && rel.split('/').all(|p| tree::component_problem(p, false).is_none());
    if !ok {
        return usage(&format!("'{rel}' is not a path in an object"));
    }
    // the directory given, else where 2.4 finds it; a plain file, never through a link
    let here = at.map(Path::to_path_buf).or_else(|| f.finder.find(n));
    let bytes = match here {
        Some(d) => match verified_directory(&d) {
            Ok((contents, _)) => contents.files.into_iter().find_map(|(p, b)| (p == rel).then_some(b)),
            Err(e) => {
                eprintln!("toa: {}: {e}", d.display());
                return ExitCode::from(1);
            }
        },
        None => {
            // fetched into a temporary directory, verified, read, and removed
            let tmp = match toa_repo::tmp::TempDir::new_in(&std::env::temp_dir()) {
                Ok(t) => t,
                Err(e) => {
                    out.incomplete(e.to_string());
                    return out.finish();
                }
            };
            match f.fetch(n, tmp.path(), true) {
                Ok(x) => toa_repo::fs::read_plain(&x.path.join(rel), u64::MAX).ok(),
                Err(e) => {
                    out.incomplete(format!("{n}: {e}"));
                    denied(out, f);
                    return out.finish();
                }
            }
        }
    };
    match bytes {
        Some(b) => {
            // written whole, or said: a reader that went ends it quietly (141), any other failure
            // to write is no success (2.7)
            let mut so = std::io::stdout().lock();
            match so.write_all(&b).and_then(|_| so.flush()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe || e.raw_os_error() == Some(232) => {
                    ExitCode::from(crate::out::CLOSED_PIPE)
                }
                Err(e) => {
                    drop(so);
                    out.incomplete(format!("{n}/{rel} could not be written out: {e}"));
                    out.finish()
                }
            }
        }
        None => {
            out.problem(&Problem::error("E_FETCH_FILE", "7.3", format!("{n}/{rel}"), format!("{n} has no file {rel}")));
            out.finish()
        }
    }
}

// ------------------------------------------------------------------ toa source

pub(crate) fn source_cmd(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    if p.has("publish") {
        return publish(out, p, g);
    }
    for o in ["to", "base", "new-address", "latest", "mark", "unmark", "dry-run"] {
        if p.has(o) || p.value(o).is_some() {
            return Some(usage(&format!("--{o} is for toa source LIBDIR --publish")));
        }
    }
    if p.pos.is_empty() {
        return Some(usage("source takes objects: names, directories or source lists"));
    }
    let depth = Depth { deps: p.has("deps"), tree: p.has("recursive") };
    let check = p.has("check");
    let target = p.value("out").map(PathBuf::from);
    if let Some(t) = &target {
        let leaf = t.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let in_volumes = t.parent().and_then(|d| d.file_name()).is_some_and(|d| d == source::LIBRARY_VOLUMES);
        if leaf == source::LIBRARY_LIST || in_volumes {
            return Some(usage("source -o does not write a library list: toa source LIBDIR --publish writes it"));
        }
        if !leaf.ends_with(source::SUFFIX) {
            return Some(usage("source -o FILE writes a source list, a file whose name ends in .source.jsonl"));
        }
    }
    let git = match g.open_git() {
        Ok(x) => x,
        Err(m) => {
            out.incomplete(m);
            return None;
        }
    };
    let direct: Vec<PathBuf> =
        p.pos.iter().map(PathBuf::from).filter(|x| x.is_dir()).map(|x| toa_repo::find::parent_of(&x)).collect();
    let mut f = match fetcher(out, g, git.as_ref(), direct, std::env::temp_dir()) {
        Ok(f) => f,
        Err(m) => return Some(usage(&m)),
    };
    let given = match names_of("source", &mut f, &p.pos, true) {
        Ok(n) => n,
        Err(m) => return Some(usage(&m)),
    };
    // drafts given, and the drafts beside them they may name (7.1)
    let mut drafts: BTreeMap<String, PathBuf> = BTreeMap::new();
    for (n, d) in &given {
        if let (true, Some(d)) = (name::is_draft_name(n), d) {
            for (x, at) in needs::drafts_in(&toa_repo::find::parent_of(d)) {
                drafts.entry(x).or_insert(at);
            }
            drafts.insert(n.clone(), d.clone());
        }
    }
    let map = if depth.deps {
        let w = g.workspace().unwrap_or_default();
        let lists = read_lists(out, &w);
        let mut lf: Option<LocalFiles> = None;
        for l in &lists {
            let more = LocalFiles::of_workspace(l);
            match &mut lf {
                None => lf = Some(more),
                Some(x) => x.entries.extend(more.entries),
            }
        }
        lf
    } else {
        None
    };
    let offline = g.offline;
    let mut find = |n: &str| -> Lookup {
        if let Some(d) = drafts.get(n) {
            return match assemble::read_found(n, n, d) {
                Ok(x) => Lookup::Here(x),
                Err(m) => Lookup::Missing(m),
            };
        }
        if name::is_draft_name(n) {
            return Lookup::Missing(format!("the draft {n} is not beside the drafts given"));
        }
        match f.locate(n) {
            Ok(Located::Here(path)) => match assemble::read_found(n, n, &path) {
                Ok(x) => Lookup::Here(x),
                Err(m) => Lookup::Missing(m),
            },
            Ok(Located::There { from, source, dependencies }) => Lookup::There { from, source, dependencies },
            Err(e) => Lookup::Missing(e.to_string()),
        }
    };
    let roots: Vec<String> = given.iter().map(|(n, _)| n.clone()).collect();
    // no hashes are kept between runs (docs/toa-commands.md 1.2)
    let mut hashes = Hashes::new();
    let n = needs::needs(&roots, depth, &mut find, map.as_ref(), &mut hashes);
    let complete = report(out, &n, offline, check);
    if p.has("updates") {
        updates(out, &mut f, &n);
    }
    denied(out, &f);
    if let Some(t) = &target {
        let have = std::fs::read(t)
            .map(|b| source::read(&b, false, source::Kind::Local, source::MAX_VOLUME, "").lines)
            .unwrap_or_default();
        let lines = n.lines(t, &have);
        if !lines.is_empty() {
            global::writing();
            if let Err(e) = needs::add_lines(t, &lines) {
                out.incomplete(format!("{}: {e}", t.display()));
                return None;
            }
        }
        out.note(format!(
            "{} line(s) added to {}; the lines there already are left as they are; fill in each empty path",
            lines.len(),
            shown(t)
        ));
    }
    if check && !complete {
        out.incomplete("not everything is here: toa fetch -r fetches the objects; file lines match the files");
    }
    None
}

/// The records of 2.6 for what was found; whether everything is there.
fn report(out: &mut Out, n: &needs::Needs, offline: bool, check: bool) -> bool {
    let mut complete = true;
    for o in &n.objects {
        let (state, rec) = match (&o.path, &o.from, &o.problem) {
            (Some(p), _, None) => ("here", json!({"name": o.name, "state": "here", "path": shown(p)})),
            (None, Some((from, s)), None) => {
                let src = match s {
                    source::Source::Git { git, commit, path } => json!({"git": git, "commit": commit, "path": path}),
                    source::Source::Local(p) => json!({"local": p}),
                };
                complete = false;
                ("source", json!({"name": o.name, "state": "source", "source": src, "from": from}))
            }
            // a copy here that does not verify, and nowhere else to get it: said as what it is
            (_, _, Some(why)) if why.contains(" is here but does not verify") => {
                complete = false;
                let why = why.strip_prefix("not found; tried: ").unwrap_or(why);
                ("unverified", json!({"name": o.name, "state": "unverified", "why": why}))
            }
            (_, _, why) => {
                complete = false;
                ("missing", json!({"name": o.name, "state": "missing", "why": why}))
            }
        };
        if !o.unknown_columns.is_empty() {
            complete = false;
            out.unchecked(
                format!("what else {} needs", o.name),
                format!(
                    "its dependencies have columns this tool does not know: {} (3.3.1)",
                    o.unknown_columns.join(", ")
                ),
            );
        }
        if o.deps_unknown || o.files_unknown {
            complete = false;
            let why =
                if offline { "--offline: known only once it is fetched" } else { "known only once it is fetched" };
            out.unchecked(format!("what lies below {}", o.name), why);
        }
        let text = match state {
            "here" => format!("here     {}  {}", o.name, o.path.as_deref().map(shown).unwrap_or_default()),
            "source" => format!("source   {}  {}", o.name, o.from.as_ref().map(|f| f.0.clone()).unwrap_or_default()),
            "unverified" => {
                let why = o.problem.clone().unwrap_or_default();
                format!("unverified  {}  {}", o.name, why.strip_prefix("not found; tried: ").unwrap_or(&why))
            }
            _ => format!("missing  {}  {}", o.name, o.problem.clone().unwrap_or_default()),
        };
        out.line("object", rec, text);
    }
    for f in &n.files {
        // merged for display: one line per file, the objects that ask for it in `for`
        let fors: Vec<String> = f.asked.iter().map(|a| a.object.clone()).collect();
        let first = f.asked.iter().find_map(|a| a.result.as_ref().ok());
        let state = if f.matched() { "matched" } else { "missing" };
        if !f.matched() {
            complete = false;
        }
        let mut rec = json!({"file": f.file, "for": fors, "state": state});
        if let Some(m) = first {
            rec["path"] = shown(&m.path).into();
            rec["tier"] = m.tier.into();
        }
        let why: Vec<String> =
            f.asked.iter().filter_map(|a| a.result.as_ref().err().map(|e| format!("{}: {e}", a.object))).collect();
        let text = match first {
            Some(m) if f.matched() => format!("file     {}  {} (tier {})", f.file, shown(&m.path), m.tier),
            _ => format!("file     {}  not matched: {}", f.file, why.join("; ")),
        };
        out.line("file", rec, text);
    }
    if n.no_map {
        out.note("no workspace list with file lines: toa source -dr NAME -o FILE writes the lines to fill in");
    }
    if check {
        out.extra("complete", complete.into());
    }
    complete
}

/// `-u`: newer generations of the objects of the tree, marked `latest` by a library the user
/// reads (7.5): the verified part of the history of the newer one holds the object.
fn updates(out: &mut Out, f: &mut Fetcher, n: &needs::Needs) {
    f.refresh_latest();
    let marked = f.marked().to_vec();
    if marked.is_empty() {
        out.unchecked("newer generations", "no library list read here has latest marks");
        return;
    }
    let history_of = |f: &mut Fetcher, x: &str| -> Option<Vec<String>> {
        let b = f.read_file(x, tree::HISTORY)?;
        toa_core::history::read(&b).ok().map(|h| h.history)
    };
    let manifest_of =
        |f: &mut Fetcher, x: &str| -> Option<manifest::Node> { manifest::parse(&f.read_file(x, tree::MANIFEST)?).ok() };
    let same_lineage = |f: &mut Fetcher, x: &str, expected: &[String]| -> bool {
        let Some(m) = manifest_of(f, x) else { return false };
        let base_ok = match (m.get("base"), expected.first()) {
            (None, None) => true,
            (Some(base), Some(next)) => base.as_str() == Some(next),
            _ => false,
        };
        base_ok
            && match f.read_file(x, tree::HISTORY) {
                Some(b) => toa_core::history::read(&b).is_ok_and(|h| h.history == expected),
                None => expected.is_empty(),
            }
    };
    let deps = |f: &mut Fetcher, x: &str| -> Option<BTreeSet<String>> {
        let b = f.read_file(x, tree::MANIFEST)?;
        manifest::parse(&b).ok().map(|m| object::dependencies(&m).objects().into_iter().collect())
    };
    for o in &n.objects {
        for (newer, library) in &marked {
            if newer == &o.name {
                continue;
            }
            let Some(h) = history_of(f, newer) else { continue };
            let Some(at) = h.iter().position(|x| x == &o.name) else { continue };
            let verified = same_lineage(f, newer, &h) && (0..=at).all(|i| same_lineage(f, &h[i], &h[i + 1..]));
            if !verified {
                out.unchecked(
                    format!("{newer} as a newer generation of {}", o.name),
                    "its history is only declared there",
                );
                continue;
            }
            let changed = match (deps(f, newer), deps(f, &o.name)) {
                (Some(a), Some(b)) => a != b,
                _ => true,
            };
            out.line(
                "update",
                json!({"object": o.name, "newer": newer, "library": library, "deps_changed": changed}),
                format!(
                    "update   {} -> {newer}  (latest in {library}){}",
                    o.name,
                    if changed { "; its dependencies changed too" } else { "" }
                ),
            );
        }
    }
}

// ------------------------------------------------------------------ toa source --publish

fn publish(out: &mut Out, p: &Parsed, g: &Global) -> Option<ExitCode> {
    for o in ["deps", "recursive", "check", "updates"] {
        if p.has(o) {
            return Some(usage(&format!("--{o} is not for --publish")));
        }
    }
    if p.value("out").is_some() {
        return Some(usage("--publish writes the lists of the library itself: no -o"));
    }
    let [libdir] = p.pos.as_slice() else {
        return Some(usage("toa source LIBDIR --publish --to ADDRESS: one directory, the root of the library"));
    };
    let Some(to) = p.value("to") else {
        return Some(usage(
            "--publish needs --to ADDRESS: the address this library is published at (https:// or ssh://)",
        ));
    };
    let root = PathBuf::from(libdir);
    if !root.is_dir() {
        return Some(usage(&format!("{libdir} is not a directory")));
    }
    if let Err(m) = toa_repo::tidy::library_address(to) {
        return Some(usage(&m));
    }
    let w = g.workspace().unwrap_or_default();
    let opts = toa_repo::tidy::Options {
        to: to.to_string(),
        new_address: p.has("new-address"),
        base: p.value("base").map(PathBuf::from),
        latest: p.has("latest"),
        mark: p.values("mark"),
        unmark: p.values("unmark"),
        dry_run: p.has("dry-run"),
        lists: w.lists.clone(),
    };
    if let Some(b) = &opts.base {
        if !b.is_dir() {
            return Some(usage(&format!("--base {}: not a directory", b.display())));
        }
    }
    if !opts.dry_run {
        global::writing();
    }
    let tools = g.tools();
    let r = match toa_repo::tidy::publish(&root, &opts, &tools) {
        Ok(r) => r,
        Err(toa_repo::seal::Stop::Problems(ps)) => {
            out.problems(&ps);
            return None;
        }
        Err(e) => {
            out.incomplete(e.to_string());
            return None;
        }
    };
    let would = if opts.dry_run { "would " } else { "" };
    for t in &r.tidied {
        out.line(
            "tidied",
            json!({"list": t.list, "added": t.added, "removed": t.removed}),
            format!("{would}tidy {}: {} line(s) in, {} out", t.list, t.added.len(), t.removed.len()),
        );
    }
    let lists: Vec<serde_json::Value> = r.library.iter().map(|(l, n)| json!({"path": l, "lines": n})).collect();
    out.line(
        "library",
        json!({"lists": lists}),
        format!(
            "{would}write {}",
            r.library.iter().map(|(l, n)| format!("{l} ({n} lines)")).collect::<Vec<_>>().join(", ")
        ),
    );
    for (from, to) in &r.latest {
        let text = match (from, to.is_empty()) {
            (Some(f), true) => format!("latest: {would}take the mark from {f}"),
            (Some(f), false) => format!("latest: {would}move the mark from {f} to {to}"),
            (None, _) => format!("latest: {would}mark {to}"),
        };
        out.say(text);
    }
    for c in &r.candidates {
        out.problem(&Problem::warning(
            "W_LATEST_CANDIDATES",
            "5.2",
            source::LIBRARY_LIST,
            format!(
                "a series has more than one newest generation, so no mark was moved: {}; choose with --mark",
                c.join(", ")
            ),
        ));
    }
    use toa_repo::tidy::Public;
    for x in &r.public {
        let (rec, text) = match x {
            Public::Object { name, label, files, bytes } => (
                json!({"what": "object", "object": name, "label": label, "files": files, "bytes": bytes}),
                format!(
                    "public: {name}{} ({files} files, {bytes} bytes)",
                    label.as_ref().map(|l| format!(" {l}")).unwrap_or_default()
                ),
            ),
            Public::FileDep { object, file, matches, sha256 } => (
                json!({"what": "file_dep", "object": object, "file": file, "match": matches, "sha256": sha256}),
                format!(
                    "public: {object} needs the file {file}{}{}",
                    if matches.is_empty() { String::new() } else { format!(", match {matches:?}") },
                    sha256.as_ref().map(|s| format!(", sha256 {s}")).unwrap_or_default()
                ),
            ),
            Public::Disclose { object, path, value } => (
                json!({"what": "disclose", "object": object, "path": path, "value": value}),
                format!("public: {object} {path} = {value}"),
            ),
            Public::Address(a) => (json!({"what": "address", "address": a}), format!("public: the address {a}")),
            Public::NameOnly(n) => (
                json!({"what": "name_only", "object": n}),
                format!("public: {n} by its name only: no address others can use is known (5.3 step 4)"),
            ),
            Public::Ancestor { object, ancestor } => (
                json!({"what": "ancestor", "object": object, "ancestor": ancestor}),
                format!("public: {object} has the ancestor {ancestor}, which others cannot find (5.3 step 5)"),
            ),
            Public::ExternalDep { object, dependency } => (
                json!({"what": "external_dep", "object": object, "dependency": dependency}),
                format!("public: {object} depends on {dependency}, not in this library"),
            ),
            Public::Foreign { object, from } => (
                json!({"what": "foreign", "object": object, "from": from}),
                format!(
                    "public: {object} came from another library ({}); this library's address is added",
                    from.join(", ")
                ),
            ),
            Public::Changed { path, how } => {
                (json!({"what": "changed", "path": path, "how": how}), format!("public: {path} ({how} since --base)"))
            }
        };
        out.line("public", rec, text);
    }
    out.problems(&r.warnings);
    for (a, b) in &r.unchecked {
        out.unchecked(a.clone(), b.clone());
    }
    if !opts.dry_run {
        out.note("now toa check, then commit and push with git");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `names_of` did before it kept what it holds (gemini-12): a search through all.
    fn by_search(fetch: bool, n: String, p: Option<PathBuf>, out: &mut Vec<(String, Option<PathBuf>)>) {
        if fetch && p.is_some() {
            out.retain(|(name, at)| *name != n || at.is_some());
            if !out.iter().any(|(name, at)| *name == n && *at == p) {
                out.push((n, p));
            }
        } else if !out.iter().any(|(name, _)| *name == n) {
            out.push((n, p));
        }
    }

    /// Every sequence of four additions of two names, without or with one of two directories,
    /// for `fetch` and the other commands: the same names, in the same order, as by a search.
    #[test]
    fn names_taken_as_by_a_search() {
        let choices: Vec<(String, Option<PathBuf>)> = ["a", "b"]
            .iter()
            .flat_map(|n| [None, Some("x"), Some("y")].map(|d| (n.to_string(), d.map(PathBuf::from))))
            .collect();
        let k = choices.len();
        for fetch in [true, false] {
            for code in 0..k.pow(4) {
                let mut seq = Vec::new();
                let mut c = code;
                for _ in 0..4 {
                    seq.push(choices[c % k].clone());
                    c /= k;
                }
                let (mut want, mut got, mut names) = (Vec::new(), Vec::new(), Names::default());
                for (n, p) in seq.clone() {
                    by_search(fetch, n.clone(), p.clone(), &mut want);
                    names.add(fetch, n, p, &mut got);
                }
                assert_eq!(got, want, "{fetch} {seq:?}");
            }
        }
    }
}
