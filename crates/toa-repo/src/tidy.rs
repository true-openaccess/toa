//! `toa source LIBDIR --publish` (docs/toa-commands.md 3.5; 5.2, 5.3, 7.2): what is done before
//! sealed objects are committed onto the publication branch. It reads only the directory, never
//! git: it does not commit, push or read the remote settings. Committing and pushing are the
//! user's, with git; `toa check` comes before the commit.
//!
//! 1. No drafts, no file lines in a list of the library; the objects tidied this time verify
//!    from their files (7.2 step 1, 7.4).
//! 2. The source lists beside the objects tidied this time are tidied by the five steps of 5.3.
//!    Tidied this time: a list with a `local` source, one whose first line does not have this
//!    library's address, or one that has it with a path other than where the object is now; and
//!    an object without a list, which gets one. A library whose tidied lists mostly have another
//!    address stops, unless the user says the address changed (`new_address`).
//! 3. The library list is written again from scratch (5.2), keeping what the maintainer wrote.
//! 4. What becomes public is listed (5.3, chapter 11).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toa_core::manifest::{self, Node};
use toa_core::name::{self, Form};
use toa_core::source::{self, IncludeLine, Kind, Line, ObjectLine, Source};
use toa_core::{history, object, tree, Problem};

use crate::seal::{self, cached_line, shown, Journal, Stop};
use crate::tools::Tools;

/// How to tidy.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The address this library is published at (5.3), as the user gives it.
    pub to: String,
    /// The library moved: lists tidied for another address are tidied again.
    pub new_address: bool,
    /// A checkout of what was published, to list the files new or changed since.
    pub base: Option<PathBuf>,
    /// Move the `latest` marks to the newest generation of each series (5.2).
    pub latest: bool,
    pub mark: Vec<String>,
    pub unmark: Vec<String>,
    pub dry_run: bool,
    /// The workspace lists: which ancestors others can still find (5.3 step 5).
    pub lists: Vec<PathBuf>,
}

/// One list tidied: what was added and taken out.
#[derive(Debug, Clone, Default)]
pub struct Tidied {
    pub list: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// What becomes public (docs/toa-commands.md 2.6, `public`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Public {
    Object { name: String, label: Option<String>, files: usize, bytes: u64 },
    FileDep { object: String, file: String, matches: Vec<String>, sha256: Option<String> },
    Disclose { object: String, path: String, value: String },
    Address(String),
    NameOnly(String),
    Ancestor { object: String, ancestor: String },
    ExternalDep { object: String, dependency: String },
    Foreign { object: String, from: Vec<String> },
    Changed { path: String, how: &'static str },
}

/// What tidying did, or would do.
#[derive(Debug, Default)]
pub struct Published {
    pub address: String,
    pub tidied: Vec<Tidied>,
    /// The lists of the library written: path, and number of lines.
    pub library: Vec<(String, usize)>,
    pub public: Vec<Public>,
    /// The `latest` marks given or moved: (taken from, given to).
    pub latest: Vec<(Option<String>, String)>,
    /// Series whose newest generation is not one: the candidates, left to `--mark`.
    pub candidates: Vec<Vec<String>>,
    pub warnings: Vec<Problem>,
    pub unchecked: Vec<(String, String)>,
}

fn problem(code: &'static str, path: impl Into<String>, msg: impl Into<String>) -> Problem {
    Problem::error(code, "5.3", path, msg)
}

/// The address of this library as 5.3 writes it: an `https` address loses its user name and
/// password, the host is in lower case; the form `user@host:path` and local directories are not
/// taken.
pub fn library_address(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let fixed = if let Some(rest) = raw.strip_prefix("https://") {
        // the user and password, only in the part before the path
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        format!("https://{}/{path}", host.to_ascii_lowercase())
    } else if let Some(rest) = raw.strip_prefix("ssh://") {
        let (user, rest) = match rest.split_once('@') {
            Some((u, r)) if !u.contains('/') => (format!("{u}@"), r),
            _ => (String::new(), rest),
        };
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        format!("ssh://{user}{}/{path}", host.to_ascii_lowercase())
    } else if raw.contains(':') && !raw.contains("://") && raw.split(':').next().is_some_and(|h| !h.contains('/')) {
        return Err(format!(
            "'{raw}' has the form user@host:path, which is not rewritten (5.3); give the address as https://… or ssh://…"
        ));
    } else {
        return Err(format!(
            "'{raw}' is not an address others can use: give one of the form https://… or ssh://… (5.3)"
        ));
    };
    match source::address_problem(&fixed) {
        None => Ok(fixed),
        Some(w) => Err(format!("'{raw}' is not an address others can use ({w}) (5.3)")),
    }
}

/// Files under `root` whose names end with `suffix`, outside objects and `.git`.
fn files_ending(root: &Path, suffix: &str) -> Vec<String> {
    // by a list of the directories still to read, not by recursion: no depth runs the stack out
    // (Gemini R8-37)
    let mut out = Vec::new();
    let mut todo: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Some(n) = e.file_name().to_str().map(str::to_string) else { continue };
            let Ok(ft) = e.file_type() else { continue };
            let path = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            if ft.is_dir()
                && n != ".git"
                && !n.starts_with(crate::tmp::PREFIX)
                && name::form(&n) == Form::Other
                && !n.ends_with(toa_core::library::NOTES_SUFFIX)
                && !n.ends_with(toa_core::library::STAMPS_SUFFIX)
            {
                todo.push((e.path(), path));
            } else if ft.is_file() && n.ends_with(suffix) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// The blob id of every plain file under `root`, by its path; links, `.git` and toa's own
/// temporary directories left out.
fn all_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut todo: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Some(n) = e.file_name().to_str().map(str::to_string) else { continue };
            let Ok(ft) = e.file_type() else { continue };
            if n == ".git" || n.starts_with(crate::tmp::PREFIX) || ft.is_symlink() {
                continue;
            }
            let path = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            if ft.is_dir() {
                todo.push((e.path(), path));
            } else if ft.is_file() {
                if let Some(h) = e.metadata().ok().and_then(|m| crate::fs::blob_id_of(&e.path(), m.len()).ok()) {
                    out.insert(path, h);
                }
            }
        }
    }
    out
}

/// An object of the library: its copies and what its files say.
struct Here {
    paths: Vec<String>,
    manifest: Option<Node>,
    history: Option<history::History>,
}

impl Here {
    fn base(&self) -> Option<String> {
        self.manifest.as_ref().and_then(object::base)
    }

    fn ancestors(&self) -> Vec<String> {
        self.history.as_ref().map(|h| h.history.clone()).unwrap_or_default()
    }
}

/// The list beside an object, read leniently.
fn read_list(p: &Path) -> Option<Vec<Line>> {
    let b = crate::fs::read_plain(p, source::MAX_SIDECAR_LIST as u64).ok()?;
    Some(source::read(&b, false, Kind::Other, source::MAX_SIDECAR_LIST, "").lines)
}

/// The library list or one of its volumes, read leniently as one: `latest` and `removed` count.
fn read_library_list(p: &Path) -> Option<Vec<Line>> {
    let b = crate::fs::read_plain(p, source::MAX_VOLUME as u64).ok()?;
    Some(source::read(&b, false, Kind::Library, source::MAX_VOLUME, "").lines)
}

fn first_line<'a>(lines: &'a [Line], name: &str) -> Option<&'a ObjectLine> {
    lines.iter().find_map(|l| match l {
        Line::Object(o) if o.object == name => Some(o),
        _ => None,
    })
}

fn has_local(lines: &[Line]) -> bool {
    lines.iter().any(|l| match l {
        Line::Object(o) => o.sources.iter().any(|s| matches!(s, Source::Local(_))),
        Line::Include(i) => i.sources.iter().any(|s| matches!(s, Source::Local(_))),
        Line::File(_) => true,
    })
}

fn git_addresses(o: &ObjectLine) -> Vec<String> {
    o.sources
        .iter()
        .filter_map(|s| match s {
            Source::Git { git, .. } => Some(git.clone()),
            _ => None,
        })
        .collect()
}

/// Whether `a` is in the lineage of `b` or `b` in that of `a`: one branch (5.2).
fn one_branch(a: &str, b: &str, here: &BTreeMap<String, Here>) -> bool {
    let has = |x: &str, y: &str| here.get(x).is_some_and(|h| h.ancestors().iter().any(|n| n == y));
    has(a, b) || has(b, a)
}

/// The value at a JSON Pointer of a type file, as text.
fn at_pointer(root: &Node, pointer: &str) -> Option<String> {
    let mut n = root;
    for t in pointer.split('/').skip(1) {
        let t = t.replace("~1", "/").replace("~0", "~");
        n = match &n.value {
            manifest::Value::Map(m) => &m.iter().find(|(k, _)| k.text == t)?.1,
            manifest::Value::Seq(v) => v.get(t.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(match &n.value {
        manifest::Value::Str(s) => s.clone(),
        _ => manifest::to_json(n).to_string(),
    })
}

/// Tidy the library at `root` for publication.
pub fn publish(root: &Path, opts: &Options, tools: &Tools) -> Result<Published, Stop> {
    let io = |e: std::io::Error| Stop::Io { message: e.to_string(), restored: true };
    let address = library_address(&opts.to).map_err(|m| Stop::Problems(vec![problem("E_PUBLISH_ADDRESS", "", m)]))?;
    let mut out = Published { address: address.clone(), ..Published::default() };
    let found = seal::scan(root).map_err(io)?;

    // 1. no drafts; no file lines in the lists of the library
    let (here, removed) = read_library(root, &found)?;

    // 2. which lists are tidied this time
    let todo = to_tidy(root, &here, &address, opts, &mut out.public)?;

    // what the workspace reaches with an address: for 5.3 step 5
    let mut elsewhere: BTreeSet<String> = BTreeSet::new();
    for w in opts.lists.iter().filter_map(|l| crate::fetch::read_workspace(l).ok()) {
        for (n, _) in crate::fetch::places_in_checkouts(&w) {
            elsewhere.insert(n);
        }
    }

    let listed = listed_of(opts, &here, &todo)?;

    let mut journal = Journal::new(opts.dry_run);
    let mut seen = Seen::default();

    // 3. the lists beside the objects tidied this time (5.3)
    tidy_lists(root, &here, &address, &todo, &mut journal, &mut seen, &mut out.tidied)?;
    seen_before(root, &here, &listed, &todo, &mut seen);

    // step 5: ancestors others cannot find, of every object listed
    for (n, _) in &listed {
        for a in here[n].ancestors() {
            if !here.contains_key(&a) && !elsewhere.contains(&a) {
                out.public.push(Public::Ancestor { object: n.clone(), ancestor: a });
            }
        }
    }

    // 4. the library list again (5.2)
    let old = read_old_list(root);
    let marks = marks_of(&here, &old, opts, &mut out);
    write_library(root, &here, &removed, &old, &marks, &mut journal, &mut out.library)?;

    // 5. what becomes public
    objects_public(root, &listed, &here, &old, tools, &mut journal, &mut out)?;
    for a in seen.addresses {
        out.public.push(Public::Address(a));
    }
    for n in seen.name_only {
        out.public.push(Public::NameOnly(n));
    }
    match &opts.base {
        Some(b) => {
            let then = all_files(b);
            let now = all_files(root);
            for (p, h) in &now {
                match then.get(p) {
                    None => out.public.push(Public::Changed { path: p.clone(), how: "new" }),
                    Some(x) if x != h => out.public.push(Public::Changed { path: p.clone(), how: "changed" }),
                    _ => {}
                }
            }
        }
        None => out.unchecked.push((
            "the files new or changed since what was published".into(),
            "no --base: objects tidied before and not pushed yet are not among those listed; give --base with a \
             checkout of what was published"
                .into(),
        )),
    }
    for f in journal.finish() {
        out.warnings.push(Problem::warning("W_CLEANUP", "1.2", "", f));
    }
    Ok(out)
}

/// The objects of a library and what their files say, and the objects removed from it with the
/// path they were at, by name.
type Library = (BTreeMap<String, Here>, BTreeMap<String, String>);

/// Step 1 of [`publish`]: what the library holds; no drafts, no file lines in its lists.
fn read_library(root: &Path, found: &seal::Scan) -> Result<Library, Stop> {
    let rel_of = |p: &Path| shown(p.strip_prefix(root).unwrap_or(p));
    let mut problems: Vec<Problem> = found
        .drafts
        .iter()
        .map(|d| {
            Problem::error("E_PUBLISH_DRAFT", "7.2", rel_of(d), "a draft: seal it first, or move it out of the library")
        })
        .collect();
    let mut here: BTreeMap<String, Here> = BTreeMap::new();
    for o in &found.objects {
        let rel = rel_of(o);
        let n = o.file_name().and_then(|x| x.to_str()).unwrap_or("").to_string();
        // the path written into the lists is a path of the library by the rules of names (3.1, 6.2):
        // a directory above the object whose name starts with a dot, or is no name of 3.1, is not
        // written as a source path (5.3)
        if let Some(why) = rel.split('/').find_map(|c| {
            if c.starts_with('.') {
                Some(format!("{c}: a directory that holds an object does not start with a dot (6.2)"))
            } else {
                tree::component_problem(c, false)
            }
        }) {
            problems.push(problem(
                "E_PUBLISH_READ",
                rel.clone(),
                format!("not written as a path of this library: {why}"),
            ));
            continue;
        }
        if let Some(h) = here.get_mut(&n) {
            h.paths.push(rel);
            continue;
        }
        let small = |f: &str| crate::fs::read_plain(&o.join(f), manifest::MAX_BYTES as u64).ok();
        let manifest = small(tree::MANIFEST).and_then(|b| manifest::parse(&b).ok());
        let hist = small(tree::HISTORY).and_then(|b| history::read(&b).ok());
        here.insert(n, Here { paths: vec![rel], manifest, history: hist });
    }
    let mut lists: Vec<String> = found.objects.iter().map(|o| format!("{}{}", rel_of(o), source::SUFFIX)).collect();
    lists.push(source::LIBRARY_LIST.into());
    lists.extend(
        files_ending(root, source::SUFFIX)
            .into_iter()
            .filter(|p| p.starts_with(&format!("{}/", source::LIBRARY_VOLUMES))),
    );
    for l in &lists {
        // read as a list of this machine, which keeps file lines, to find them
        if let Ok(bytes) = crate::fs::read_plain(&root.join(l), source::MAX_VOLUME as u64) {
            let reading = source::read(&bytes, true, Kind::Local, source::MAX_VOLUME, l);
            problems
                .extend(reading.problems.into_iter().filter(|p| p.message.starts_with(source::DUPLICATE_JSON_MEMBER)));
            if reading.lines.iter().any(|x| matches!(x, Line::File(_))) {
                problems.push(Problem::error(
                    "E_PUBLISH_FILE_LINE",
                    "5.3",
                    l.clone(),
                    "a file line, which a list of a library does not hold: it gives a path of this machine; move it into \
                     the workspace list (5.1)",
                ));
            }
        }
    }
    let removed: BTreeMap<String, String> = files_ending(root, toa_core::library::REMOVED_SUFFIX)
        .into_iter()
        .filter_map(|p| {
            let leaf = p.rsplit('/').next()?.strip_suffix(toa_core::library::REMOVED_SUFFIX)?.to_string();
            if !name::is_object_name(&leaf) {
                return None;
            }
            let invalid = crate::fs::read_plain(&root.join(&p), toa_core::library::MAX_REMOVAL)
                .ok()
                .and_then(|bytes| source::read_json(&bytes).err())
                .map(|e| e.to_string());
            if let Some(message) = invalid.filter(|s| s.starts_with(source::DUPLICATE_JSON_MEMBER)) {
                problems.push(Problem::error("E_REMOVAL", "4.2", &p, message).of(leaf.clone()));
            }
            Some((leaf, p.trim_end_matches(toa_core::library::REMOVED_SUFFIX).to_string()))
        })
        .collect();
    if problems.is_empty() {
        Ok((here, removed))
    } else {
        Err(Stop::Problems(problems))
    }
}

/// Step 2 of [`publish`]: which copies' lists are tidied this time, each object with the path of
/// the copy; those tidied for another address are listed as foreign. The objects tidied verify
/// from their files (7.2 step 1).
fn to_tidy(
    root: &Path,
    here: &BTreeMap<String, Here>,
    address: &str,
    opts: &Options,
    public: &mut Vec<Public>,
) -> Result<Vec<(String, String)>, Stop> {
    let mut problems: Vec<Problem> = Vec::new();
    let mut todo: Vec<(String, String)> = Vec::new(); // object, path of the copy
    let mut other_address: BTreeMap<String, usize> = BTreeMap::new();
    let mut own = 0usize;
    for (n, h) in here {
        for p in &h.paths {
            let lines = read_list(&root.join(format!("{p}{}", source::SUFFIX)));
            let first = lines.as_deref().and_then(|l| first_line(l, n));
            let mine = first.and_then(|f| {
                f.sources.iter().find_map(|s| match s {
                    Source::Git { git, path, .. } if source::same_address(git, address) => Some(path.clone()),
                    _ => None,
                })
            });
            let tidied_before =
                lines.as_deref().is_some_and(|l| !has_local(l)) && first.is_some_and(|f| !git_addresses(f).is_empty());
            match (&mine, tidied_before) {
                (Some(_), true) => own += 1,
                (None, true) => {
                    for a in first.map(git_addresses).unwrap_or_default() {
                        *other_address.entry(a).or_default() += 1;
                    }
                }
                _ => {}
            }
            let moved = mine.as_ref().is_some_and(|path| path.as_deref() != Some(p.as_str()));
            let needs = lines.is_none()
                || lines.as_deref().is_some_and(has_local)
                || mine.is_none() && (!tidied_before || opts.new_address)
                || moved;
            // tidied for another address, and not said to have moved: taken as a fork or a
            // contribution brought in, unless most lists are so (below)
            let foreign = mine.is_none() && tidied_before;
            if needs || foreign {
                todo.push((n.clone(), p.clone()));
            }
            if foreign {
                public.push(Public::Foreign { object: n.clone(), from: first.map(git_addresses).unwrap_or_default() });
            }
        }
    }
    let others: usize = other_address.values().sum();
    if !opts.new_address && others > own && others > 0 {
        let seen: Vec<String> = other_address.keys().cloned().collect();
        return Err(Stop::Problems(vec![problem(
            "E_PUBLISH_ADDRESS",
            "",
            format!(
                "most source lists tidied before name this library at another address ({}), not {address}: a typing \
                 error in --to, or did the library move? If it did, or this is the first publication of a fork, add \
                 --new-address",
                seen.join(", ")
            ),
        )]));
    }
    // the objects tidied this time verify from their files (7.2 step 1)
    for (n, p) in &todo {
        match crate::fs::verify_dir(&root.join(p)) {
            Ok(v) if !toa_core::problem::has_errors(&v.problems) => {}
            Ok(v) => problems.extend(v.problems.into_iter().map(|mut x| {
                x.path = if x.path.is_empty() { p.clone() } else { format!("{p}/{}", x.path) };
                x.of(n.clone())
            })),
            Err(e) => problems.push(problem("E_PUBLISH_READ", p.clone(), e.to_string())),
        }
    }
    if problems.is_empty() {
        Ok(todo)
    } else {
        Err(Stop::Problems(problems))
    }
}

/// The objects whose copies [`publish`] lists as public, after the marks asked for are checked.
fn listed_of(
    opts: &Options,
    here: &BTreeMap<String, Here>,
    todo: &[(String, String)],
) -> Result<Vec<(String, String)>, Stop> {
    // what can be checked before writing is checked before writing (docs/toa-commands.md 2.8)
    for m in &opts.mark {
        if !here.contains_key(m) {
            return Err(Stop::Problems(vec![problem(
                "E_PUBLISH_MARK",
                m.clone(),
                format!("{m} is not in this library: only its own objects are marked latest (5.2)"),
            )]));
        }
    }
    // what becomes public: the objects tidied now, and, given a base, every object new against
    // it, tidied before and not pushed yet too (docs/toa-commands.md 3.5)
    let mut listed: Vec<(String, String)> = todo.to_vec();
    if let Some(b) = &opts.base {
        // a base that cannot be read stops it: read as empty, everything would look new
        // (Gemini R8-37)
        let then =
            crate::library::dir_listing(b, &Default::default()).map(|l| crate::library::objects_of(&l)).map_err(
                |e| Stop::Problems(vec![problem("E_PUBLISH_READ", "", format!("the base {}: {e}", b.display()))]),
            )?;
        for (n, h) in here {
            if then.contains(n) {
                continue;
            }
            // every copy of it: each may make something public of its own
            for p in &h.paths {
                if !listed.iter().any(|(x, y)| x == n && y == p) {
                    listed.push((n.clone(), p.clone()));
                }
            }
        }
    }
    Ok(listed)
}

/// The addresses and the names only that the lists [`publish`] writes and lists name.
#[derive(Default)]
struct Seen {
    addresses: BTreeSet<String>,
    name_only: BTreeSet<String>,
}

/// Step 3 of [`publish`]: the lists beside the objects tidied this time (5.3).
fn tidy_lists(
    root: &Path,
    here: &BTreeMap<String, Here>,
    address: &str,
    todo: &[(String, String)],
    journal: &mut Journal,
    seen: &mut Seen,
    tidied: &mut Vec<Tidied>,
) -> Result<(), Stop> {
    for (n, p) in todo {
        let list_rel = format!("{p}{}", source::SUFFIX);
        let list_path = root.join(&list_rel);
        let old = crate::fs::read_plain(&list_path, source::MAX_SIDECAR_LIST as u64).ok();
        let mut lines: Vec<Line> = old
            .as_deref()
            .map(|b| source::read(b, false, Kind::Other, source::MAX_SIDECAR_LIST, "").lines)
            .unwrap_or_default();
        // an object without a list is given one: itself, and what it needs (5.2)
        if first_line(&lines, n).is_none() {
            let mut needed: Vec<Line> = vec![Line::Object(ObjectLine { object: n.clone(), ..Default::default() })];
            let mut machine = seal::Machine::new(&[root.to_path_buf()]);
            for r in seal::needed(here[n].manifest.as_ref(), &mut machine) {
                needed.push(Line::Object(ObjectLine { object: r, ..Default::default() }));
            }
            needed.append(&mut lines);
            lines = needed;
        }
        let before: BTreeSet<String> = lines.iter().map(source::line_text).collect();
        let tidy = tidied_lines(n, p, lines, here, address, seen);
        seen.addresses.insert(address.to_string());
        let after: BTreeSet<String> = tidy.iter().map(source::line_text).collect();
        let text = source::write(&tidy);
        if old.as_deref() != Some(text.as_bytes()) {
            journal.write(&list_path, text.as_bytes()).map_err(|e| journal.fail(e.to_string()))?;
            tidied.push(Tidied {
                list: list_rel,
                added: after.difference(&before).cloned().collect(),
                removed: before.difference(&after).cloned().collect(),
            });
        }
    }
    Ok(())
}

/// The lines of the list beside the copy `p` of `n`, tidied by steps 1 to 4 of 5.3, for
/// [`tidy_lists`]: the object first.
fn tidied_lines(
    n: &str,
    p: &str,
    lines: Vec<Line>,
    here: &BTreeMap<String, Here>,
    address: &str,
    seen: &mut Seen,
) -> Vec<Line> {
    let Seen { addresses, name_only } = seen;
    let mut tidy: Vec<Line> = Vec::new();
    for l in lines {
        match l {
            Line::File(_) => {}
            Line::Include(i) => {
                let had = !i.sources.is_empty();
                let sources: Vec<Source> = i.sources.into_iter().filter(|s| !matches!(s, Source::Local(_))).collect();
                // step 1: an include line whose sources were all local goes
                if had && sources.is_empty() {
                    continue;
                }
                for s in &sources {
                    if let Source::Git { git, .. } = s {
                        addresses.insert(git.clone());
                    }
                }
                tidy.push(Line::Include(IncludeLine { sources, ..i }));
            }
            Line::Object(mut o) => {
                let mut sources: Vec<Source> = Vec::new();
                let in_here = here.get(&o.object);
                // step 2: this library's address and the path now, never a commit; a path of
                // this address written before is replaced, not kept
                if let Some(h) = in_here {
                    // the object of this list: the path of this copy, so that a second copy's
                    // list does not read as moved each time (5.3)
                    let at = if o.object == *n { p.to_string() } else { h.paths[0].clone() };
                    sources.push(Source::Git { git: address.to_string(), commit: None, path: Some(at) });
                }
                // step 3: the git addresses of other places stay
                for s in o.sources {
                    if let Source::Git { git, commit, path } = s {
                        if in_here.is_some() && source::same_address(&git, address) {
                            continue;
                        }
                        addresses.insert(git.clone());
                        sources.push(Source::Git { git, commit, path });
                    }
                }
                sources.truncate(source::MAX_SOURCES);
                o.sources = sources;
                if let Some(h) = in_here {
                    let c = cached_line(&o.object, h.manifest.as_ref());
                    o.base = c.base;
                    o.dependencies = c.dependencies;
                    o.license = c.license;
                } else if o.sources.is_empty() {
                    // step 4: only its name stays
                    o.label = None;
                    o.base = None;
                    o.dependencies = None;
                    o.license = None;
                    o.group = None;
                    name_only.insert(o.object.clone());
                }
                o.removed = false;
                o.latest = false; // it counts only in the library list (5.2)
                if o.object == *n {
                    tidy.insert(0, Line::Object(o));
                } else {
                    tidy.push(Line::Object(o));
                }
            }
        }
    }
    tidy
}

/// The lists of the objects tidied before and not pushed yet: what they make public too, for
/// [`publish`].
fn seen_before(
    root: &Path,
    here: &BTreeMap<String, Here>,
    listed: &[(String, String)],
    todo: &[(String, String)],
    seen: &mut Seen,
) {
    let Seen { addresses, name_only } = seen;
    for (n, p) in listed.iter().filter(|(n, _)| !todo.iter().any(|(t, _)| t == n)) {
        let Some(lines) = read_list(&root.join(format!("{p}{}", source::SUFFIX))) else { continue };
        for l in lines {
            match l {
                Line::Include(i) => addresses.extend(i.sources.iter().filter_map(|s| match s {
                    Source::Git { git, .. } => Some(git.clone()),
                    _ => None,
                })),
                Line::Object(o) => {
                    addresses.extend(o.sources.iter().filter_map(|s| match s {
                        Source::Git { git, .. } => Some(git.clone()),
                        _ => None,
                    }));
                    if o.sources.is_empty() && !here.contains_key(&o.object) && o.object != *n {
                        name_only.insert(o.object.clone());
                    }
                }
                Line::File(_) => {}
            }
        }
    }
}

/// The library list as it was, for [`publish`]: its lines, its volumes and its objects.
struct OldList {
    lines: Vec<Line>,
    volumes: Vec<String>,
    objects: Vec<ObjectLine>,
}

fn read_old_list(root: &Path) -> OldList {
    let old_lines = read_library_list(&root.join(source::LIBRARY_LIST)).unwrap_or_default();
    let old_volumes: Vec<String> = files_ending(root, source::SUFFIX)
        .into_iter()
        .filter(|p| p.starts_with(&format!("{}/", source::LIBRARY_VOLUMES)))
        .collect();
    let mut all_old: Vec<Line> = old_lines.clone();
    for v in &old_volumes {
        all_old.extend(read_library_list(&root.join(v)).unwrap_or_default());
    }
    let old_objects = source::merged_objects(&all_old);
    OldList { lines: old_lines, volumes: old_volumes, objects: old_objects }
}

/// The objects of the library marked latest (5.2), for [`publish`]: the marks of the list kept,
/// moved by `--latest`, taken by `--unmark` and given by `--mark`.
fn marks_of(here: &BTreeMap<String, Here>, old: &OldList, opts: &Options, out: &mut Published) -> BTreeSet<String> {
    let old_objects = &old.objects;
    let old_of = |n: &str| old_objects.iter().find(|o| o.object == n);
    let mut marks: BTreeSet<String> =
        old_objects.iter().filter(|o| o.latest && here.contains_key(&o.object)).map(|o| o.object.clone()).collect();
    for m in old_objects.iter().filter(|o| o.latest && !here.contains_key(&o.object)) {
        out.warnings.push(Problem::warning(
            "W_LATEST_GONE",
            "5.2",
            source::LIBRARY_LIST,
            format!("{} was marked latest and is not in the library any more: the mark is taken away", m.object),
        ));
    }
    // --latest: each marked series to its newest generation; new series get one
    if opts.latest {
        // the ends of a series: no other of it has them in its history. One end is the newest;
        // several are branches, each newer than what they share, none of the others (3.4)
        let newest = |set: &BTreeSet<&String>| -> Vec<String> {
            set.iter()
                .filter(|n| !set.iter().any(|x| x != *n && here[x.as_str()].ancestors().contains(n)))
                .map(|n| (*n).clone())
                .collect()
        };
        for m in marks.clone() {
            let series: BTreeSet<&String> =
                here.keys().filter(|x| *x == &m || here[x.as_str()].ancestors().contains(&m)).collect();
            let top = newest(&series);
            if top.len() == 1 && top[0] != m {
                marks.remove(&m);
                marks.insert(top[0].clone());
                out.latest.push((Some(m), top[0].clone()));
            } else if top.len() > 1 {
                out.candidates.push(top);
            }
        }
        // new series: no object of it in the list before, none marked
        let firsts: Vec<&String> =
            here.keys().filter(|n| here[n.as_str()].base().is_none_or(|b| !here.contains_key(&b))).collect();
        for f in firsts {
            let series: BTreeSet<&String> =
                here.keys().filter(|x| *x == f || here[x.as_str()].ancestors().contains(f)).collect();
            if series.iter().any(|x| old_of(x).is_some() || marks.contains(*x)) {
                continue;
            }
            let top = newest(&series);
            if top.len() == 1 {
                marks.insert(top[0].clone());
                out.latest.push((None, top[0].clone()));
            } else {
                out.candidates.push(top);
            }
        }
    }
    for m in &opts.unmark {
        if marks.remove(m) {
            out.latest.push((Some(m.clone()), String::new()));
        }
    }
    for m in &opts.mark {
        for other in marks.clone() {
            if &other != m && one_branch(&other, m, here) {
                marks.remove(&other);
                out.latest.push((Some(other), String::new()));
            }
        }
        if marks.insert(m.clone()) {
            out.latest.push((None, m.clone()));
        }
    }
    out.latest.retain(|(from, to)| !(to.is_empty() && from.as_ref().is_some_and(|f| marks.contains(f))));
    marks
}

/// Step 4 of [`publish`]: the library list again (5.2), in volumes if it was.
fn write_library(
    root: &Path,
    here: &BTreeMap<String, Here>,
    removed: &BTreeMap<String, String>,
    old: &OldList,
    marks: &BTreeSet<String>,
    journal: &mut Journal,
    library: &mut Vec<(String, usize)>,
) -> Result<(), Stop> {
    let OldList { lines: old_lines, volumes: old_volumes, objects: old_objects } = old;
    let old_of = |n: &str| old_objects.iter().find(|o| o.object == n);
    let names: BTreeSet<&String> = here.keys().chain(removed.keys()).collect();
    let mut object_lines: Vec<Line> = Vec::new();
    for n in names {
        let line = if let Some(h) = here.get(n) {
            // a removed object put back: one line, the object's (docs/toa-commands.md 3.5)
            let c = cached_line(n, h.manifest.as_ref());
            let old = old_of(n);
            ObjectLine {
                object: n.clone(),
                label: old.and_then(|o| o.label.clone()).or_else(|| label_beside(root, n, &h.paths[0])),
                base: c.base,
                dependencies: c.dependencies,
                license: c.license,
                group: old.and_then(|o| o.group.clone()),
                removed: false,
                latest: marks.contains(n),
                sources: h.paths.iter().take(source::MAX_SOURCES).map(|p| Source::Local(p.clone())).collect(),
            }
        } else {
            let old = old_of(n);
            ObjectLine {
                object: n.clone(),
                label: old.and_then(|o| o.label.clone()),
                group: old.and_then(|o| o.group.clone()),
                removed: true,
                sources: vec![Source::Local(removed[n].clone())],
                ..Default::default()
            }
        };
        object_lines.push(Line::Object(line));
    }
    // the include lines kept, without the local sources of this machine: a list of the library
    // is included without sources, and a library's lists name no place of a machine (5.3, 6.4
    // item 6; Fable r7-34); a line whose sources were all local goes
    let kept_includes: Vec<Line> = old_lines
        .iter()
        .filter_map(|l| match l {
            Line::Include(i) if !i.include.starts_with(&format!("{}/", source::LIBRARY_VOLUMES)) => {
                let had = !i.sources.is_empty();
                let mut i = i.clone();
                i.sources.retain(|s| !matches!(s, Source::Local(_)));
                (!had || !i.sources.is_empty()).then_some(Line::Include(i))
            }
            _ => None,
        })
        .collect();
    let mut writes: Vec<(String, Vec<Line>)> = Vec::new();
    if old_volumes.is_empty() {
        let mut lines = kept_includes;
        lines.extend(object_lines);
        writes.push((source::LIBRARY_LIST.into(), lines));
    } else {
        // in volumes, by the first two digits of the hash (5.2)
        let mut by: BTreeMap<String, Vec<Line>> = BTreeMap::new();
        for l in object_lines {
            if let Line::Object(o) = &l {
                let h = name::split(&o.object).map(|(_, h)| h[..2].to_string()).unwrap_or_default();
                by.entry(h).or_default().push(l);
            }
        }
        let mut top: Vec<Line> = by
            .keys()
            .map(|h| {
                Line::Include(IncludeLine {
                    include: format!("{}/{h}{}", source::LIBRARY_VOLUMES, source::SUFFIX),
                    ..Default::default()
                })
            })
            .collect();
        top.extend(kept_includes);
        writes.push((source::LIBRARY_LIST.into(), top));
        for (h, lines) in by {
            writes.push((format!("{}/{h}{}", source::LIBRARY_VOLUMES, source::SUFFIX), lines));
        }
        for v in old_volumes {
            if !writes.iter().any(|(p, _)| p == v) {
                journal.remove(&root.join(v)).map_err(|e| journal.fail(e.to_string()))?;
                library.push((v.clone(), 0));
            }
        }
    }
    for (rel, lines) in writes {
        let text = source::write(&lines);
        library.push((rel.clone(), lines.len() + 1));
        let p = root.join(&rel);
        if crate::fs::read_plain(&p, source::MAX_VOLUME as u64).ok().as_deref() == Some(text.as_bytes()) {
            continue;
        }
        journal.write(&p, text.as_bytes()).map_err(|e| journal.fail(e.to_string()))?;
    }
    Ok(())
}

/// Step 5 of [`publish`]: what the objects listed make public.
fn objects_public(
    root: &Path,
    listed: &[(String, String)],
    here: &BTreeMap<String, Here>,
    old: &OldList,
    tools: &Tools,
    journal: &mut Journal,
    out: &mut Published,
) -> Result<(), Stop> {
    let old_objects = &old.objects;
    let old_of = |n: &str| old_objects.iter().find(|o| o.object == n);
    for (n, p) in listed {
        let dir = root.join(p);
        let c = crate::fs::read_dir(&dir).map_err(|e| journal.fail(e.to_string()))?;
        let bytes: u64 = c.files.iter().map(|(_, b)| b.len() as u64).sum();
        let label = label_beside(root, n, p).or_else(|| old_of(n).and_then(|o| o.label.clone()));
        out.public.push(Public::Object { name: n.clone(), label, files: c.files.len(), bytes });
        if let Some(m) = &here[n].manifest {
            for f in object::dependencies(m).file {
                out.public.push(Public::FileDep {
                    object: n.clone(),
                    file: f.file.clone(),
                    matches: f.matches.clone(),
                    sha256: f.sha256.clone(),
                });
            }
            for d in object::dependencies(m).objects() {
                if !here.contains_key(&d) {
                    out.public.push(Public::ExternalDep { object: n.clone(), dependency: d });
                }
            }
        }
        let prefix = name::prefix_of(n).unwrap_or("");
        let tf = tree::type_file(prefix);
        if let Some(t) = c.files.iter().find(|(f, _)| *f == tf).and_then(|(_, b)| manifest::parse_as(b, &tf).ok()) {
            match tools.schema(prefix) {
                Ok(s) => {
                    for ptr in s.marks(&t).disclose {
                        if let Some(v) = at_pointer(&t, &ptr) {
                            out.public.push(Public::Disclose {
                                object: n.clone(),
                                path: format!("{tf}:{ptr}"),
                                value: v,
                            });
                        }
                    }
                }
                Err(why) => out
                    .unchecked
                    .push((format!("{n}: the values of {tf} to list before publishing (toaDisclose)"), why)),
            }
        }
    }
    Ok(())
}

/// The label the list beside the copy `p` of `n` gives it.
fn label_beside(root: &Path, n: &str, p: &str) -> Option<String> {
    first_line(&read_list(&root.join(format!("{p}{}", source::SUFFIX)))?, n)?.label.clone()
}

#[cfg(test)]
mod tests {
    use super::library_address;

    #[test]
    fn addresses_as_5_3_writes_them() {
        assert_eq!(library_address("https://me:pw@GitHub.com/a/b.git").unwrap(), "https://github.com/a/b.git");
        assert_eq!(library_address("ssh://git@Host.example.org/x").unwrap(), "ssh://git@host.example.org/x");
        assert!(library_address("git@github.com:a/b.git").is_err());
        assert!(library_address("../lib").is_err());
        // an @ in the path is no user: the host stays, and the address is refused for its path
        let a = library_address("https://good.example/org/r@evil.example/p");
        assert!(a.as_ref().is_err_and(|m| m.contains("the path of an address")), "{a:?}");
    }
}
