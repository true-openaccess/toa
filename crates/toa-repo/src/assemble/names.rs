//! The trees of a run, the subcircuits each object defines, the run's names for them and the files
//! rewritten with them (7.6 steps 1 and 5).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use toa_core::manifest::Node;
use toa_core::object;
use toa_core::Problem;
use toa_types::netlist::{self, Lang};
use toa_types::places::{self, Body, Kind};

use super::{apply, match_file, quoted, shown, stop, unsafe_path, CheckOnly, Found, Hashes, LocalFiles, Objects};

/// A replacement in a text: from, to, and what goes there.
pub(super) type Rep = (usize, usize, String);

/// The run's name of each definition, by object and name in lower case.
type Names = BTreeMap<(String, String), String>;

/// The files of each object, by object name: path and text.
pub(super) type Files = BTreeMap<String, Vec<(String, String)>>;

/// The objects of the trees by the names they are named by; and the names of the first tree.
type Walked = (BTreeMap<String, Found>, Vec<String>);

/// The dependency trees of `starts` and of `adp` (7.6 step 1): each object found once. The names
/// of the first tree, in the order walked, are returned too.
pub(super) fn walk(objects: &mut dyn Objects, starts: &[&Found], adp: Option<&Found>) -> Result<Walked, Vec<Problem>> {
    let mut tree: BTreeMap<String, Found> = BTreeMap::new();
    let mut first_tree: Vec<String> = Vec::new();
    let mut problems = Vec::new();
    for (i, start) in starts.iter().copied().chain(adp).enumerate() {
        let mut todo = vec![start.name.clone()];
        let mut seen: BTreeSet<String> = BTreeSet::new();
        while let Some(n) = todo.pop() {
            if !seen.insert(n.clone()) {
                continue;
            }
            if i == 0 {
                first_tree.push(n.clone());
            }
            let f = match tree.get(&n) {
                Some(f) => f.clone(),
                None if n == start.name => (*start).clone(),
                None => match objects.find(&n) {
                    Ok(f) => f,
                    Err(m) => {
                        problems.push(stop("E_RUN_FIND", &n, format!("in the dependency tree: {m}")));
                        continue;
                    }
                },
            };
            // an object of someone else's: its type file by its field definition, not only its
            // hash (the paths and names in it are used below)
            // (a draft is the user's own, being tried out: it is checked when it is sealed)
            if let Some(t) = f.type_file.as_ref().filter(|_| !f.is_draft()) {
                let none = crate::tools::Tools::in_dirs(Vec::new());
                for x in crate::seal::definition_problems(f.prefix(), &none, &f.manifest, t, "", true) {
                    if x.is_error() {
                        problems.push(stop(
                            "E_RUN_FIELD",
                            format!("{}:{}", f.name, x.path.trim_start_matches('/')),
                            x.message,
                        ));
                    }
                }
            }
            let rel = object::dependencies(&f.manifest);
            if !rel.other.is_empty() {
                problems.push(stop(
                    "E_RUN_COLUMN",
                    &f.name,
                    format!(
                        "dependencies has columns this tool does not know ({}): what else it needs cannot be told (3.3.1)",
                        rel.other.join(", ")
                    ),
                ));
            }
            todo.extend(rel.objects());
            tree.insert(n, f);
        }
    }
    if problems.is_empty() {
        Ok((tree, first_tree))
    } else {
        Err(problems)
    }
}

/// The subcircuits and modules each object defines, by object and name in lower case; and, by
/// name in lower case, the objects defining it with the name as written. Two definitions in one
/// object that differ only in case stop it (7.6).
#[allow(clippy::type_complexity)]
pub(super) fn bodies_of(
    files: &Files,
) -> Result<(BTreeMap<(String, String), Body>, BTreeMap<String, Vec<(String, String)>>), Vec<Problem>> {
    let mut problems = Vec::new();
    let mut bodies: BTreeMap<(String, String), Body> = BTreeMap::new();
    let mut defined: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (n, fs) in files {
        let mut mine: BTreeMap<String, String> = BTreeMap::new();
        for (p, t) in fs {
            for b in places::bodies(p, t) {
                let low = b.name.to_ascii_lowercase();
                if let Some(other) = mine.get(&low) {
                    problems.push(stop(
                        "E_RUN_NAMES",
                        format!("{n}:{p}"),
                        if *other == b.name {
                            format!("{} is defined twice in the object", b.name)
                        } else {
                            format!("{} and {other} differ only in case: in a run they are one name (7.6)", b.name)
                        },
                    ));
                    continue;
                }
                mine.insert(low.clone(), b.name.clone());
                defined.entry(low.clone()).or_default().push((n.clone(), b.name.clone()));
                bodies.insert((n.clone(), low), b);
            }
        }
    }
    if problems.is_empty() {
        Ok((bodies, defined))
    } else {
        Err(problems)
    }
}

/// The names of a run (7.6): of each definition, and of the `subckt` of each circuit; the same
/// algorithm for `toa-tpl assemble` (with the testbench and its `socket`) and `toa-ckt assemble`
/// (the tree of one circuit, no `socket`).
pub struct Naming {
    names: Names,
    /// Each definition's name as written, by object and name in lower case.
    written: BTreeMap<(String, String), String>,
    /// The run's name of the `subckt` of each circuit.
    pub subckt_of: BTreeMap<String, String>,
    /// The `uses` of each object, by key in lower case (no two differ only in case): the key as
    /// written, and the circuit. Looked up, never searched (codex-14).
    uses: BTreeMap<String, std::collections::HashMap<String, (String, String)>>,
}

impl Naming {
    pub(super) fn of(
        tree: &BTreeMap<String, Found>,
        defined: &BTreeMap<String, Vec<(String, String)>>,
        circuits: &[String],
        socket_low: Option<&str>,
    ) -> Result<Naming, Vec<Problem>> {
        let one = |m: String| vec![stop("E_RUN", "", m)];
        let is_socket = |low: &str| socket_low == Some(low);
        let mut names: Names = BTreeMap::new();
        for (low, defs) in defined {
            for (n, nm) in defs {
                let run = if defs.len() == 1 && !is_socket(low) {
                    nm.clone()
                } else {
                    format!("{nm}__{}", &tree[n].hash()[..8.min(tree[n].hash().len())])
                };
                names.insert((n.clone(), low.clone()), run);
            }
        }
        let clashes = |names: &Names| -> BTreeSet<String> {
            let mut seen: BTreeMap<String, usize> = BTreeMap::new();
            for v in names.values() {
                *seen.entry(v.to_ascii_lowercase()).or_default() += 1;
            }
            if let Some(s) = socket_low {
                *seen.entry(s.to_string()).or_default() += 1;
            }
            seen.into_iter().filter(|(_, c)| *c > 1).map(|(k, _)| k).collect()
        };
        let c = clashes(&names);
        if !c.is_empty() {
            for ((n, low), v) in names.iter_mut() {
                if c.contains(&v.to_ascii_lowercase()) && v.to_ascii_lowercase() != *low {
                    let orig = defined[low].iter().find(|(o, _)| o == n).map(|(_, x)| x.clone()).unwrap_or_default();
                    *v = format!("{orig}__{}", tree[n].hash());
                }
            }
            let c = clashes(&names);
            if !c.is_empty() {
                return Err(one(format!(
                    "the names {} are still the same after renaming: the run cannot tell them apart",
                    c.into_iter().collect::<Vec<_>>().join(", ")
                )));
            }
        }
        let mut problems = Vec::new();
        let mut subckt_of: BTreeMap<String, String> = BTreeMap::new();
        for n in circuits {
            let s = tree[n].tf_str("subckt").unwrap_or("");
            match names.get(&(n.clone(), s.to_ascii_lowercase())) {
                Some(r) => {
                    subckt_of.insert(n.clone(), r.clone());
                }
                None => problems.push(stop(
                    "E_RUN_SUBCKT",
                    n,
                    format!("its subckt {s} is not defined in the files of files.netlist"),
                )),
            }
        }
        // two keys of uses that differ only in case name one subcircuit of the run twice
        for (n, f) in tree {
            let keys: Vec<&str> =
                f.tf("uses").and_then(Node::as_map).unwrap_or(&[]).iter().map(|(k, _)| k.text.as_str()).collect();
            // the keys so far, without regard to case: no look at each earlier one (codex-14)
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for k in &keys {
                if !seen.insert(k.to_ascii_lowercase()) {
                    problems.push(stop(
                        "E_RUN_SUBCKT",
                        n,
                        format!("uses has {k} twice, differing only in case: the run cannot tell them apart"),
                    ));
                }
                // a key of uses is defined by the circuit it names, never in this object too: an
                // object sealed with -f past 13.4 item 5 is not assembled (Fable r7-30)
                if defined.get(&k.to_ascii_lowercase()).is_some_and(|d| d.iter().any(|(o, _)| o == n)) {
                    problems.push(stop(
                        "E_RUN_SUBCKT",
                        n,
                        format!("{k} is a key of uses and is defined in this object too: the run cannot tell which is meant (13.4 item 5)"),
                    ));
                }
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let uses = tree
            .iter()
            .map(|(n, f)| {
                let u = f
                    .tf("uses")
                    .and_then(Node::as_map)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|(k, v)| {
                        v.as_str().map(|v| (k.text.to_ascii_lowercase(), (k.text.clone(), v.to_string())))
                    })
                    .collect();
                (n.clone(), u)
            })
            .collect();
        let written = defined
            .iter()
            .flat_map(|(low, defs)| defs.iter().map(move |(n, nm)| ((n.clone(), low.clone()), nm.clone())))
            .collect();
        Ok(Naming { names, written, subckt_of, uses })
    }

    /// The run's name of what `n` defines as `nm`, only when renaming changes it: a definition
    /// that keeps its name is left as it is written, whatever its case (7.6).
    fn renamed(&self, n: &str, nm: &str) -> Option<String> {
        let key = (n.to_string(), nm.to_ascii_lowercase());
        let (run, written) = (self.names.get(&key)?, self.written.get(&key)?);
        (run != written).then(|| run.clone())
    }

    /// The `uses` of `n`: key in lower case to the circuit.
    pub(super) fn uses_of(&self, n: &str) -> BTreeMap<String, String> {
        self.uses.get(n).map(|u| u.iter().map(|(low, (_, c))| (low.clone(), c.clone())).collect()).unwrap_or_default()
    }

    /// The run's name of a master `m` instantiated in a file of `n`, when it changes (7.6): its own
    /// definition renamed, or the `subckt` of the circuit a key of `uses` names. An instance is
    /// matched to a definition as its language matches names: as written in Spectre and
    /// Verilog-A, without regard to case in SPICE (`spice`). A name not changed is left as it is,
    /// whatever its case.
    fn master_name(&self, n: &str, m: &str, spice: bool) -> Option<String> {
        let low = m.to_ascii_lowercase();
        let same = |written: &str| if spice { written.eq_ignore_ascii_case(m) } else { written == m };
        let key = (n.to_string(), low.clone());
        if let (Some(run), Some(written)) = (self.names.get(&key), self.written.get(&key)) {
            if !same(written) {
                return None;
            }
            return (run != written).then(|| run.clone());
        }
        let (written, c) = self.uses.get(n)?.get(&low)?;
        if !same(written) {
            return None;
        }
        self.subckt_of.get(c).filter(|r| r.as_str() != m).cloned()
    }
}

/// What renaming changes (7.6): the definitions renamed, the files rewritten and their text.
pub(super) struct Rewritten {
    /// The object, the name, the name in the run.
    pub(super) renamed: Vec<(String, String, String)>,
    pub(super) rewrite: BTreeSet<(String, String)>,
    /// Path in the run directory, text.
    pub(super) written: Vec<(String, String)>,
    /// The paths that would be written into a copy and cannot be ([`unsafe_path`]).
    pub(super) bad: Vec<String>,
}

pub(super) fn src_of(f: &Found) -> String {
    format!("src/{}-{}", f.prefix(), f.hash())
}

fn abs_in(f: &Found, p: &str) -> String {
    let d = std::path::absolute(&f.dir).unwrap_or_else(|_| f.dir.clone());
    shown(&d.join(p))
}

impl Rewritten {
    /// Where the run finds a file of `n`: its copy when rewritten, else in the object directory.
    pub(super) fn path_of(&self, tree: &BTreeMap<String, Found>, n: &str, p: &str) -> String {
        if self.rewrite.contains(&(n.to_string(), p.to_string())) {
            format!("{}/{p}", src_of(&tree[n]))
        } else {
            abs_in(&tree[n], p)
        }
    }
}

/// The files that change: the definitions and masters renamed, the `extra` replacements (the
/// probes, the Monte Carlo statement), and the files including any of these, up to those
/// `files.netlist` lists; relative includes of files not rewritten become absolute paths.
pub(super) fn rewrites(
    tree: &BTreeMap<String, Found>,
    files: &Files,
    defined: &BTreeMap<String, Vec<(String, String)>>,
    naming: &Naming,
    extra: Vec<((String, String), Vec<Rep>)>,
) -> Rewritten {
    let mut renamed = Vec::new();
    for ((n, low), run) in &naming.names {
        let orig = defined[low].iter().find(|(o, _)| o == n).map(|(_, x)| x.clone()).unwrap_or_default();
        if *run != orig {
            renamed.push((tree[n].name.clone(), orig, run.clone()));
        }
    }
    let mut reps: BTreeMap<(String, String), Vec<Rep>> = BTreeMap::new();
    let mut includes: BTreeMap<(String, String), Vec<places::Place>> = BTreeMap::new();
    for (n, fs) in files {
        for (p, t) in fs {
            let key = (n.clone(), p.clone());
            for pl in places::places(p, t) {
                match pl.kind {
                    Kind::Definition => {
                        if let Some(r) = naming.renamed(n, &pl.text).filter(|r| *r != pl.text) {
                            reps.entry(key.clone()).or_default().push((pl.start, pl.end, r));
                        }
                    }
                    Kind::Master => {
                        // as the statement's language matches names, `simulator lang=` too (7.6)
                        let spice = pl.lang == Lang::Spice;
                        if let Some(r) = naming.master_name(n, &pl.text, spice).filter(|r| *r != pl.text) {
                            reps.entry(key.clone()).or_default().push((pl.start, pl.end, r));
                        }
                    }
                    Kind::Include => includes.entry(key.clone()).or_default().push(pl),
                }
            }
        }
    }
    // the files of `extra` are always written into the run directory, replaced in or not: the
    // first netlist of the testbench is always copied (7.6)
    let mut always: BTreeSet<(String, String)> = BTreeSet::new();
    for (k, v) in extra {
        always.insert(k.clone());
        reps.entry(k).or_default().extend(v);
    }
    // a file is rewritten when it changes, or includes one that is rewritten
    let mut rewrite: BTreeSet<(String, String)> =
        reps.iter().filter(|(k, v)| !v.is_empty() || always.contains(*k)).map(|(k, _)| k.clone()).collect();
    // the files that include each file, so that each include is followed once, up from the files
    // rewritten (codex-14)
    let mut included_by: BTreeMap<(String, String), Vec<&(String, String)>> = BTreeMap::new();
    for (key, incs) in &includes {
        for i in incs {
            if let Ok(t) = netlist::resolve(&key.1, &i.text) {
                included_by.entry((key.0.clone(), t)).or_default().push(key);
            }
        }
    }
    let mut todo: Vec<(String, String)> = rewrite.iter().cloned().collect();
    while let Some(t) = todo.pop() {
        for &key in included_by.get(&t).into_iter().flatten() {
            if rewrite.insert(key.clone()) {
                todo.push(key.clone());
            }
        }
    }
    let mut written: Vec<(String, String)> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for key in &rewrite {
        let (n, p) = key;
        let f = &tree[n];
        let Some((_, t)) = files[n].iter().find(|(x, _)| x == p) else { continue };
        let mut r = reps.get(key).cloned().unwrap_or_default();
        for i in includes.get(key).cloned().unwrap_or_default() {
            let Ok(target) = netlist::resolve(p, &i.text) else { continue };
            if rewrite.contains(&(n.clone(), target.clone())) || !f.dir.join(&target).is_file() {
                continue;
            }
            // the whole word, quotes and all, by the path in quotes: a path with a space in it stays one
            let at = abs_in(f, &target);
            if unsafe_path(&at) {
                bad.push(at.clone());
            }
            r.push((i.word.0, i.word.1, quoted(&at)));
        }
        written.push((format!("{}/{p}", src_of(f)), apply(t, r)));
    }
    Rewritten { renamed, rewrite, written, bad }
}

/// The objects of a tree: as named, object name, directory.
pub(super) fn objects_of(tree: &BTreeMap<String, Found>) -> Vec<(String, String, PathBuf)> {
    tree.values().map(|f| (f.name.clone(), f.hashed.clone(), f.dir.clone())).collect()
}

/// The files of the trees only for checking and drawing: the file dependencies of each object
/// (device definition files; matched, or reported when they cannot be, never stopping), and the
/// `symbol.rnl` of each module definition.
pub(super) fn check_only_of(
    tree: &BTreeMap<String, Found>,
    map: Option<&LocalFiles>,
    hashes: &mut Hashes,
    mapped: &mut BTreeMap<String, BTreeSet<PathBuf>>,
    notices: &mut Vec<String>,
) -> Vec<CheckOnly> {
    let mut out = Vec::new();
    for f in tree.values() {
        for item in object::dependencies(&f.manifest).file {
            let mut c = CheckOnly {
                what: "device",
                object: f.hashed.clone(),
                file: item.file.clone(),
                path: None,
                sha256: None,
            };
            match map {
                None => {
                    notices.push(format!("{}: {} is not matched: no file lines in the workspace", f.name, item.file))
                }
                Some(lf) => match match_file(lf, &f.name, &item, hashes) {
                    Ok(m) => {
                        c.sha256 = hashes.sha256(&m.path).ok();
                        c.path = Some(shown(&m.path));
                        mapped.entry(item.file.clone()).or_default().insert(m.path);
                    }
                    Err(why) => notices.push(format!("{}: {why} (not needed by the simulation)", f.name)),
                },
            }
            out.push(c);
        }
        if f.prefix() == "ifc" && f.dir.join("symbol.rnl").is_file() {
            out.push(CheckOnly {
                what: "symbol",
                object: f.hashed.clone(),
                file: "symbol.rnl".into(),
                path: Some(abs_in(f, "symbol.rnl")),
                sha256: hashes.sha256(&f.dir.join("symbol.rnl")).ok(),
            });
        }
    }
    for (f, ps) in mapped.iter() {
        if ps.len() > 1 {
            notices.push(format!(
                "{f} is matched to different files here: {} (3.3.2)",
                ps.iter().map(|p| shown(p)).collect::<Vec<_>>().join(", ")
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a name that changes is rewritten, and an instance is matched to a definition as its
    /// language matches names (7.6, Annex D).
    #[test]
    fn instances_by_the_language() {
        let k = |n: &str, low: &str| (n.to_string(), low.to_string());
        let naming = Naming {
            names: [(k("a", "amp"), "Amp__0123abcd".to_string()), (k("a", "bias"), "Bias".to_string())].into(),
            written: [(k("a", "amp"), "Amp".to_string()), (k("a", "bias"), "Bias".to_string())].into(),
            subckt_of: [("c".to_string(), "latch".to_string())].into(),
            uses: [("a".to_string(), [("latch".to_string(), ("Latch".to_string(), "c".to_string()))].into())].into(),
        };
        // renamed: an instance written as defined, or in SPICE in any case
        assert_eq!(naming.master_name("a", "Amp", false).as_deref(), Some("Amp__0123abcd"));
        assert_eq!(naming.master_name("a", "amp", false), None, "Spectre: amp is not Amp");
        assert_eq!(naming.master_name("a", "AMP", true).as_deref(), Some("Amp__0123abcd"));
        // not renamed: left as written, whatever its case
        assert_eq!(naming.master_name("a", "BIAS", true), None);
        assert_eq!(naming.master_name("a", "Bias", false), None);
        // a key of uses: the circuit's subckt in the run
        assert_eq!(naming.master_name("a", "Latch", false).as_deref(), Some("latch"));
        assert_eq!(naming.master_name("a", "LATCH", false), None);
        assert_eq!(naming.master_name("a", "LATCH", true).as_deref(), Some("latch"));
        // a definition is rewritten only when renamed: `.ends BIAS` of a `bias` that keeps its
        // name stays as it is written (review 8, S19; Gemini R8-44)
        assert_eq!(naming.renamed("a", "BIAS"), None);
        assert_eq!(naming.renamed("a", "amp").as_deref(), Some("Amp__0123abcd"));
    }
}
