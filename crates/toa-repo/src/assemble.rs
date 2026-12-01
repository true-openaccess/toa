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
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{json, Value as J};
use toa_core::manifest::{self, Node, Style, Value};
use toa_core::object::{self, FileItem};
use toa_core::{name, tree, Problem};
use toa_types::netlist::{self, Lang};
use toa_types::places::{self, Body, Kind};
use toa_types::{Pin, Test};

/// The name of the Monte Carlo statement (Annex D.2).
pub const MC_STATEMENT: &str = "toaMonteCarlo";
/// The marker file of a run directory this tool wrote, so that it may be written again.
pub const RUN_FILE: &str = "toa-run.json";

fn stop(code: &'static str, at: impl Into<String>, m: impl Into<String>) -> Problem {
    Problem::error(code, "7.6", at, m)
}

fn shown(p: &Path) -> String {
    crate::rundir::shown(p)
}

// ------------------------------------------------------------------ the local file map

/// One file line of the workspace list or of a list it includes from this machine (7.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalEntry {
    pub file: String,
    /// The file of this machine; `None` while the line's path is empty, to be filled in.
    pub path: Option<PathBuf>,
    /// Only for these objects (object or draft names), when written.
    pub object: Option<Vec<String>>,
    pub sha256: Option<String>,
    /// The list that holds the line.
    pub list: PathBuf,
}

/// The file lines of this machine, in the order the includes of the workspace list expand
/// (7.6): what matches file dependencies to files here. Never in a library.
#[derive(Debug, Clone, Default)]
pub struct LocalFiles {
    /// The workspace list.
    pub file: PathBuf,
    pub entries: Vec<LocalEntry>,
}

impl LocalFiles {
    /// The file lines of a workspace list and the lists it includes from this machine.
    pub fn of_workspace(w: &crate::fetch::Workspace) -> LocalFiles {
        let entries = w
            .files
            .iter()
            .map(|f| LocalEntry {
                file: f.line.file.clone(),
                path: f.path(),
                object: f.line.object.clone(),
                sha256: f.line.sha256.clone(),
                list: f.list.clone(),
            })
            .collect();
        LocalFiles { file: w.file.clone(), entries }
    }
}

/// The SHA-256 of files of this machine, read as a stream, kept by path, size and time of last
/// change so that a file not changed is not read again (7.6).
#[derive(Debug, Default)]
pub struct Hashes {
    known: BTreeMap<String, (u64, u128, String)>,
}

impl Hashes {
    /// Hashes kept for this run only: the tool keeps nothing of its own on the machine
    /// (docs/toa-commands.md 1.2).
    pub fn new() -> Hashes {
        Hashes::default()
    }

    /// The SHA-256 of a file, as 64 hexadecimal digits.
    pub fn sha256(&mut self, p: &Path) -> std::io::Result<String> {
        let meta = std::fs::metadata(p)?;
        let time = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let key = std::path::absolute(p).map(|a| shown(&a)).unwrap_or_else(|_| shown(p));
        if let Some((s, t, h)) = self.known.get(&key) {
            if *s == meta.len() && *t == time && time != 0 {
                return Ok(h.clone());
            }
        }
        let mut f = std::fs::File::open(p)?;
        let mut h = toa_core::hash::Hasher::new(toa_core::hash::Algorithm::Sha256);
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        let hex = toa_core::hash::hex(&h.finish().map_err(|e| std::io::Error::other(format!("{e:?}")))?);
        self.known.insert(key, (meta.len(), time, hex.clone()));
        Ok(hex)
    }
}

/// The strings of `needles` a file does not hold, read as a stream.
pub fn missing_strings(p: &Path, needles: &[String]) -> std::io::Result<Vec<String>> {
    let longest = needles.iter().map(String::len).max().unwrap_or(0);
    let mut left: Vec<&String> = needles.iter().filter(|n| !n.is_empty()).collect();
    let mut f = std::fs::File::open(p)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut window: Vec<u8> = Vec::new();
    while !left.is_empty() {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        window.extend_from_slice(&buf[..n]);
        left.retain(|x| !window.windows(x.len()).any(|w| w == x.as_bytes()));
        if window.len() > longest {
            window.drain(..window.len() - longest.saturating_sub(1));
        }
    }
    Ok(left.into_iter().cloned().collect())
}

/// Why a file dependency is not matched to a file of this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unmatched {
    /// No file line of any tier: one is to be written.
    NoLine(String),
    /// The file line chosen has an empty path: it is to be filled in.
    Empty(String),
    /// Lines that cannot be told apart, a file not there, or one whose `match` or `sha256` fails.
    Wrong(String),
}

impl std::fmt::Display for Unmatched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unmatched::NoLine(m) | Unmatched::Empty(m) | Unmatched::Wrong(m) => f.write_str(m),
        }
    }
}

/// A file dependency matched to a file of this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    pub file: String,
    pub path: PathBuf,
    /// 1, 2 or 3 (7.6).
    pub tier: u8,
}

/// Match the file dependency `item` of the object `owner` (by the name it is named by) to a file
/// of this machine, in three tiers (7.6), and check it by the item's `match` and `sha256` and the
/// line's `sha256`. `Err` says why not. A line whose path is empty is not matched (7.6).
pub fn match_file(map: &LocalFiles, owner: &str, item: &FileItem, hashes: &mut Hashes) -> Result<Matched, Unmatched> {
    let same_file: Vec<&LocalEntry> = map.entries.iter().filter(|e| e.file == item.file).collect();
    let tier1: Vec<&LocalEntry> =
        same_file.iter().copied().filter(|e| e.object.as_ref().is_some_and(|o| o.iter().any(|x| x == owner))).collect();
    let free = |e: &&LocalEntry| e.object.is_none();
    let tier2: Vec<&LocalEntry> = match &item.sha256 {
        Some(s) => same_file.iter().copied().filter(free).filter(|e| e.sha256.as_deref() == Some(s.as_str())).collect(),
        None => Vec::new(),
    };
    let tier3: Vec<&LocalEntry> = same_file.iter().copied().filter(free).filter(|e| e.sha256.is_none()).collect();
    let (tier, chosen) = if !tier1.is_empty() {
        if tier1.len() > 1 {
            return Err(Unmatched::Wrong(format!(
                "{} file lines for {} name {owner}: which one is meant cannot be told",
                tier1.len(),
                item.file
            )));
        }
        (1, tier1[0])
    } else if !tier2.is_empty() {
        (2, tier2[0])
    } else if !tier3.is_empty() {
        if tier3.len() > 1 {
            return Err(Unmatched::Wrong(format!(
                "{} file lines for {} without object and sha256: which one is meant cannot be told",
                tier3.len(),
                item.file
            )));
        }
        (3, tier3[0])
    } else {
        let skipped: Vec<String> = same_file
            .iter()
            .filter(|e| e.object.is_none() && e.sha256.is_some())
            .map(|e| e.path.as_deref().map(shown).unwrap_or_else(|| "(no path yet)".into()))
            .collect();
        let mut m = format!(
            "{} has no file line in {} or the lists it includes: add {owner} to the object of a line, or add a line for it",
            item.file,
            shown(&map.file)
        );
        if !skipped.is_empty() {
            m.push_str(&format!(
                "; lines left out because their sha256 is not the one {owner} gives: {}",
                skipped.join(", ")
            ));
        }
        return Err(Unmatched::NoLine(m));
    };
    let Some(p) = &chosen.path else {
        return Err(Unmatched::Empty(format!(
            "the file line of {} in {} has no path yet: fill in where the file is on this machine",
            item.file,
            shown(&chosen.list)
        )));
    };
    let wrong = |m: String| Unmatched::Wrong(m);
    if !p.is_file() {
        return Err(wrong(format!("{} is matched to {}, which is not a file here", item.file, shown(p))));
    }
    if item.sha256.is_some() || chosen.sha256.is_some() {
        let got = hashes.sha256(p).map_err(|e| wrong(format!("{}: {e}", shown(p))))?;
        for want in item.sha256.iter().chain(chosen.sha256.iter()) {
            if &got != want {
                return Err(wrong(format!("{} ({}) has the SHA-256 {got}, not {want}", item.file, shown(p))));
            }
        }
    }
    if !item.matches.is_empty() {
        let missing = missing_strings(p, &item.matches).map_err(|e| wrong(format!("{}: {e}", shown(p))))?;
        if !missing.is_empty() {
            return Err(wrong(format!(
                "{} ({}) does not hold {}",
                item.file,
                shown(p),
                missing.iter().map(|m| format!("'{m}'")).collect::<Vec<_>>().join(", ")
            )));
        }
    }
    Ok(Matched { file: item.file.clone(), path: p.clone(), tier })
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
    pub fn is_draft(&self) -> bool {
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

// ------------------------------------------------------------------ the input

/// A single value of a parameter or an option: as YAML writes it (its text as written, for a
/// number), as a netlist writes it (7.6: numbers as written, `1` or `0` for booleans, strings as
/// they are), and as JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct Scalar {
    pub yaml: String,
    pub netlist: String,
    pub json: J,
}

/// The text of a scalar node as written in `bytes`.
pub fn scalar(n: &Node, bytes: &[u8]) -> Option<Scalar> {
    let raw = || -> Option<String> {
        let t = bytes.get(n.span.start..n.span.end)?;
        std::str::from_utf8(t).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    };
    let json = manifest::to_json(n);
    match &n.value {
        Value::Int(i) => {
            let r = raw().filter(|r| r.parse::<i64>().ok() == Some(*i)).unwrap_or_else(|| i.to_string());
            Some(Scalar { yaml: r.clone(), netlist: r, json })
        }
        Value::Float(f) => {
            let r = raw()
                .filter(|r| n.style == Style::Plain && r.parse::<f64>().ok().is_some_and(|x| x == *f))
                .unwrap_or_else(|| crate::run::yaml_flow(&json));
            Some(Scalar { yaml: r.clone(), netlist: r, json })
        }
        Value::Bool(b) => Some(Scalar { yaml: b.to_string(), netlist: if *b { "1" } else { "0" }.into(), json }),
        Value::Str(s) => Some(Scalar { yaml: crate::run::yaml_str(s), netlist: s.clone(), json }),
        _ => None,
    }
}

/// A model of the input: a file of `dependencies.file` and its section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub file: String,
    pub section: Option<String>,
}

/// `statistics` of a Monte Carlo simulation (16.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statistics {
    pub method: String,
    pub sampling: String,
    pub points: i64,
    pub seed: i64,
    pub first: i64,
    pub last: i64,
    /// `each` or `batch`; a plan may leave it to whoever runs it.
    pub mode: Option<String>,
}

impl Statistics {
    fn of(n: &Node) -> Result<Statistics, String> {
        let s = |k: &str| n.get(k).and_then(Node::as_str).map(str::to_string);
        let i = |k: &str| match n.get(k).map(|x| &x.value) {
            Some(Value::Int(v)) => Some(*v),
            _ => None,
        };
        let (Some(method), Some(sampling), Some(points), Some(seed)) =
            (s("method"), s("sampling"), i("points"), i("seed"))
        else {
            return Err("statistics has method, sampling, points and seed".into());
        };
        let first = i("first").unwrap_or(1);
        let last = i("last").unwrap_or(points);
        if points < 1 || first < 1 || last < first || last > points {
            return Err(format!("statistics: 1 <= first ({first}) <= last ({last}) <= points ({points})"));
        }
        Ok(Statistics { method, sampling, points, seed, first, last, mode: s("mode") })
    }

    /// As a record writes it (16.3): the plan's fields, `first` and `last` when not the whole
    /// plan, and `mode`.
    pub fn json(&self, mode: &str) -> J {
        let mut m = serde_json::Map::new();
        m.insert("method".into(), json!(self.method));
        m.insert("sampling".into(), json!(self.sampling));
        m.insert("points".into(), json!(self.points));
        m.insert("seed".into(), json!(self.seed));
        if self.first != 1 {
            m.insert("first".into(), json!(self.first));
        }
        if self.last != self.points {
            m.insert("last".into(), json!(self.last));
        }
        m.insert("mode".into(), json!(mode));
        J::Object(m)
    }
}

/// The input of one run (7.6): a test of a plan, or what a record writes out.
#[derive(Debug, Clone, PartialEq)]
pub struct Input {
    pub dut: String,
    pub tbn: String,
    pub adp: Option<String>,
    pub probes: BTreeMap<String, String>,
    pub models: Vec<Model>,
    pub parameters: BTreeMap<String, Scalar>,
    pub options: BTreeMap<String, Scalar>,
    pub statistics: Option<Statistics>,
}

fn read_input(input: &Node, conditions: &Node, bytes: &[u8]) -> Result<Input, String> {
    let get = |k: &str| input.get(k).and_then(Node::as_str).map(str::to_string);
    let (Some(dut), Some(tbn)) = (get("dut"), get("tbn")) else { return Err("the input has dut and tbn".into()) };
    let mut probes = BTreeMap::new();
    for (k, v) in input.get("probes").and_then(Node::as_map).unwrap_or(&[]) {
        let Some(net) = v.as_str() else { return Err(format!("probes/{}: a net is a string", k.text)) };
        probes.insert(k.text.clone(), net.to_string());
    }
    let mut models = Vec::new();
    for m in conditions.get("models").and_then(Node::as_seq).unwrap_or(&[]) {
        let Some(file) = m.get("file").and_then(Node::as_str) else { return Err("a model has file".into()) };
        models.push(Model {
            file: file.to_string(),
            section: m.get("section").and_then(Node::as_str).map(str::to_string),
        });
    }
    let values = |k: &str| -> Result<BTreeMap<String, Scalar>, String> {
        let mut out = BTreeMap::new();
        for (name, v) in conditions.get(k).and_then(Node::as_map).unwrap_or(&[]) {
            let s = scalar(v, bytes).ok_or_else(|| format!("{k}/{}: a single value", name.text))?;
            out.insert(name.text.clone(), s);
        }
        Ok(out)
    };
    let statistics = conditions.get("statistics").map(Statistics::of).transpose()?;
    Ok(Input {
        dut,
        tbn,
        adp: get("adp"),
        probes,
        models,
        parameters: values("parameters")?,
        options: values("options")?,
        statistics,
    })
}

impl Input {
    /// The input of a test of a plan; `tpl_bytes` are those of the plan's `tpl.yaml`.
    pub fn of_test(test: &Test, tpl_bytes: &[u8]) -> Result<Input, String> {
        read_input(&test.input, &test.input, tpl_bytes)
    }

    /// The input a record writes out; `evd_bytes` are those of its `evd.yaml`.
    pub fn of_record(evd: &Node, evd_bytes: &[u8]) -> Result<Input, String> {
        let empty = Node { value: Value::Map(Vec::new()), span: evd.span, style: Style::Plain };
        read_input(evd, evd.get("conditions").unwrap_or(&empty), evd_bytes)
    }
}

/// The object whose file dependencies `models` names: the plan, or the record (7.6), by the name
/// it is named by, and the files it lists beyond `models`, which are matched too but not
/// included.
#[derive(Debug, Clone)]
pub struct Owner {
    pub name: String,
    pub manifest: Node,
    pub extras: Vec<String>,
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
    let read = |p: &str| -> Option<String> {
        crate::fs::read_plain(&f.dir.join(p), u64::MAX).ok().and_then(|b| String::from_utf8(b).ok())
    };
    let (all, unknown) = netlist::reached(&roots, &read);
    let mut out = Vec::new();
    // RNL packages are for drawing: not files of the simulation
    for p in all.into_iter().filter(|p| !netlist::is_rnl(p)) {
        if netlist::lang(&p) == Lang::Verilog {
            problems.push(stop(
                "E_RUN_LANGUAGE",
                format!("{}:{p}", f.name),
                "Verilog and SystemVerilog are not taken in 0.2 (Annex D.1)",
            ));
            continue;
        }
        match read(&p) {
            Some(t) => out.push((p, t)),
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
    let mut checks = toa_types::check(prefix, &o, lookup);
    if let Some(t) = o.type_file.filter(|_| toa_core::types::definition(prefix).is_some()) {
        let tools = crate::tools::Tools::in_dirs(Vec::new());
        checks.extend(crate::seal::definition_problems(prefix, &tools, o.manifest, t, "", true));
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

/// A replacement in a text: from, to, and what goes there.
type Rep = (usize, usize, String);

/// The run's name of each definition, by object and name in lower case.
type Names = BTreeMap<(String, String), String>;

/// The files of each object, by object name: path and text.
type Files = BTreeMap<String, Vec<(String, String)>>;

/// The objects of the trees by the names they are named by; and the names of the first tree.
type Walked = (BTreeMap<String, Found>, Vec<String>);

/// The dependency trees of `starts` and of `adp` (7.6 step 1): each object found once. The names
/// of the first tree, in the order walked, are returned too.
fn walk(objects: &mut dyn Objects, starts: &[&Found], adp: Option<&Found>) -> Result<Walked, Vec<Problem>> {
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
fn bodies_of(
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
    /// The `uses` of each object: key as written, and the circuit.
    uses: BTreeMap<String, Vec<(String, String)>>,
}

impl Naming {
    fn of(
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
            for (i, k) in keys.iter().enumerate() {
                if keys[..i].iter().any(|x| x.eq_ignore_ascii_case(k)) {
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
                    .filter_map(|(k, v)| v.as_str().map(|v| (k.text.clone(), v.to_string())))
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
    fn uses_of(&self, n: &str) -> BTreeMap<String, String> {
        self.uses
            .get(n)
            .map(|u| u.iter().map(|(k, c)| (k.to_ascii_lowercase(), c.clone())).collect())
            .unwrap_or_default()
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
        let c = self.uses.get(n)?.iter().find(|(k, _)| same(k))?.1.clone();
        self.subckt_of.get(&c).filter(|r| r.as_str() != m).cloned()
    }
}

/// What renaming changes (7.6): the definitions renamed, the files rewritten and their text.
struct Rewritten {
    /// The object, the name, the name in the run.
    renamed: Vec<(String, String, String)>,
    rewrite: BTreeSet<(String, String)>,
    /// Path in the run directory, text.
    written: Vec<(String, String)>,
    /// The paths that would be written into a copy and cannot be ([`unsafe_path`]).
    bad: Vec<String>,
}

fn src_of(f: &Found) -> String {
    format!("src/{}-{}", f.prefix(), f.hash())
}

fn abs_in(f: &Found, p: &str) -> String {
    let d = std::path::absolute(&f.dir).unwrap_or_else(|_| f.dir.clone());
    shown(&d.join(p))
}

impl Rewritten {
    /// Where the run finds a file of `n`: its copy when rewritten, else in the object directory.
    fn path_of(&self, tree: &BTreeMap<String, Found>, n: &str, p: &str) -> String {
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
fn rewrites(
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
    loop {
        let mut more = Vec::new();
        for (key, incs) in &includes {
            if rewrite.contains(key) {
                continue;
            }
            for i in incs {
                if let Ok(t) = netlist::resolve(&key.1, &i.text) {
                    if rewrite.contains(&(key.0.clone(), t)) {
                        more.push(key.clone());
                    }
                }
            }
        }
        if more.is_empty() {
            break;
        }
        rewrite.extend(more);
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
fn objects_of(tree: &BTreeMap<String, Found>) -> Vec<(String, String, PathBuf)> {
    tree.values().map(|f| (f.name.clone(), f.hashed.clone(), f.dir.clone())).collect()
}

/// The files of the trees only for checking and drawing: the file dependencies of each object
/// (device definition files; matched, or reported when they cannot be, never stopping), and the
/// `symbol.rnl` of each module definition.
fn check_only_of(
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

/// Assemble a run (see the module's documentation).
pub fn assemble(
    input: &Input,
    owner: &Owner,
    objects: &mut dyn Objects,
    map: Option<&LocalFiles>,
    hashes: &mut Hashes,
    opts: &Options,
) -> Result<Assembled, Vec<Problem>> {
    let one = |m: String| vec![stop("E_RUN", "", m)];
    let find = |o: &mut dyn Objects, n: &str, what: &str| -> Result<Found, Vec<Problem>> {
        o.find(n).map_err(|m| vec![stop("E_RUN_FIND", n, format!("{what}: {m}"))])
    };
    let mut notices: Vec<String> = Vec::new();

    // 1. the objects and their trees
    let tbn = find(objects, &input.tbn, "the testbench")?;
    let dut = find(objects, &input.dut, "the circuit netlist tested")?;
    if tbn.prefix() != "tbn" || tbn.type_file.is_none() {
        return Err(one(format!("{} is not a testbench with tbn.yaml", tbn.name)));
    }
    if dut.prefix() != "ckt" || dut.type_file.is_none() {
        return Err(one(format!("{} is not a circuit netlist with ckt.yaml", dut.name)));
    }
    let adp = match &input.adp {
        Some(a) => Some(find(objects, a, "the adapter")?),
        None => None,
    };
    let (tree, dut_tree) = walk(objects, &[&dut, &tbn], adp.as_ref())?;
    type_checked(&tree)?;
    let mut problems = Vec::new();
    // the circuits of the tree: the one tested first, then by object name
    let mut circuits: Vec<String> = dut_tree.iter().filter(|n| name::prefix_of(n) == Some("ckt")).cloned().collect();
    circuits.sort_by(|a, b| (a != &dut.name, &tree[a].hashed).cmp(&(b != &dut.name, &tree[b].hashed)));
    circuits.dedup();

    // 2. the language and the results
    let tbn_files = netlist_list(&tbn);
    let Some(first) = tbn_files.first().cloned() else { return Err(one(format!("{} has no files.netlist", tbn.name))) };
    let lang = netlist::lang(&first);
    if !matches!(lang, Lang::Spectre | Lang::Spice) {
        return Err(one(format!("the testbench's first netlist {first} is neither Spectre nor SPICE (Annex D.1)")));
    }
    let results = tbn.tf("analyze").and_then(|a| a.get("results")).and_then(Node::as_str).unwrap_or("").to_string();
    let want = if lang == Lang::Spectre { "psfascii" } else { "nutascii" };
    if results != want {
        return Err(one(format!(
            "analyze.results is '{results}': a {} run writes {want} only (Annex D)",
            if lang == Lang::Spectre { "Spectre" } else { "SPICE" }
        )));
    }
    if input.statistics.is_some() && lang != Lang::Spectre {
        return Err(one("0.2 defines no Monte Carlo simulation for SPICE (Annex D.3)".into()));
    }
    // the languages of the models, by their extensions (Annex D.1): Verilog-A only in a Spectre
    // run, and without a section, which Verilog-A has not
    for m in &input.models {
        match netlist::lang(&m.file) {
            Lang::VerilogA if lang != Lang::Spectre => problems.push(stop(
                "E_RUN_LANGUAGE",
                format!("models/{}", m.file),
                "a model of Verilog-A, which a SPICE run does not include (Annex D.3): run the testbench in Spectre",
            )),
            Lang::Spectre if lang != Lang::Spectre => problems.push(stop(
                "E_RUN_LANGUAGE",
                format!("models/{}", m.file),
                "a model of Spectre, which a SPICE run does not include (Annex D.3)",
            )),
            Lang::VerilogA if m.section.is_some() => problems.push(stop(
                "E_RUN_MODEL",
                format!("models/{}", m.file),
                format!(
                    "a model of Verilog-A with the section {}: Verilog-A has no sections",
                    m.section.as_deref().unwrap_or("")
                ),
            )),
            Lang::Verilog => problems.push(stop(
                "E_RUN_LANGUAGE",
                format!("models/{}", m.file),
                "Verilog and SystemVerilog are not taken in 0.2 (Annex D.1)",
            )),
            _ => {}
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    // what goes into the netlist as it is written: one line, no control character, so that no
    // value can start a statement of its own (7.6, chapter 11)
    for m in &input.models {
        if unsafe_value(&m.file) {
            problems.push(stop(
                "E_RUN_INPUT",
                "models",
                format!("{:?}: a file name with a control character, or ending with a backslash", m.file),
            ));
        }
        if let Some(sec) = &m.section {
            if !safe_netlist_token(sec) {
                problems.push(stop(
                    "E_RUN_INPUT",
                    format!("models/{}", m.file),
                    format!(
                        "the section {sec:?} has white space, a quote or a control character, or ends with a backslash"
                    ),
                ));
            }
        }
    }
    for (what, m) in [("parameters", &input.parameters), ("options", &input.options)] {
        for (k, v) in m {
            if unsafe_value(k) || k.chars().any(char::is_whitespace) || unsafe_value(&v.netlist) {
                problems.push(stop(
                    "E_RUN_INPUT",
                    format!("{what}/{}", k.escape_debug()),
                    "a name with white space, or a name or value with a control character or ending with a backslash, \
                     cannot be written into a netlist",
                ));
            }
        }
    }
    for (probe, net) in &input.probes {
        if !safe_netlist_token(net) {
            problems.push(stop(
                "E_RUN_INPUT",
                format!("probes/{}", probe.escape_debug()),
                format!("{net:?} is no net name"),
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    // 3. the input against the testbench
    let tty =
        tbn.type_file.clone().unwrap_or(Node { value: Value::Null, span: tbn.manifest.span, style: Style::Plain });
    let socket = tbn.tf_str("socket").unwrap_or("").to_string();
    if socket.is_empty() {
        return Err(one(format!("{} has no socket", tbn.name)));
    }
    let probe_names: Vec<String> = tty
        .get("probes")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| p.get("name").and_then(Node::as_str).map(str::to_string))
        .collect();
    {
        let mut a: Vec<&String> = probe_names.iter().collect();
        let mut b: Vec<&String> = input.probes.keys().collect();
        a.sort();
        b.sort();
        if a != b {
            problems.push(stop(
                "E_RUN_INPUT",
                "probes",
                format!("probes are given for exactly the testbench's probes ({})", probe_names.join(", ")),
            ));
        }
    }
    let declared = |k: &str| -> Vec<(String, Node)> {
        tty.get(k).and_then(Node::as_map).unwrap_or(&[]).iter().map(|(k, v)| (k.text.clone(), v.clone())).collect()
    };
    let mut parameters = BTreeMap::new();
    for (k, d) in declared("parameters") {
        match input.parameters.get(&k) {
            Some(v) => {
                parameters.insert(k, v.clone());
            }
            None => match d.get("default").and_then(|x| scalar(x, &tbn.type_bytes)) {
                Some(v) => {
                    parameters.insert(k, v);
                }
                None => {
                    problems.push(stop("E_RUN_INPUT", format!("parameters/{k}"), "no value and no default"));
                }
            },
        }
    }
    for k in input.parameters.keys() {
        if !parameters.contains_key(k) && !declared("parameters").iter().any(|(x, _)| x == k) {
            problems.push(stop("E_RUN_INPUT", format!("parameters/{k}"), "not a parameter of the testbench"));
        }
    }
    let mut options = BTreeMap::new();
    for (k, d) in declared("options") {
        match input.options.get(&k) {
            Some(v) => {
                options.insert(k, v.clone());
            }
            None => {
                if let Some(v) = d.get("default").and_then(|x| scalar(x, &tbn.type_bytes)) {
                    options.insert(k, v);
                }
            }
        }
    }
    for k in input.options.keys() {
        if !declared("options").iter().any(|(x, _)| x == k) {
            problems.push(stop("E_RUN_INPUT", format!("options/{k}"), "not an option the testbench declares"));
        }
    }
    // the values as they will be written, the defaults of the testbench in them: one line each,
    // never empty (7.6)
    for (what, m) in [("parameters", &parameters), ("options", &options)] {
        for (k, v) in m {
            // a string holds no double quote either; a single quote may stand, as in `'1.8*k'`
            let string = matches!(v.json, J::String(_));
            if (string && !safe_netlist_token(&v.netlist))
                || (!string && (unsafe_value(&v.netlist) || v.netlist.is_empty()))
            {
                problems.push(stop(
                    "E_RUN_INPUT",
                    format!("{what}/{}", k.escape_debug()),
                    format!("the value {:?} cannot be written as a single safe netlist token (7.6)", v.netlist),
                ));
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    // the files of the run
    let mut files: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for n in circuits.iter().chain(std::iter::once(&tbn.name)) {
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
    for (n, fs) in &files {
        for (p, _) in fs {
            let l = netlist::lang(p);
            let ok = match lang {
                Lang::Spectre => matches!(l, Lang::Spectre | Lang::Spice | Lang::VerilogA),
                _ => l == Lang::Spice,
            };
            if !ok {
                problems.push(stop(
                    "E_RUN_LANGUAGE",
                    format!("{n}:{p}"),
                    format!("a {} run does not include this file's language (Annex D.3)", "SPICE"),
                ));
            }
        }
    }
    // the testbench declares none of its parameters and sets none of its options (14.3)
    for (p, t) in &files[&tbn.name] {
        for (line, k, fold) in netlist::declared_parameters(p, t) {
            let same = |x: &str| x == k || (fold && x.eq_ignore_ascii_case(&k));
            if parameters.keys().any(|x| same(x)) || declared("parameters").iter().any(|(x, _)| same(x)) {
                problems.push(stop(
                    "E_RUN_TBN",
                    format!("{}:{p}:{line}", tbn.name),
                    format!("the netlist declares the parameter {k}, which the conditions give"),
                ));
            }
        }
        for (line, k) in netlist::set_options(p, t) {
            if declared("options").iter().any(|(x, _)| *x == k) {
                problems.push(stop(
                    "E_RUN_TBN",
                    format!("{}:{p}:{line}", tbn.name),
                    format!("the netlist sets the option {k}, which the conditions give"),
                ));
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let (bodies, defined) = bodies_of(&files)?;
    // 5. the run's names
    let socket_low = socket.to_ascii_lowercase();
    let naming = Naming::of(&tree, &defined, &circuits, Some(&socket_low))?;
    let uses_of = |n: &str| naming.uses_of(n);
    let dut_low = dut.tf_str("subckt").unwrap_or("").to_ascii_lowercase();
    let dut_subckt = naming.subckt_of[&dut.name].clone();
    // 3 (last): the subcircuit tested has a default for each parameter (13.2)
    if let Some(b) = bodies.get(&(dut.name.clone(), dut_low.clone())) {
        if !b.without_default.is_empty() {
            return Err(one(format!(
                "the subcircuit {} of {} has parameters without a default value ({}): as the block tested it needs one for each, as no value is given to it in a run (13.2)",
                b.name,
                dut.name,
                b.without_default.join(", ")
            )));
        }
    }

    // 6. the probes, each net found in the circuit tested
    let (wrapper_inst, sep) = if lang == Lang::Spectre { ("toa_dut", ".") } else { ("Xtoa_dut", ".") };
    let first_text = files[&tbn.name].iter().find(|(p, _)| *p == first).map(|(_, t)| t.clone()).unwrap_or_default();
    let mut sockets: Vec<String> = Vec::new();
    for (p, t) in &files[&tbn.name] {
        for s in places::stmts(p, t) {
            if let Some((ni, mi, _)) = places::instance(&s) {
                if s.word(mi).eq_ignore_ascii_case(&socket) && !sockets.iter().any(|x| x == s.word(ni)) {
                    sockets.push(s.word(ni).to_string());
                }
            }
        }
    }
    if sockets.is_empty() {
        return Err(one(format!("the testbench instantiates no {socket}")));
    }
    // the instances of socket and the probes only at the top level of the first netlist, and no
    // definition of socket in the testbench (7.6, 14.2): otherwise the run would not measure what
    // the input says
    if defined.get(&socket.to_ascii_lowercase()).is_some_and(|d| d.iter().any(|(n, _)| *n == tbn.name)) {
        problems.push(stop("E_RUN_TBN", &tbn.name, format!("the testbench defines a subcircuit {socket} itself")));
    }
    for (p, t) in &files[&tbn.name] {
        let all = places::stmts(p, t);
        let depth_at = |pos: usize| all.iter().find(|s| s.start <= pos && pos < s.end).map_or(0, |s| s.depth);
        for s in &all {
            if let Some((ni, mi, _)) = places::instance(s) {
                if s.word(mi).eq_ignore_ascii_case(&socket) && (*p != first || s.depth > 0) {
                    problems.push(stop(
                        "E_RUN_TBN",
                        format!("{}:{p}:{}", tbn.name, s.line),
                        format!(
                            "the instance {} of {socket} is not at the top level of the first netlist {first}",
                            s.word(ni)
                        ),
                    ));
                }
            }
        }
        match places::probe_places(p, t, &sockets, &probe_names) {
            Ok(probes) => {
                for (at, _, inst, probe) in probes {
                    if *p != first || depth_at(at) > 0 {
                        problems.push(stop(
                            "E_RUN_PROBE",
                            format!("{}:{p}", tbn.name),
                            format!("the probe {inst}.{probe} is not at the top level of the first netlist {first}"),
                        ));
                    }
                }
            }
            Err(why) => problems.push(stop("E_RUN_PROBE", format!("{}:{p}", tbn.name), why)),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let fold = |l: Lang| l == Lang::Spice;
    let find_net = |path: &str| -> Result<(), String> {
        let comps: Vec<&str> = path.split('.').collect();
        let mut at = (dut.name.clone(), dut_low.clone());
        for (i, c) in comps.iter().enumerate() {
            let Some(b) = bodies.get(&at) else { return Err(format!("{} cannot be read", at.1)) };
            let eq = |a: &str| if fold(b.lang) { a.eq_ignore_ascii_case(c) } else { a == *c };
            if i + 1 == comps.len() {
                if b.ports.iter().any(|x| eq(x)) || b.instances.iter().any(|x| x.nodes.iter().any(|y| eq(y))) {
                    return Ok(());
                }
                return Err(if b.nodes_unknown {
                    format!("whether {} has a net {c} cannot be told", b.name)
                } else {
                    format!("{} has no net {c}", b.name)
                });
            }
            let Some(inst) = b.instances.iter().find(|x| eq(&x.name)) else {
                return Err(format!("{} has no instance {c}", b.name));
            };
            let low = inst.master.to_ascii_lowercase();
            if bodies.contains_key(&(at.0.clone(), low.clone())) {
                at = (at.0.clone(), low);
            } else if let Some(cn) = uses_of(&at.0).get(&low) {
                let s = tree[cn].tf_str("subckt").unwrap_or("").to_ascii_lowercase();
                at = (cn.clone(), s);
            } else {
                return Err(format!(
                    "the instance {c} is of {}, which is no subcircuit of the tree: what is in it cannot be told",
                    inst.master
                ));
            }
        }
        Err("an empty net".into())
    };
    for (probe, net) in &input.probes {
        if let Err(why) = find_net(net) {
            problems.push(stop(
                "E_RUN_PROBE",
                format!("probes/{probe}"),
                format!("{net}: {why}; a probe is never run not knowing where it goes (7.6)"),
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut probe_full: BTreeMap<String, String> = BTreeMap::new();
    let mut reps_first: Vec<(usize, usize, String)> = Vec::new();
    let probes = places::probe_places(&first, &first_text, &sockets, &probe_names)
        .map_err(|why| vec![stop("E_RUN_PROBE", format!("{}:{first}", tbn.name), why)])?;
    for (s, e, inst, probe) in probes {
        let Some(net) = input.probes.get(&probe) else { continue };
        let full = format!("{inst}{sep}{wrapper_inst}{sep}{net}");
        probe_full.insert(first_text[s..e].to_string(), full.clone());
        reps_first.push((s, e, full));
    }

    // the wrapper's ports
    let ifc_pins = |ifc: &str| -> Vec<Pin> {
        tree.get(ifc).and_then(|f| f.type_file.as_ref()).map(toa_types::pins).unwrap_or_default()
    };
    let tbn_ifc = tbn.tf_str("ifc").unwrap_or("").to_string();
    let dut_ifc = dut.tf_str("ifc").unwrap_or("").to_string();
    let tbn_pins = ifc_pins(&tbn_ifc);
    if tbn_pins.is_empty() {
        return Err(one(format!("the module definition {tbn_ifc} of the testbench has no pins here")));
    }
    let Some(n_ports) = toa_types::port_count(&tbn_pins) else { return Err(one(TOO_MANY_PORTS.into())) };
    // the same module definition by its object name: a draft's is the one sealing it now gives
    let same_ifc =
        tbn_ifc == dut_ifc || tree.get(&tbn_ifc).zip(tree.get(&dut_ifc)).is_some_and(|(a, b)| a.hashed == b.hashed);
    let ports = if same_ifc {
        if adp.is_some() {
            return Err(one("the testbench and the circuit tested have the same module definition: no adapter".into()));
        }
        let mut v = Vec::new();
        reserve(&mut v, n_ports).map_err(one)?;
        v.extend((1..=n_ports).map(|i| format!("p{i}")));
        v
    } else {
        let Some(a) = &adp else {
            return Err(one(format!(
                "the module definitions differ ({tbn_ifc}, {dut_ifc}): an adapter is needed (17.3)"
            )));
        };
        let pair: Vec<&str> =
            a.tf("ifc").and_then(Node::as_seq).unwrap_or(&[]).iter().filter_map(Node::as_str).collect();
        if a.tf_str("kind") != Some("ifc") || !(pair.contains(&tbn_ifc.as_str()) && pair.contains(&dut_ifc.as_str())) {
            return Err(one(format!("the adapter {} does not join {tbn_ifc} and {dut_ifc}", a.name)));
        }
        wrapper_ports(&tbn_pins, &ifc_pins(&dut_ifc), Some((a, &dut_ifc))).map_err(one)?
    };
    if ports.len() as u64 != n_ports {
        return Err(one(format!("{} ports for the wrapper, which has {n_ports}", ports.len())));
    }

    // 4. the files of this machine
    let owner_items = object::dependencies(&owner.manifest).file;
    let mut models = Vec::new();
    let mut file_items: Vec<FileItem> = Vec::new();
    let mut mapped: BTreeMap<String, BTreeSet<PathBuf>> = BTreeMap::new();
    let need_map = |m: Option<&LocalFiles>| -> Result<LocalFiles, Vec<Problem>> {
        m.cloned().ok_or_else(|| {
            one("no workspace list with file lines to match the models to files of this machine (7.6)".into())
        })
    };
    let needed: Vec<String> = input
        .models
        .iter()
        .map(|m| m.file.clone())
        .chain(owner.extras.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if !needed.is_empty() {
        let lf = need_map(map)?;
        for f in &needed {
            let Some(item) = owner_items.iter().find(|i| &i.file == f) else {
                problems.push(stop("E_RUN_MODEL", f, format!("{f} is not in dependencies.file of {}", owner.name)));
                continue;
            };
            match match_file(&lf, &owner.name, item, hashes) {
                Ok(m) => {
                    mapped.entry(f.clone()).or_default().insert(m.path.clone());
                    file_items.push(item.clone());
                }
                Err(why) => problems.push(stop("E_RUN_MODEL", f, why.to_string())),
            }
        }
        for m in &input.models {
            if let Some(p) = mapped.get(&m.file).and_then(|s| s.iter().next()) {
                models.push(UsedModel {
                    file: m.file.clone(),
                    section: m.section.clone(),
                    path: p.clone(),
                    sha256: hashes.sha256(p).ok(),
                });
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let check_only = check_only_of(&tree, map, hashes, &mut mapped, &mut notices);

    // 5 and 7: what changes in each file
    let tbn_key = (tbn.name.clone(), first.clone());
    let mut extra: Vec<Rep> = reps_first;
    // the Monte Carlo statement around the analyses (Annex D.2)
    if let Some(st) = &input.statistics {
        for (name, netlists) in &files {
            for (path, text) in netlists {
                if (name != &tbn.name || path != &first) && places::has_analysis(path, text) {
                    return Err(one(format!(
                        "the analysis in {name}:{path} is outside the testbench's first netlist {first} (Annex D.2)"
                    )));
                }
            }
        }
        let (s, e) = places::analyses_span(&first, &first_text).ok_or_else(|| {
            one(format!(
                "the analyses in {first} must be consecutive Spectre analyses at the top level or within their sweeps (Annex D.2)"
            ))
        })?;
        if !(1..=2_147_483_647).contains(&st.seed) {
            return Err(one(format!("the seed {} is not one Spectre takes (1 to 2147483647)", st.seed)));
        }
        let (firstrun, numruns) = opts.samples.unwrap_or((st.first, st.last - st.first + 1));
        let variations = match st.method.as_str() {
            "mismatch" => "mismatch",
            "process" => "process",
            _ => "all",
        };
        let sampling = match st.sampling.as_str() {
            "random" => "standard".to_string(),
            "lhs" => format!("lhs numbins={}", st.points),
            s => s.to_string(),
        };
        let mut head = format!(
            "{MC_STATEMENT} montecarlo variations={variations} sampling={sampling} seed={} firstrun={firstrun} numruns={numruns} donominal=no savefamilyplots=yes",
            st.seed
        );
        if st.method != "process" {
            head.push_str(&format!(" dut=[{}]", sockets.join(" ")));
        }
        head.push_str(" {\n");
        extra.push((s, s, head));
        extra.push((e, e, "\n}".into()));
    }
    let rw = rewrites(&tree, &files, &defined, &naming, vec![(tbn_key, extra)]);
    let renamed = rw.renamed.clone();
    let written = rw.written.clone();

    // the top file (Annex D): every file by its full path, a rewritten copy by the one it has in
    // the run directory, as files not rewritten by theirs in the object directories
    let run_abs = std::path::absolute(&opts.out).unwrap_or_else(|_| opts.out.clone());
    let path_of = |n: &str, p: &str| {
        let at = rw.path_of(&tree, n, p);
        if rw.rewrite.contains(&(n.to_string(), p.to_string())) {
            shown(&run_abs.join(&at))
        } else {
            at
        }
    };
    // every path written into the top file, the run directory's own too, checked as it is
    // quoted: one that cannot be written stops the run (7.6)
    let bad = std::cell::RefCell::new(rw.bad.clone());
    let quoted = |p: &str| {
        if unsafe_path(p) {
            bad.borrow_mut().push(p.to_string());
        }
        quoted(p)
    };
    let mut top = String::new();
    let spice_in_spectre = |p: &str| lang == Lang::Spectre && netlist::lang(p) == Lang::Spice && opts.lang_switch;
    let spectre = lang == Lang::Spectre;
    if spectre {
        top.push_str("simulator lang=spectre\n");
    } else {
        top.push_str(&format!("* toa: {} on {}\n", tbn.hashed, dut.hashed));
    }
    for m in &models {
        // by its absolute path, as every path of the entry file (7.6)
        let p = shown(&std::path::absolute(&m.path).unwrap_or_else(|_| m.path.clone()));
        // a model of Verilog-A is included as Verilog-A (Annex D.1, D.2)
        if netlist::lang(&m.file) == Lang::VerilogA {
            top.push_str(&format!("ahdl_include {}\n", quoted(&p)));
            continue;
        }
        let line = match (spectre, &m.section) {
            (true, Some(s)) => format!("include {} section={s}\n", quoted(&p)),
            (true, None) => format!("include {}\n", quoted(&p)),
            (false, Some(s)) => format!(".lib {} {s}\n", quoted(&p)),
            (false, None) => format!(".include {}\n", quoted(&p)),
        };
        if spice_in_spectre(&m.file) {
            // written as SPICE writes it between the switches: a section by .lib (Annex D.3)
            let spice = match &m.section {
                Some(s) => format!(".lib {} {s}\n", quoted(&p)),
                None => format!(".include {}\n", quoted(&p)),
            };
            top.push_str(&format!("simulator lang=spice\n{spice}simulator lang=spectre\n"));
        } else {
            top.push_str(&line);
        }
    }
    for n in &circuits {
        for p in netlist_list(&tree[n]) {
            let at = quoted(&path_of(n, &p));
            match (spectre, netlist::lang(&p)) {
                (true, Lang::VerilogA) => top.push_str(&format!("ahdl_include {at}\n")),
                (true, _) if spice_in_spectre(&p) => {
                    top.push_str(&format!("simulator lang=spice\n.include {at}\nsimulator lang=spectre\n"))
                }
                (true, _) => top.push_str(&format!("include {at}\n")),
                (false, _) => top.push_str(&format!(".include {at}\n")),
            }
        }
    }
    let joined = ports.join(" ");
    let all_ports: Vec<String> = (1..=n_ports).map(|i| format!("p{i}")).collect();
    if spectre {
        top.push_str(&format!(
            "subckt {socket} ({})\n{wrapper_inst} ({joined}) {dut_subckt}\nends {socket}\n",
            all_ports.join(" ")
        ));
        top.push_str(&format!("include {}\n", quoted(&path_of(&tbn.name, &first))));
        if !parameters.is_empty() {
            let ps: Vec<String> = parameters.iter().map(|(k, v)| format!("{k}={}", v.netlist)).collect();
            top.push_str(&format!("parameters {}\n", ps.join(" ")));
        }
        if !options.is_empty() {
            let os: Vec<String> = options.iter().map(|(k, v)| format!("{k}={}", v.netlist)).collect();
            top.push_str(&format!("toaConditions options {}\n", os.join(" ")));
        }
    } else {
        top.push_str(&format!(
            ".subckt {socket} {}\n{wrapper_inst} {joined} {dut_subckt}\n.ends\n",
            all_ports.join(" ")
        ));
        top.push_str(&format!(".include {}\n", quoted(&path_of(&tbn.name, &first))));
        if !parameters.is_empty() {
            let ps: Vec<String> = parameters.iter().map(|(k, v)| format!("{k}={}", v.netlist)).collect();
            top.push_str(&format!(".param {}\n", ps.join(" ")));
        }
        if let Some(t) = options.get("temp") {
            top.push_str(&format!(".temp {}\n", t.netlist));
        }
        let os: Vec<String> =
            options.iter().filter(|(k, _)| *k != "temp").map(|(k, v)| format!("{k}={}", v.netlist)).collect();
        if !os.is_empty() {
            top.push_str(&format!(".options {}\n", os.join(" ")));
        }
        top.push_str(".end\n");
    }
    let bad = bad.into_inner();
    if !bad.is_empty() {
        return Err(unsafe_paths(&bad));
    }
    let top_name = if spectre { "input.scs" } else { "input.sp" };

    let mut used = Vec::new();
    for (n, fs) in &files {
        for (p, _) in fs {
            used.push(UsedFile {
                object: tree[n].hashed.clone(),
                file: p.clone(),
                path: rw.path_of(&tree, n, p),
                rewritten: rw.rewrite.contains(&(n.clone(), p.clone())),
            });
        }
    }
    let mut out_files = vec![(top_name.to_string(), top)];
    out_files.extend(written.iter().cloned());
    Ok(Assembled {
        dir: opts.out.clone(),
        top: top_name.to_string(),
        lang,
        tbn: tbn.clone(),
        dut: dut.clone(),
        adp: adp.clone(),
        circuits: circuits.iter().map(|n| (n.clone(), tree[n].hashed.clone())).collect(),
        results,
        probes: probe_full,
        nets: input.probes.clone(),
        parameters,
        options,
        models,
        statistics: input.statistics.clone(),
        sockets,
        file_items,
        renamed,
        rewritten: written.iter().map(|(p, _)| p.clone()).collect(),
        notices,
        files: used,
        check_only,
        objects: objects_of(&tree),
        written: out_files,
    })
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
    let top_ckt = objects.find(ckt).map_err(|m| vec![stop("E_RUN_FIND", ckt, m)])?;
    if top_ckt.prefix() != "ckt" || top_ckt.type_file.is_none() {
        return Err(one(format!("{} is not a circuit netlist with ckt.yaml", top_ckt.name)));
    }
    let (tree, first_tree) = walk(objects, &[&top_ckt], None)?;
    type_checked(&tree)?;
    let mut circuits: Vec<String> = first_tree.iter().filter(|n| name::prefix_of(n) == Some("ckt")).cloned().collect();
    circuits.sort_by(|a, b| (a != &top_ckt.name, &tree[a].hashed).cmp(&(b != &top_ckt.name, &tree[b].hashed)));
    circuits.dedup();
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
    let bad = std::cell::RefCell::new(rw.bad.clone());
    if unsafe_path(&shown(&run_dir)) {
        bad.borrow_mut().push(shown(&run_dir));
    }
    let quoted = |p: &str| {
        if unsafe_path(p) {
            bad.borrow_mut().push(p.to_string());
        }
        quoted(p)
    };
    let mut top = String::new();
    if spectre {
        top.push_str("simulator lang=spectre\n");
    }
    top.push_str(&format!("{} toa: the tree of {}\n", if spectre { "//" } else { "*" }, top_ckt.hashed));
    let mut used = Vec::new();
    for n in &circuits {
        for p in netlist_list(&tree[n]) {
            let at = quoted(&path_of(n, &p));
            match (spectre, netlist::lang(&p)) {
                (true, Lang::VerilogA) => top.push_str(&format!("ahdl_include {at}\n")),
                (true, _) => top.push_str(&format!("include {at}\n")),
                (false, _) => top.push_str(&format!(".include {at}\n")),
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
    let bad = bad.into_inner();
    if !bad.is_empty() {
        return Err(unsafe_paths(&bad));
    }
    let top_name = if spectre { "circuit.scs" } else { "circuit.sp" };
    let mut written = vec![(top_name.to_string(), top)];
    written.extend(rw.written.iter().cloned());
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

    /// Only a name that changes is rewritten, and an instance is matched to a definition as its
    /// language matches names (7.6, Annex D).
    #[test]
    fn instances_by_the_language() {
        let k = |n: &str, low: &str| (n.to_string(), low.to_string());
        let naming = Naming {
            names: [(k("a", "amp"), "Amp__0123abcd".to_string()), (k("a", "bias"), "Bias".to_string())].into(),
            written: [(k("a", "amp"), "Amp".to_string()), (k("a", "bias"), "Bias".to_string())].into(),
            subckt_of: [("c".to_string(), "latch".to_string())].into(),
            uses: [("a".to_string(), vec![("Latch".to_string(), "c".to_string())])].into(),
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
