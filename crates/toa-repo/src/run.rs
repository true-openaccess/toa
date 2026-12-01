//! What a run needs to be written down (7.6, chapter 16): the simulator and its `flags`, and the
//! draft of the evidence record. No tool of TOA runs a simulator or an analysis script
//! (docs/toa-commands.md 4.5): `toa-tpl assemble` and `toa-evd assemble` write a run directory and
//! its handoff, whoever runs reads that, and `toa-evd new` writes the record's draft from it.
//!
//! - **The command** a run would use: `spectre input.scs <flags> -format psfascii -raw results`, or
//!   `ngspice -b <flags> -r results/results.raw input.sp` with ASCII raw files. `<flags>` are
//!   those the testbench's `simulators` gives for that simulator. The switches for the results
//!   are the only ones added; `flags` that would change the format or place of the results
//!   conflict with them (7.6).

use std::collections::BTreeMap;

use serde_json::{json, Value};
use toa_core::manifest::{self, Node};
use toa_types::mc::Stats;
use toa_types::netlist::Lang;

use crate::assemble::Assembled;

/// The simulators this tool knows how to run (Annex D).
pub const SIMULATORS: &[&str] = &["spectre", "ngspice"];

/// Split a command line into words: white space separates, double or single quotes hold
/// white space. No shell is involved.
pub fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() || any {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if !cur.is_empty() || any {
        out.push(cur);
    }
    out
}

/// The simulator of a run's language (Annex D.2, D.3).
pub fn simulator_of(lang: Lang) -> &'static str {
    match lang {
        Lang::Spectre => "spectre",
        _ => "ngspice",
    }
}

/// The `flags` of the testbench's `simulators` entry for a simulator, if it has one.
pub fn flags_of(tbn_yaml: &Node, simulator: &str) -> Option<Vec<String>> {
    let e = tbn_yaml
        .get("simulators")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .find(|s| s.get("name").and_then(Node::as_str).is_some_and(|n| n.eq_ignore_ascii_case(simulator)))?;
    Some(
        e.get("flags")
            .and_then(Node::as_seq)
            .unwrap_or(&[])
            .iter()
            .filter_map(|f| f.as_str().map(str::to_string))
            .collect(),
    )
}

/// `environment.system` of a record: what this tool can tell, each left out when it cannot.
#[derive(Debug, Clone, Default)]
pub struct System {
    pub os: Option<String>,
    pub cpu: Option<String>,
    pub threads: Option<usize>,
}

impl System {
    /// This machine: the system and architecture, the model of the processor where the system
    /// tells it without running a program (`/proc/cpuinfo` on Linux), and the threads available.
    pub fn here() -> System {
        let cpu = std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split_once(':'))
                .map(|(_, v)| v.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|v| !v.is_empty())
        });
        System {
            os: Some(format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
            cpu,
            threads: std::thread::available_parallelism().ok().map(|n| n.get()),
        }
    }

    pub fn json(&self) -> Option<Value> {
        let mut m = serde_json::Map::new();
        if let Some(o) = self.os.as_ref().filter(|o| !o.is_empty()) {
            m.insert("os".into(), json!(o));
        }
        if let Some(c) = self.cpu.as_ref().filter(|c| !c.is_empty()) {
            m.insert("cpu".into(), json!(c));
        }
        if let Some(t) = self.threads.filter(|t| *t >= 1) {
            m.insert("threads".into(), json!(t));
        }
        (!m.is_empty()).then_some(Value::Object(m))
    }
}

// ------------------------------------------------------------------ writing YAML

/// A string as TOA YAML writes it: plain when it reads back as itself, else double-quoted.
pub fn yaml_str(s: &str) -> String {
    let plain_ok = !s.is_empty()
        && !s.starts_with([
            ' ', '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`',
        ])
        && !s.ends_with(' ')
        && !s.ends_with(':')
        && !s.contains(": ")
        && !s.contains(" #")
        && !s.contains(['\n', '\t', ',', '[', ']', '{', '}'])
        && s.chars().all(|c| !needs_escape(c))
        && matches!(manifest::plain_value(s), Ok(manifest::Value::Str(ref v)) if v == s);
    if plain_ok {
        s.to_string()
    } else {
        double_quoted(s)
    }
}

/// A character 3.2.3 rule 1 does not let stand in a file, or that some readers take for a line
/// break or leave out: written as an escape in double quotes (rule 12).
fn needs_escape(c: char) -> bool {
    let o = c as u32;
    o < 0x20
        || (0x7f..=0x9f).contains(&o)
        || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}')
}

/// A string in double quotes, with the escapes of rule 12 of 3.2.3: so every string reads back.
fn double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if needs_escape(c) && (c as u32) <= 0xff => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if needs_escape(c) => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A string as the value of a block mapping writes it: as [`yaml_str`], but `,`, `[`, `]`, `{`
/// and `}` inside are plain there (3.2.3 rule 8 is for flow collections).
pub fn yaml_block(s: &str) -> String {
    let flowless: String = s.chars().map(|c| if matches!(c, ',' | '[' | ']' | '{' | '}') { 'x' } else { c }).collect();
    if !s.starts_with(['[', ']', '{', '}', ',']) && yaml_str(&flowless) == flowless {
        s.to_string()
    } else {
        yaml_str(s)
    }
}

/// A number as TOA YAML writes it: a float with a dot and a signed exponent (3.2.3).
fn yaml_number(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() => toa_core::manifest::float_text(f),
        _ => n.to_string(),
    }
}

/// A JSON value as flow YAML.
pub fn yaml_flow(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => yaml_number(n),
        Value::String(s) => yaml_str(s),
        Value::Array(a) => format!("[{}]", a.iter().map(yaml_flow).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter().map(|(k, x)| format!("{}: {}", yaml_str(k), yaml_flow(x))).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// A mapping of names to values written as they were written (`Scalar::yaml`), in flow.
fn flow_written(m: &BTreeMap<String, crate::assemble::Scalar>) -> String {
    format!("{{{}}}", m.iter().map(|(k, v)| format!("{}: {}", yaml_str(k), v.yaml)).collect::<Vec<_>>().join(", "))
}

/// The statistics of a metric as `metrics` of a record of the kind `mc` writes them (16.3).
pub fn stats_json(s: &Stats) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("n".into(), json!(s.n));
    m.insert("failed".into(), json!(s.failed));
    for (k, v) in [("mean", s.mean), ("sigma", s.sigma), ("min", s.min), ("max", s.max)] {
        if let Some(v) = v {
            m.insert(k.into(), json!(v));
        }
    }
    Value::Object(m)
}

// ------------------------------------------------------------------ the record

/// What the evidence record holds besides the assembly (16.1, 16.2).
#[derive(Debug, Clone, Default)]
pub struct Record {
    pub title: String,
    pub license: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    /// The test of the plan it ran, and the plan.
    pub test: Option<String>,
    pub plan: Option<String>,
    /// `each` or `batch`, for the kind `mc`.
    pub mode: Option<String>,
    /// The samples this run made, when not those of the input (`--sample K`): first and last.
    pub range: Option<(i64, i64)>,
    pub simulator: String,
    pub version: String,
    pub command: String,
    pub python: Option<String>,
    pub system: Option<System>,
    pub note: Option<String>,
    /// For the kind `sim`: each metric obtained.
    pub metrics: BTreeMap<String, f64>,
    /// For the kind `mc`: the statistics of each metric, in the testbench's order.
    pub stats: Vec<(String, Stats)>,
    /// Files under `evidence/`: path, format, label.
    pub evidence: Vec<(String, String, Option<String>)>,
}

/// The manifest of the record (16.1).
pub fn record_manifest(a: &Assembled, r: &Record) -> String {
    let mut y = String::from("toa: 1\ntype: evd\n");
    if let Some(l) = &r.license {
        y.push_str(&format!("license: {}\n", yaml_block(l)));
    }
    if let Some(au) = &r.author {
        y.push_str(&format!("author: {}\n", yaml_block(au)));
    }
    y.push_str(&format!("title: {}\n", yaml_block(&r.title)));
    if let Some(d) = &r.description {
        y.push_str(&format!("description: {}\n", yaml_block(d)));
    }
    y.push_str("dependencies:\n  toa:\n");
    y.push_str(&format!("  - {}\n  - {}\n", a.dut.hashed, a.tbn.hashed));
    if let Some(x) = &a.adp {
        y.push_str(&format!("  - {}\n", x.hashed));
    }
    if !a.file_items.is_empty() {
        y.push_str("  file:\n");
        for f in &a.file_items {
            let mut m = serde_json::Map::new();
            m.insert("file".into(), json!(f.file));
            if !f.matches.is_empty() {
                m.insert("match".into(), json!(f.matches));
            }
            if let Some(s) = &f.sha256 {
                m.insert("sha256".into(), json!(s));
            }
            y.push_str(&format!("  - {}\n", yaml_flow(&Value::Object(m))));
        }
    }
    if let Some(p) = &r.plan {
        y.push_str(&format!("references:\n  toa:\n  - {p}\n"));
    }
    y
}

/// The type file of the record (16.2, 16.3).
pub fn record_type_file(a: &Assembled, r: &Record) -> String {
    let mc = a.statistics.is_some();
    let mut y = format!("kind: {}\n", if mc { "mc" } else { "sim" });
    y.push_str(&format!("dut: {}\ntbn: {}\n", a.dut.hashed, a.tbn.hashed));
    if let Some(x) = &a.adp {
        y.push_str(&format!("adp: {}\n", x.hashed));
    }
    if let Some(t) = &r.test {
        y.push_str(&format!("test: {}\n", yaml_block(t)));
    }
    // the probes as the input gives them: the probe and its net
    let probes = a.probe_nets();
    if !probes.is_empty() {
        y.push_str(&format!("probes: {}\n", yaml_flow(&json!(probes))));
    }
    let c = a.conditions(r.mode.as_deref());
    // parameters, options and models are always written, empty too (16.2)
    y.push_str("conditions:\n");
    if a.parameters.is_empty() {
        y.push_str("  parameters: {}\n");
    } else {
        y.push_str(&format!("  parameters: {}\n", flow_written(&a.parameters)));
    }
    if a.options.is_empty() {
        y.push_str("  options: {}\n");
    } else {
        y.push_str(&format!("  options: {}\n", flow_written(&a.options)));
    }
    match c.get("models").and_then(Value::as_array).filter(|ms| !ms.is_empty()) {
        Some(ms) => {
            y.push_str("  models:\n");
            for m in ms {
                y.push_str(&format!("  - {}\n", yaml_flow(m)));
            }
        }
        None => y.push_str("  models: []\n"),
    }
    if let Some(s) = c.get("statistics") {
        // the samples of this run: first and last as made, written when not the defaults
        let mut s = s.clone();
        if let (Some((f, l)), Some(m)) = (r.range, s.as_object_mut()) {
            let points = m.get("points").and_then(Value::as_i64).unwrap_or(l);
            m.remove("first");
            m.remove("last");
            let mode = m.remove("mode");
            if f != 1 {
                m.insert("first".into(), json!(f));
            }
            if l != points {
                m.insert("last".into(), json!(l));
            }
            if let Some(x) = mode {
                m.insert("mode".into(), x);
            }
        }
        y.push_str(&format!("  statistics: {}\n", yaml_flow(&s)));
    }
    y.push_str("environment:\n");
    let sim = json!({"name": r.simulator, "version": r.version, "command": r.command});
    y.push_str(&format!("  simulator: {}\n", yaml_flow(&sim)));
    if let Some(py) = &r.python {
        y.push_str(&format!("  analysis: {}\n", yaml_flow(&json!({"python": py}))));
    }
    if let Some(sys) = r.system.as_ref().and_then(System::json) {
        y.push_str(&format!("  system: {}\n", yaml_flow(&sys)));
    }
    if let Some(n) = &r.note {
        y.push_str(&format!("  note: {}\n", yaml_block(n)));
    }
    if mc {
        if r.stats.is_empty() {
            y.push_str("metrics: {}\n");
        } else {
            y.push_str("metrics:\n");
            for (k, st) in &r.stats {
                y.push_str(&format!("  {}: {}\n", yaml_str(k), yaml_flow(&stats_json(st))));
            }
        }
    } else if r.metrics.is_empty() {
        y.push_str("metrics: {}\n");
    } else {
        y.push_str("metrics:\n");
        for (k, v) in &r.metrics {
            y.push_str(&format!("  {}: {}\n", yaml_str(k), yaml_flow(&json!(v))));
        }
    }
    if !r.evidence.is_empty() {
        y.push_str("evidence:\n");
        for (p, k, l) in &r.evidence {
            let mut e = serde_json::Map::new();
            e.insert("path".into(), json!(p));
            e.insert("format".into(), json!(k));
            if let Some(l) = l {
                e.insert("label".into(), json!(l));
            }
            y.push_str(&format!("- {}\n", yaml_flow(&Value::Object(e))));
        }
    }
    y
}

/// What a draft of a record written before the run holds where the run gives the value. `toa
/// seal` stops on it, naming each place.
pub const FILL: &str = "TOA-FILL-IN";

/// The places of a record's `evd.yaml` that still hold [`FILL`], as `a/b` paths.
pub fn to_fill(evd: &Node) -> Vec<String> {
    let mut out = Vec::new();
    evd.walk(&mut Vec::new(), &mut |path, n| {
        if matches!(&n.value, toa_core::manifest::Value::Str(s) if s == FILL) {
            out.push(path.join("/"));
        }
    });
    out
}

/// The draft of a record of a run, before the run (docs/toa-commands.md 4.2, `toa-evd new`): its
/// `toa.yaml` and `evd.yaml`. What the assembly gives is filled in (`dut`, `tbn`, `adp`, `test`,
/// `conditions`, `probes`, the file dependencies as the plan declares them, the plan referenced,
/// the simulator's name); [`FILL`] where the run gives the value: the simulator's command and
/// version, each metric, the evidence.
pub fn draft_texts(a: &Assembled, r: &Record, metrics: &[String]) -> (String, String) {
    let r = Record {
        version: FILL.into(),
        command: FILL.into(),
        metrics: BTreeMap::new(),
        stats: Vec::new(),
        evidence: Vec::new(),
        ..r.clone()
    };
    let mut evd = record_type_file(a, &r);
    let mut filled = String::from(
        "metrics:
",
    );
    for id in metrics {
        filled.push_str(&format!(
            "  {}: {FILL}
",
            yaml_str(id)
        ));
    }
    evd = evd.replace(
        "metrics: {}
",
        if metrics.is_empty() {
            "metrics: {}
"
        } else {
            &filled
        },
    );
    evd.push_str(&format!(
        "evidence:
- {{path: {FILL}, format: {FILL}}}
"
    ));
    (record_manifest(a, &r), evd)
}

/// Check a record's draft as `evd` asks, but for the places still to fill in (and `samples.csv`,
/// which comes with the run); `lookup` finds the objects it names. The problems, and the places
/// to fill in.
pub fn check_draft(
    toa_yaml: &[u8],
    evd_yaml: &[u8],
    lookup: &dyn toa_types::Lookup,
) -> Result<(Vec<toa_core::Problem>, Vec<String>), String> {
    let m = manifest::parse(toa_yaml).map_err(|ps| format!("the record's toa.yaml does not read: {}", ps[0]))?;
    let t = manifest::parse_as(evd_yaml, "evd.yaml")
        .map_err(|ps| format!("the record's evd.yaml does not read: {}", ps[0]))?;
    let places = to_fill(&t);
    let files: Vec<(String, Vec<u8>)> =
        vec![("evd.yaml".into(), evd_yaml.to_vec()), ("toa.yaml".into(), toa_yaml.to_vec())];
    let mut problems = toa_core::object::check_manifest("evd", &m, &[], toa_core::object::Strictness::Sealing);
    problems.retain(|p| p.code != "E_FILE_MISSING");
    let o = toa_types::Object { manifest: &m, type_file: Some(&t), files: &files };
    problems.extend(toa_types::check("evd", &o, lookup));
    problems.retain(|p| {
        !places.iter().any(|x| p.path.ends_with(x.as_str()) || p.path.contains(&format!("{x}/")))
            && p.code != "E_MC_SAMPLES"
            && !p.message.contains(FILL)
    });
    Ok((problems, places))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_a_command() {
        assert_eq!(words("a 'b c' \"d\" ''"), ["a", "b c", "d", ""]);
    }

    /// Every string written reads back as it was (review 8, S18; Fable R8-12): DEL, the C1
    /// characters, U+2028, U+2029, U+FEFF and the rest that rule 1 does not let stand are escaped.
    #[test]
    fn every_string_reads_back() {
        let hard = [
            "a\u{7f}b",
            "a\u{85}b",
            "a\u{9f}",
            "x\u{2028}y",
            "x\u{2029}",
            "\u{feff}t",
            "a\u{fffe}",
            "q\"\\z",
            "tab\there",
            "line\nbreak",
            "\u{1}",
            "é and 中文",
            "",
            " lead",
            "trail ",
            "'quoted'",
        ];
        for t in hard {
            for written in [yaml_str(t), yaml_block(t)] {
                let n = manifest::parse(format!("x: {written}\n").as_bytes())
                    .unwrap_or_else(|e| panic!("{t:?} written {written:?}: {e:?}"));
                assert_eq!(n.get("x").and_then(manifest::Node::as_str), Some(t), "{written}");
            }
        }
    }

    #[test]
    fn yaml_values() {
        assert_eq!(yaml_str("CC-BY-4.0"), "CC-BY-4.0");
        assert_eq!(yaml_str("yes"), "\"yes\"");
        assert_eq!(yaml_str("n"), "\"n\"");
        assert_eq!(yaml_str("1.8"), "\"1.8\"");
        assert_eq!(yaml_str("a: b"), "\"a: b\"");
        assert_eq!(yaml_block("Buffer gain, gain/tt/hot"), "Buffer gain, gain/tt/hot");
        assert_eq!(yaml_block("[x]"), "\"[x]\"");
        assert_eq!(yaml_block("a: b, c"), "\"a: b, c\"");
        assert_eq!(
            yaml_flow(&json!({"vdd": 1.8, "k": 3, "t": 1e-12, "ok": true})),
            "{vdd: 1.8, k: 3, t: 1.0e-12, ok: true}"
        );
        let m =
            manifest::parse(format!("x: {}\n", yaml_flow(&json!({"a": "x y", "b": [1.5e20, -2]}))).as_bytes()).unwrap();
        assert_eq!(manifest::to_json(m.get("x").unwrap()), json!({"a": "x y", "b": [1.5e20, -2]}));
    }

    /// The numbers of metrics.json reach the record unchanged: read exactly (serde_json with
    /// float_roundtrip), written in the shortest form that reads back as the same number.
    #[test]
    fn numbers_keep_every_bit() {
        let mut texts: Vec<String> =
            ["4.767109420596355e-11", "0.1", "1e-300", "2.2250738585072014e-308", "-7.0e22", "123456789.12345679"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..20000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let f = f64::from_bits(x);
            if f.is_finite() {
                texts.push(format!("{f:e}"));
                texts.push(format!("{f:?}"));
            }
        }
        for t in &texts {
            let want: f64 = t.parse().unwrap();
            let read: Value = serde_json::from_str(&format!("{{\"m\": {t}}}")).unwrap();
            let got = read["m"].as_f64().unwrap();
            assert_eq!(got.to_bits(), want.to_bits(), "{t} read as {got:?}");
            let y = yaml_flow(&read["m"]);
            let back = manifest::parse(format!("m: {y}\n").as_bytes()).unwrap();
            let back = manifest::to_json(back.get("m").unwrap()).as_f64().unwrap();
            assert_eq!(back.to_bits(), want.to_bits(), "{t} written as {y}");
        }
    }

    #[test]
    fn the_system_as_far_as_known() {
        let s = System { os: Some("linux x86_64".into()), cpu: Some(String::new()), threads: None };
        assert_eq!(s.json(), Some(json!({"os": "linux x86_64"})));
        assert_eq!(System::default().json(), None);
    }
}
