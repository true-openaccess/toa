//! Assembling a run (7.6, Annex D): the input of one run, a test of a test plan or the input an
//! evidence record writes out, made into a directory a simulator runs directly.
//!
//! What is done, in order; anything that cannot be done or told stops it, and nothing is written:
//!
//! 1. The circuit netlist tested (`dut`), the testbench (`tbn`) and the adapter (`adp`) are
//!    found, and their dependency trees, each object once and verified from its files first
//!    (7.4). An object whose `dependencies` has a column this tool does not know stops it (3.3.1).
//! 2. The language: the testbench's first netlist decides (Annex D.1); a file of the run in a
//!    language the run cannot include stops it, as do results in a format the simulator binding
//!    does not write.
//! 3. The input against the testbench: probes exactly its probes, parameters and options only
//!    its own, every parameter with a value; its netlists declare none of its parameters and set
//!    none of its options; the subcircuit of the circuit tested has no parameter without a
//!    default (13.2).
//! 4. The files of the run: `models` and the files the plan or record lists beyond them, matched
//!    to files of this machine by the local file map in three tiers and checked by `match` and
//!    `sha256`; the other file dependencies of the trees are matched and reported, not needed.
//! 5. The names of subcircuits and modules (case ignored): a name one object defines stays,
//!    others become `<name>__<8 hex>`, then 40 hex, then stop; instances of a `uses` key take the
//!    run's name of that circuit's `subckt`.
//! 6. The wrapper subcircuit `socket`, the probes as full paths (each net found in the circuit
//!    tested), and a Monte Carlo statement around the analyses when `statistics` is there.
//! 7. Written: the files that change, under `src/<prefix>-<hash>/`, and the top file; everything
//!    else is included from the object directories.
//!
//! A draft may be assembled for debugging; where the hash of an object name is used, a draft
//! uses the name sealing it now would give ([`crate::seal::freeze`] with `names_only`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{json, Value as J};
use toa_core::manifest::{self, Node};
use toa_core::object::FileItem;
use toa_core::{name, tree, Problem};
use toa_types::netlist::{self, Lang};
use toa_types::Pin;

mod input;
mod local;
mod names;
mod relative;
mod run;

pub use input::{scalar, Input, Model, Owner, Scalar, Statistics};
pub use local::match_file;
pub use local::{Hashes, LocalEntry, LocalFiles, Matched, Unmatched};
pub use names::Naming;
use names::{bodies_of, check_only_of, objects_of, rewrites, walk, Files, Rep, Rewritten};
pub use relative::{assemble_circuit_relative, RelativeCircuit, RelativeFormat};
pub use run::assemble;

/// The name of the Monte Carlo statement (Annex D.2).
pub(crate) const MC_STATEMENT: &str = "toaMonteCarlo";

fn stop(code: &'static str, at: impl Into<String>, m: impl Into<String>) -> Problem {
    Problem::error(code, "7.6", at, m)
}

fn shown(p: &Path) -> String {
    crate::rundir::shown(p)
}

// ------------------------------------------------------------------ objects

/// An object (or, for debugging, a draft) found for a run.
#[derive(Debug, Clone)]
pub struct Found {
    /// The name it is named by.
    pub name: String,
    /// Its object name: for a draft, the name sealing it now would give (7.6).
    pub hashed: String,
    pub dir: PathBuf,
    pub manifest: Node,
    pub type_file: Option<Node>,
    pub type_bytes: Vec<u8>,
}

impl Found {
    pub fn prefix(&self) -> &str {
        name::prefix_of(&self.name).unwrap_or("")
    }
    /// The hexadecimal digits of [`Found::hashed`].
    pub fn hash(&self) -> &str {
        name::split(&self.hashed).map(|(_, h)| h).unwrap_or("")
    }
    pub(crate) fn is_draft(&self) -> bool {
        name::is_draft_name(&self.name)
    }
    fn tf(&self, key: &str) -> Option<&Node> {
        self.type_file.as_ref()?.get(key)
    }
    fn tf_str(&self, key: &str) -> Option<&str> {
        self.tf(key).and_then(Node::as_str)
    }
}

/// Where a run finds objects by name.
pub trait Objects {
    fn find(&mut self, name: &str) -> Result<Found, String>;
}

/// Read a found directory: its manifest and type file.
pub fn read_found(name: &str, hashed: &str, dir: &Path) -> Result<Found, String> {
    let mb = std::fs::read(dir.join(tree::MANIFEST)).map_err(|e| format!("{}: {e}", shown(dir)))?;
    let manifest = manifest::parse(&mb).map_err(|ps| format!("{}/toa.yaml: {}", shown(dir), ps[0]))?;
    let prefix = name::prefix_of(name).unwrap_or("");
    let tf = tree::type_file(prefix);
    let (type_file, type_bytes) = match std::fs::read(dir.join(&tf)) {
        Ok(b) => (Some(manifest::parse_as(&b, &tf).map_err(|ps| format!("{}/{tf}: {}", shown(dir), ps[0]))?), b),
        Err(_) => (None, Vec::new()),
    };
    Ok(Found {
        name: name.to_string(),
        hashed: hashed.to_string(),
        dir: dir.to_path_buf(),
        manifest,
        type_file,
        type_bytes,
    })
}

// ------------------------------------------------------------------ assembling

/// What assembling may be asked besides the input.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The run directory.
    pub out: PathBuf,
    /// Switch the language around files of SPICE in a Spectre run (Annex D.2): off by default.
    pub lang_switch: bool,
    /// The samples of this simulation of a Monte Carlo run: the first, and how many.
    pub samples: Option<(i64, i64)>,
}

/// A model as written to the simulator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedModel {
    pub file: String,
    pub section: Option<String>,
    pub path: PathBuf,
    /// The SHA-256 of the file here, computed now.
    pub sha256: Option<String>,
}

/// A file of the run: of which object, its path there, where the run finds it, rewritten or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedFile {
    pub object: String,
    pub file: String,
    pub path: String,
    pub rewritten: bool,
}

/// A file that does not go into the simulation, only for checking and drawing (7.6, 13.1): a
/// device definition file of the tree (a file dependency other than those of the input), matched
/// to this machine where it can be; or the `symbol.rnl` of a module definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOnly {
    /// `device` or `symbol`.
    pub what: &'static str,
    pub object: String,
    pub file: String,
    pub path: Option<String>,
    pub sha256: Option<String>,
}

/// What assembling made.
#[derive(Debug, Clone)]
pub struct Assembled {
    pub dir: PathBuf,
    /// The top file, in the run directory: `input.scs` or `input.sp`.
    pub top: String,
    pub lang: Lang,
    pub tbn: Found,
    pub dut: Found,
    pub adp: Option<Found>,
    /// The circuit netlists of the tree, the circuit tested first: as named, and their object names.
    pub circuits: Vec<(String, String)>,
    /// `analyze.results` of the testbench.
    pub results: String,
    /// Each `<instance>.<probe>` the testbench's netlist writes, to its full path in this run.
    pub probes: BTreeMap<String, String>,
    /// Each probe of the testbench, to its net in the circuit tested (the input's `probes`).
    pub nets: BTreeMap<String, String>,
    /// Every parameter of the testbench with its value, and every option with one (16.2).
    pub parameters: BTreeMap<String, Scalar>,
    pub options: BTreeMap<String, Scalar>,
    pub models: Vec<UsedModel>,
    pub statistics: Option<Statistics>,
    /// The instances of `socket` in the testbench.
    pub sockets: Vec<String>,
    /// The file dependencies the record carries: the owner's items for `models` and its extras.
    pub file_items: Vec<FileItem>,
    /// Subcircuits and modules renamed: the object, the name, the name in the run.
    pub renamed: Vec<(String, String, String)>,
    /// Files rewritten into the run directory, relative to it.
    pub rewritten: Vec<String>,
    /// What the user must be told: file dependencies not matched, flags missing, …
    pub notices: Vec<String>,
    /// The files of the run (4.3 `files`).
    pub files: Vec<UsedFile>,
    /// The files only for checking (4.3 `check_only`).
    pub check_only: Vec<CheckOnly>,
    /// The objects of the trees: as named, object name, directory.
    pub objects: Vec<(String, String, PathBuf)>,
    /// What to write into the run directory: the top file first, then the files rewritten.
    pub written: Vec<(String, String)>,
}

impl Assembled {
    pub fn probe_nets(&self) -> &BTreeMap<String, String> {
        &self.nets
    }

    /// `conditions` as a record writes it (16.2) and `conditions.json` gives it: parameters,
    /// options, models, and statistics with the mode of the run.
    pub fn conditions(&self, mode: Option<&str>) -> J {
        let mut c = serde_json::Map::new();
        let vals = |m: &BTreeMap<String, Scalar>| {
            J::Object(m.iter().map(|(k, v)| (k.clone(), v.json.clone())).collect::<serde_json::Map<_, _>>())
        };
        if !self.parameters.is_empty() {
            c.insert("parameters".into(), vals(&self.parameters));
        }
        if !self.options.is_empty() {
            c.insert("options".into(), vals(&self.options));
        }
        if !self.models.is_empty() {
            let ms: Vec<J> = self
                .models
                .iter()
                .map(|m| match &m.section {
                    Some(s) => json!({"file": m.file, "section": s}),
                    None => json!({"file": m.file}),
                })
                .collect();
            c.insert("models".into(), J::Array(ms));
        }
        if let (Some(s), Some(m)) = (&self.statistics, mode) {
            c.insert("statistics".into(), s.json(m));
        }
        J::Object(c)
    }
}

/// The files of a `files.netlist`.
fn netlist_list(f: &Found) -> Vec<String> {
    f.tf("files")
        .and_then(|x| x.get("netlist"))
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|n| n.as_str().map(str::to_string))
        .collect()
}

/// The files of an object reached from its `files.netlist`, with their text, in the order
/// found; and the problems of those that cannot be read.
fn reached(f: &Found) -> Result<Vec<(String, String)>, Vec<Problem>> {
    let roots = netlist_list(f);
    let mut problems = Vec::new();
    // every path is one inside the object before it is opened (3.1, chapter 11)
    for r in &roots {
        if let Some(why) = tree::rel_path_problem(r) {
            problems.push(stop("E_RUN_READ", format!("{}:files.netlist", f.name), why));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let read = |p: &str| -> Option<std::borrow::Cow<'static, str>> {
        crate::fs::read_plain(&f.dir.join(p), u64::MAX).ok().and_then(|b| String::from_utf8(b).ok()).map(Into::into)
    };
    let (all, unknown) = netlist::reached(&roots, &read);
    let mut out = Vec::new();
    // RNL packages are for drawing: not files of the simulation
    for p in all.into_iter().filter(|p| !netlist::is_rnl(p)) {
        if netlist::lang(&p) == Lang::Verilog {
            problems.push(stop(
                "E_RUN_LANGUAGE",
                format!("{}:{p}", f.name),
                "Verilog and SystemVerilog are not taken in 0.3 (Annex D.1)",
            ));
            continue;
        }
        match read(&p) {
            Some(t) => out.push((p, t.into_owned())),
            None if f.dir.join(&p).is_file() => {
                problems.push(stop("E_RUN_READ", format!("{}:{p}", f.name), "not UTF-8: it cannot be read"))
            }
            None => problems.push(stop("E_RUN_READ", format!("{}:{p}", f.name), "not a file of the object")),
        }
    }
    if unknown && problems.is_empty() {
        problems.push(stop(
            "E_RUN_READ",
            &f.name,
            "a file of its netlists includes a path that leads out of the object or that no file has: what the run would include cannot be told",
        ));
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

/// What a value written into a netlist must not hold: a control character, or a character that
/// some readers take for a line break or skip (U+2028, U+2029, U+FEFF): a line break would start
/// a statement of its own (7.6, chapter 11). Nor may it end with a backslash: some dialects of
/// SPICE take one at the end of a line for a continuation, which joins the next line to it, and
/// in quotes it may keep the closing quote from closing them (7.6: what cannot be written safely).
fn unsafe_value(v: &str) -> bool {
    v.ends_with('\\') || v.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}'))
}

/// The same string token as in the tbn, tpl and evd field definitions.
fn safe_netlist_token(s: &str) -> bool {
    !s.is_empty()
        && !unsafe_value(s)
        && !s.contains('"')
        && !s.chars().any(char::is_whitespace)
        && !s.contains("//")
        && !s.contains("/*")
}

/// Whether a path cannot be written into a netlist in quotes as it is (7.6): a control character,
/// U+2028, U+2029, U+FEFF, or a double quote, which alone can close the quotes it is written in;
/// a backslash at its end, which may keep them from closing.
/// The directories above an object are in no hash: a library cloned may name them so.
fn unsafe_path(p: &str) -> bool {
    unsafe_value(p) || p.contains('"')
}

/// The paths a netlist of the run would hold that cannot be written so, said each.
fn unsafe_paths(bad: &[String]) -> Vec<Problem> {
    let mut seen: Vec<&String> = Vec::new();
    let mut out = Vec::new();
    for b in bad {
        if seen.contains(&b) {
            continue;
        }
        seen.push(b);
        out.push(stop(
            "E_RUN_INPUT",
            "",
            format!(
                "{}: a path written into the netlist holds a control character or a double quote, or ends \
                 with a backslash; move the object or the run directory to a plain path (7.6)",
                b.escape_debug()
            ),
        ));
    }
    out
}

fn apply(text: &str, mut reps: Vec<(usize, usize, String)>) -> String {
    // by place; an insertion before a replacement at the same place
    reps.sort_by_key(|(s, e, _)| (*s, *e));
    let mut out = String::with_capacity(text.len() + 64);
    let mut at = 0;
    for (s, e, t) in reps {
        if s < at {
            continue;
        }
        out.push_str(&text[at..s]);
        out.push_str(&t);
        at = e;
    }
    out.push_str(&text[at..]);
    out
}

/// A path in quotes, as the netlists write it. What cannot be written so is found before
/// ([`unsafe_path`]): none is written.
fn quoted(p: &str) -> String {
    format!("\"{p}\"")
}

/// The objects of a tree found as they are on this machine, for their type checks.
struct TreeLookup<'a>(&'a BTreeMap<String, Found>);

impl toa_types::Lookup for TreeLookup<'_> {
    fn manifest(&self, n: &str) -> Option<Node> {
        self.0.get(n).map(|f| f.manifest.clone())
    }
    fn type_file(&self, n: &str) -> Option<Node> {
        self.0.get(n).and_then(|f| f.type_file.clone())
    }
    fn file(&self, n: &str, path: &str) -> Option<Vec<u8>> {
        let f = self.0.get(n)?;
        tree::rel_path_problem(path).is_none().then(|| crate::fs::read_plain(&f.dir.join(path), u64::MAX).ok())?
    }
}

/// Check the hard rules of sealed inputs before assembly (7.6, chapter 11). Read their fields
/// like `verify --types` (3.2.4), using the built-in definitions and content checks.
/// Drafts go through the sealing checks when frozen.
fn type_checked(tree: &BTreeMap<String, Found>) -> Result<(), Vec<Problem>> {
    let lookup = TreeLookup(tree);
    let problems: Vec<_> = tree.values().flat_map(|f| run_object_problems(f, &lookup)).collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Check an object before using it for assembly, whether it starts the run or is in its tree.
/// Drafts are checked by the freezing step when a run requires sealed objects.
pub fn run_object_problems(f: &Found, lookup: &dyn toa_types::Lookup) -> Vec<Problem> {
    if f.is_draft() {
        return Vec::new();
    }
    let c = match crate::fs::read_dir(&f.dir) {
        Ok(c) => c,
        Err(e) => return vec![stop("E_RUN_READ", &f.name, format!("cannot read the object directory: {e}"))],
    };
    if !c.problems.is_empty() {
        return c
            .problems
            .into_iter()
            .map(|p| stop("E_RUN_READ", format!("{}:{}", f.name, p.path), format!("{} ({})", p.message, p.code)))
            .collect();
    }
    let o = toa_types::Object { manifest: &f.manifest, type_file: f.type_file.as_ref(), files: &c.files };
    let prefix = f.prefix();
    let mut checks = toa_types::check_type(prefix, &o, lookup);
    if let Some(t) = o.type_file.filter(|_| toa_types::definition(prefix).is_some()) {
        let tools = crate::tools::Tools::in_dirs(Vec::new());
        let mut defined = crate::seal::definition_problems(prefix, &tools, o.manifest, t, "", true);
        // a field the type's own check found wrong is said once, by the type's section (code
        // review E11); only by an error that stops the run, which one let pass with -f does not
        toa_types::definitions::once_per_field(&checks, &mut defined);
        checks.extend(defined);
    }
    checks
        .into_iter()
        .filter(|p| p.is_error() && !p.forceable && p.code != "E_FIELD_UNKNOWN")
        .map(|p| stop("E_RUN_FIELD", format!("{}:{}", f.name, p.path), format!("{} ({})", p.message, p.code)))
        .collect()
}

/// The ports of the wrapper the circuit tested is connected to, in the order of its pins
/// (7.6): `p1`… of the testbench's pins, through the adapter when the definitions differ.
fn wrapper_ports(tbn_pins: &[Pin], dut_pins: &[Pin], adp: Option<(&Found, &str)>) -> Result<Vec<String>, String> {
    let mut offset: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut o = 0u64;
    for p in tbn_pins {
        offset.insert(p.name.clone(), (o, p.width));
        o = o.checked_add(p.width).ok_or_else(|| TOO_MANY_PORTS.to_string())?;
    }
    let pair_of = |d: &str| -> Result<String, String> {
        let Some((a, dut_ifc)) = adp else { return Ok(d.to_string()) };
        let pins = a.tf("pins");
        if pins.and_then(Node::as_str) == Some("same") {
            return Ok(d.to_string());
        }
        let first = a.tf("ifc").and_then(Node::as_seq).and_then(|s| s.first()).and_then(Node::as_str).unwrap_or("");
        let map = pins.and_then(Node::as_map).unwrap_or(&[]);
        let hit = if first == dut_ifc {
            map.iter().find(|(k, _)| k.text == d).and_then(|(_, v)| v.as_str()).map(str::to_string)
        } else {
            map.iter().find(|(_, v)| v.as_str() == Some(d)).map(|(k, _)| k.text.clone())
        };
        hit.ok_or_else(|| format!("the adapter {} does not map the pin {d}", a.name))
    };
    let mut out = Vec::new();
    // one to one: two pins of the circuit on one of the testbench would short them (17.2)
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for p in dut_pins {
        let t = pair_of(&p.name)?;
        if !taken.insert(t.clone()) {
            return Err(format!("the adapter maps two pins to {t}: a pin of the testbench takes one pin"));
        }
        let Some((off, w)) = offset.get(&t) else {
            return Err(format!(
                "the pin {d} goes to {t}, which is not a pin of the testbench's module definition",
                d = p.name
            ));
        };
        if *w != p.width {
            return Err(format!("the pin {} (width {}) goes to {t} (width {w})", p.name, p.width));
        }
        reserve(&mut out, p.width)?;
        for i in 0..p.width {
            out.push(format!("p{}", off + i + 1));
        }
    }
    Ok(out)
}

const TOO_MANY_PORTS: &str = "the widths of the pins add up to more ports than can be counted";

/// Room for `n` more ports, or why there is none: a width is never trusted to fit (chapter 11).
fn reserve(v: &mut Vec<String>, n: u64) -> Result<(), String> {
    usize::try_from(n)
        .ok()
        .and_then(|n| v.try_reserve(n).ok())
        .ok_or_else(|| format!("{n} ports: more than this machine can write into a netlist"))
}

/// What `toa-ckt assemble` made: the whole tree of one circuit as one set of netlists.
#[derive(Debug, Clone)]
pub struct Circuit {
    /// The circuit, as named, and its object name.
    pub name: String,
    pub hashed: String,
    /// The top file: `circuit.scs` or `circuit.sp`.
    pub top: String,
    pub lang: Lang,
    /// The run's name of the circuit's `subckt`.
    pub subckt: String,
    pub circuits: Vec<(String, String)>,
    pub renamed: Vec<(String, String, String)>,
    pub files: Vec<UsedFile>,
    pub check_only: Vec<CheckOnly>,
    pub objects: Vec<(String, String, PathBuf)>,
    pub notices: Vec<String>,
    /// The top file first, then the files rewritten.
    pub written: Vec<(String, String)>,
}

type CircuitTree = (Found, BTreeMap<String, Found>, Vec<String>);

fn circuit_tree(ckt: &str, objects: &mut dyn Objects) -> Result<CircuitTree, Vec<Problem>> {
    let top_ckt = objects.find(ckt).map_err(|m| vec![stop("E_RUN_FIND", ckt, m)])?;
    if top_ckt.prefix() != "ckt" || top_ckt.type_file.is_none() {
        return Err(vec![stop("E_RUN", "", format!("{} is not a circuit netlist with ckt.yaml", top_ckt.name))]);
    }
    let (tree, first_tree) = walk(objects, &[&top_ckt], None)?;
    type_checked(&tree)?;
    let mut circuits: Vec<String> = first_tree.iter().filter(|n| name::prefix_of(n) == Some("ckt")).cloned().collect();
    circuits.sort_by(|a, b| (a != &top_ckt.name, &tree[a].hashed).cmp(&(b != &top_ckt.name, &tree[b].hashed)));
    circuits.dedup();
    Ok((top_ckt, tree, circuits))
}

/// Assemble the whole tree of one circuit (docs/toa-commands.md 4.2, `toa-ckt assemble`): the
/// subcircuits renamed as 7.6 says, over the tree of the circuit alone (no testbench, no
/// `socket`); one top file including every netlist, the circuit first, then the others by object
/// name. Device definition files and `symbol.rnl` are not included: only listed, matched to this
/// machine, for checking and drawing; included they would clash with the models of a process.
pub fn assemble_circuit(
    ckt: &str,
    objects: &mut dyn Objects,
    map: Option<&LocalFiles>,
    hashes: &mut Hashes,
    out: &Path,
) -> Result<Circuit, Vec<Problem>> {
    let one = |m: String| vec![stop("E_RUN", "", m)];
    let (top_ckt, tree, circuits) = circuit_tree(ckt, objects)?;
    let mut problems = Vec::new();
    let mut files: Files = BTreeMap::new();
    for n in &circuits {
        match reached(&tree[n]) {
            Ok(v) => {
                files.insert(n.clone(), v);
            }
            Err(ps) => problems.extend(ps),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    // the language of the top file: Spectre when any file is, so that each can be included
    let all: Vec<&String> = files.values().flatten().map(|(p, _)| p).collect();
    let spectre = all.iter().any(|p| matches!(netlist::lang(p), Lang::Spectre | Lang::VerilogA));
    if !spectre {
        if let Some(p) = all.iter().find(|p| netlist::lang(p) != Lang::Spice) {
            return Err(one(format!("{p} is neither Spectre nor SPICE nor Verilog-A (Annex D.1)")));
        }
    }
    let (_, defined) = bodies_of(&files)?;
    let naming = Naming::of(&tree, &defined, &circuits, None)?;
    let rw = rewrites(&tree, &files, &defined, &naming, Vec::new());
    let mut notices = Vec::new();
    let mut mapped: BTreeMap<String, BTreeSet<PathBuf>> = BTreeMap::new();
    let check_only = check_only_of(&tree, map, hashes, &mut mapped, &mut notices);
    let run_dir = std::path::absolute(out).map_err(|e| one(format!("{}: {e}", shown(out))))?;
    let path_of = |n: &str, p: &str| {
        let path = rw.path_of(&tree, n, p);
        if rw.rewrite.contains(&(n.to_owned(), p.to_owned())) {
            shown(&run_dir.join(path))
        } else {
            path
        }
    };
    let mut bad = rw.bad.clone();
    if unsafe_path(&shown(&run_dir)) {
        bad.push(shown(&run_dir));
    }
    let mut quoted = |p: &str| {
        if unsafe_path(p) {
            bad.push(p.to_string());
        }
        quoted(p)
    };
    let mut top = String::new();
    if spectre {
        top.push_str("simulator lang=spectre\n");
    }
    let _ = writeln!(top, "{} toa: the tree of {}", if spectre { "//" } else { "*" }, top_ckt.hashed);
    let mut used = Vec::new();
    for n in &circuits {
        for p in netlist_list(&tree[n]) {
            let at = quoted(&path_of(n, &p));
            match (spectre, netlist::lang(&p)) {
                (true, Lang::VerilogA) => {
                    let _ = writeln!(top, "ahdl_include {at}");
                }
                (true, _) => {
                    let _ = writeln!(top, "include {at}");
                }
                (false, _) => {
                    let _ = writeln!(top, ".include {at}");
                }
            }
        }
        for (p, _) in &files[n] {
            used.push(UsedFile {
                object: tree[n].hashed.clone(),
                file: p.clone(),
                path: path_of(n, p),
                rewritten: rw.rewrite.contains(&(n.clone(), p.clone())),
            });
        }
    }
    if !bad.is_empty() {
        return Err(unsafe_paths(&bad));
    }
    let top_name = if spectre { "circuit.scs" } else { "circuit.sp" };
    let mut written = vec![(top_name.to_string(), top)];
    // moved out, never copied (codex-15)
    written.extend(rw.written);
    Ok(Circuit {
        name: top_ckt.name.clone(),
        hashed: top_ckt.hashed.clone(),
        top: top_name.into(),
        lang: if spectre { Lang::Spectre } else { Lang::Spice },
        subckt: naming.subckt_of[&top_ckt.name].clone(),
        circuits: circuits.iter().map(|n| (n.clone(), tree[n].hashed.clone())).collect(),
        renamed: rw.renamed,
        files: used,
        check_only,
        objects: objects_of(&tree),
        notices,
        written,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembly_stops_if_the_object_directory_cannot_be_read() {
        let name = format!("doc_{}", "a".repeat(40));
        let f = Found {
            name: name.clone(),
            hashed: name.clone(),
            dir: std::env::temp_dir().join(format!("toa-no-object-{}", std::process::id())).join(&name),
            manifest: manifest::parse(b"toa: 1\ntype: doc\ntitle: Example\n").unwrap(),
            type_file: None,
            type_bytes: Vec::new(),
        };
        let errors = type_checked(&BTreeMap::from([(name.clone(), f)])).unwrap_err();
        assert_eq!(errors[0].code, "E_RUN_READ");
        assert_eq!(errors[0].path, name);
    }

    /// What a netlist cannot hold as it is written (review 8, M21): the readers' line breaks,
    /// quotes and backslashes in paths.
    #[test]
    fn what_cannot_be_written() {
        for v in ["a\nb", "a\u{2028}b", "a\u{2029}b", "\u{feff}a", "a\u{85}b", "a\tb"] {
            assert!(unsafe_value(v), "{v:?}");
        }
        assert!(!unsafe_value("1.8") && !unsafe_value("vdd/2"));
        // a backslash at the end: a continuation in some SPICE, an escaped closing quote in quotes
        for v in ["a\\", "1.8\\", "\\"] {
            assert!(unsafe_value(v), "{v:?}");
        }
        assert!(!unsafe_value("a\\b"), "a backslash inside is written as it is");
        for p in ["/home/x/a\"b/n.scs", "/tmp/a\n.include \"x/n.scs", "/tmp/a\u{2028}b", "C:/runs/x\\"] {
            assert!(unsafe_path(p), "{p:?}");
        }
        // a space, a single quote and a backslash stand in quotes (7.6)
        for p in ["C:/Users/x y/lib/ckt_a/n.scs", "/home/o'neil/n.scs", "/srv/a\\b/n.scs"] {
            assert!(!unsafe_path(p), "{p:?}");
        }
        assert_eq!(unsafe_paths(&["a\"b".into(), "a\"b".into()]).len(), 1, "each said once");
    }

    #[test]
    fn values_as_written() {
        let b = b"p: {vdd: 1.8, t: 1.0e-6, k: 3, ok: true, s: 'x y', big: 1.50e+3}\n";
        let n = manifest::parse(b).unwrap();
        let p = n.get("p").unwrap();
        let s = |k: &str| scalar(p.get(k).unwrap(), b).unwrap();
        assert_eq!(s("vdd").netlist, "1.8");
        assert_eq!(s("t").netlist, "1.0e-6");
        assert_eq!(s("big").netlist, "1.50e+3");
        assert_eq!(s("big").yaml, "1.50e+3");
        assert_eq!(s("k").netlist, "3");
        assert_eq!(s("ok").netlist, "1");
        assert_eq!(s("ok").yaml, "true");
        assert_eq!(s("s").netlist, "x y");
        assert_eq!(s("s").yaml, "x y");
    }

    /// The three tiers of 7.6 on the file lines of a workspace list and a list it includes from
    /// this machine: the second tier's first line counted in the order the includes expand; a line
    /// whose path is empty is not matched.
    #[test]
    fn three_tiers() {
        let d = std::env::temp_dir().join(format!("toa-tiers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("shared/pdk")).unwrap();
        for (f, t) in [("a.lib", "models A v1\n"), ("b.lib", "models B v2\n"), ("c.lib", "models C\n")] {
            std::fs::write(d.join(f), t).unwrap();
        }
        std::fs::write(d.join("shared/pdk/b2.lib"), "models B v2\n").unwrap();
        let mut h = Hashes::default();
        let sha_b = h.sha256(&d.join("b.lib")).unwrap();
        let o = "tpl_4c1e9a7b3d5f2e8c0a6b4d2f9e1c3a5b7d9f0e2a";
        // the shared list comes first, by its include line, so its line of tier 2 counts
        std::fs::write(
            d.join("shared/pdk.source.jsonl"),
            format!("{{\"toa\": \"source/2\"}}\n{{\"file\": \"m.lib\", \"sha256\": \"{sha_b}\", \"path\": \"pdk/b2.lib\"}}\n"),
        )
        .unwrap();
        let ws = format!(
            "{{\"toa\": \"source/2\"}}\n{{\"include\": \"pdk.source.jsonl\", \"sources\": [{{\"local\": \"shared\"}}]}}\n\
             {{\"file\": \"m.lib\", \"object\": [\"{o}\"], \"path\": \"a.lib\"}}\n\
             {{\"file\": \"m.lib\", \"sha256\": \"{sha_b}\", \"path\": \"b.lib\"}}\n\
             {{\"file\": \"m.lib\", \"path\": \"c.lib\"}}\n{{\"file\": \"n.lib\", \"path\": \"\"}}\n"
        );
        std::fs::write(d.join("workspace.source.jsonl"), ws).unwrap();
        let w = crate::fetch::read_workspace(&d.join("workspace.source.jsonl")).unwrap();
        let lf = LocalFiles::of_workspace(&w);
        assert_eq!(lf.entries.len(), 5, "{:?}", lf.entries);
        let item = |f: &str, sha: Option<&str>, m: &[&str]| FileItem {
            file: f.into(),
            matches: m.iter().map(|s| s.to_string()).collect(),
            sha256: sha.map(str::to_string),
            note: None,
        };
        let leaf = |m: Matched| (m.tier, m.path.file_name().unwrap().to_string_lossy().to_string());
        assert_eq!(leaf(match_file(&lf, o, &item("m.lib", None, &["v1"]), &mut h).unwrap()), (1, "a.lib".into()));
        let other = "tpl_0c1e9a7b3d5f2e8c0a6b4d2f9e1c3a5b7d9f0e2a";
        assert_eq!(
            leaf(match_file(&lf, other, &item("m.lib", Some(&sha_b), &[]), &mut h).unwrap()),
            (2, "b2.lib".into())
        );
        assert_eq!(leaf(match_file(&lf, other, &item("m.lib", None, &[]), &mut h).unwrap()), (3, "c.lib".into()));
        // a match string missing: the tier chosen fails, no lower tier is tried
        assert!(matches!(match_file(&lf, o, &item("m.lib", None, &["v9"]), &mut h), Err(Unmatched::Wrong(_))));
        // a sha256 given that no line has: tier 2 is empty, tier 3 then checks it and fails
        let wrong = "0".repeat(64);
        assert!(
            matches!(match_file(&lf, other, &item("m.lib", Some(&wrong), &[]), &mut h), Err(Unmatched::Wrong(m)) if m.contains("SHA-256"))
        );
        // a line with an empty path; no line at all
        assert!(matches!(match_file(&lf, o, &item("n.lib", None, &[]), &mut h), Err(Unmatched::Empty(_))));
        assert!(matches!(match_file(&lf, o, &item("z.lib", None, &[]), &mut h), Err(Unmatched::NoLine(_))));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ports_through_an_adapter() {
        let pin = |n: &str, w: u64| Pin { name: n.into(), width: w, direction: None };
        let tbn = [pin("a", 1), pin("d", 2), pin("vdd", 1)];
        let dut = [pin("vdd", 1), pin("in", 1), pin("bus", 2)];
        let y = manifest::parse(b"kind: ifc\nifc: [ifc_x, ifc_y]\npins: {a: in, d: bus, vdd: vdd}\n").unwrap();
        let f = Found {
            name: "adp_x".into(),
            hashed: "adp_x".into(),
            dir: PathBuf::new(),
            manifest: y.clone(),
            type_file: Some(y),
            type_bytes: Vec::new(),
        };
        // the circuit's definition is the second of the adapter
        assert_eq!(wrapper_ports(&tbn, &dut, Some((&f, "ifc_y"))).unwrap(), ["p4", "p1", "p2", "p3"]);
        // two pins of the circuit on one of the testbench: refused, never written as shorted
        // (review 8, M34; Fable R8-7)
        let two = [pin("a", 1), pin("z", 1)];
        let y = manifest::parse(b"kind: ifc\nifc: [ifc_x, ifc_y]\npins: {a: a, z: a}\n").unwrap();
        let f = Found { manifest: y.clone(), type_file: Some(y), ..f };
        let e = wrapper_ports(&two, &two, Some((&f, "ifc_x"))).unwrap_err();
        assert!(e.contains("two pins to a"), "{e}");
    }
}
