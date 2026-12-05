//! The input of a run (7.6): the plan or record read, its values as YAML, a netlist and JSON write
//! them.

use std::collections::BTreeMap;

use serde_json::{json, Value as J};
use toa_core::manifest::{self, Node, Style, Value};
use toa_types::Test;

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
