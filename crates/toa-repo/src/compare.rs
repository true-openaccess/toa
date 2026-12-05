//! Comparing two evidence records (16.4; `toa-evd compare`): of the same testbench, two of the kind `sim`, or two of
//! the kind `mc` sample by sample when their input is the same, else by their statistics. Each
//! record is also held against what the testbench advises for the simulator.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use toa_core::manifest::{to_json, Node, Value as V};
use toa_core::object::{self, FileItem};
use toa_types::mc::{stats, Samples};

/// A record to compare: its manifest, its `evd.yaml`, and `samples.csv` for the kind `mc`.
#[derive(Debug, Clone)]
pub struct Rec {
    pub name: String,
    pub manifest: Node,
    pub evd: Node,
    pub samples: Option<Samples>,
}

/// What one metric gave on both sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Both obtained it, within its tolerance.
    Agrees,
    /// Both obtained it, beyond its tolerance; or only one side did.
    Differs,
    /// Neither obtained it: skipped.
    Neither,
}

/// The conclusion of comparing values (16.4): not for the comparison of statistics, which draws
/// none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Agree,
    Disagree,
    /// Nothing was compared, such as two runs that both failed.
    Insufficient,
}

impl Verdict {
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Agree => "same",
            Verdict::Disagree => "different",
            Verdict::Insufficient => "insufficient",
        }
    }
}

/// The statistics of one metric on both sides, and the difference (second minus first).
#[derive(Debug, Clone, PartialEq)]
pub struct StatRow {
    pub id: String,
    pub n: (u64, u64),
    pub failed_fraction: (Option<f64>, Option<f64>),
    pub mean: (Option<f64>, Option<f64>),
    pub sigma: (Option<f64>, Option<f64>),
}

/// One metric (of one sample, for `mc`): its id, the sample, the two values, the outcome.
/// A metric compared: its id, the sample (for `mc`), the two values as written, the outcome.
pub type MetricRow = (String, Option<i64>, Option<Value>, Option<Value>, Option<Outcome>);

/// The result of a comparison.
#[derive(Debug, Clone, Default)]
pub struct Comparison {
    /// `sim`, `mc` by sample, or `mc` by statistics.
    pub how: String,
    pub verdict: Option<Verdict>,
    /// By metric (and sample, for `mc`): the values and the outcome.
    pub metrics: Vec<MetricRow>,
    pub stats: Vec<StatRow>,
    /// Where the input is not the same, when it is not.
    pub differences: Vec<Difference>,
    /// "The environment differs from what the testbench advises", for each record (16.4).
    pub advice: Vec<String>,
}

fn s<'a>(n: &'a Node, k: &str) -> Option<&'a str> {
    n.get(k).and_then(Node::as_str)
}

/// The tolerance of each metric of the testbench: (abs, rel).
fn tolerances(tbn_yaml: &Node) -> Vec<(String, f64, f64)> {
    let num = |n: Option<&Node>| match n.map(|x| &x.value) {
        Some(V::Float(f)) => *f,
        Some(V::Int(i)) => *i as f64,
        _ => 0.0,
    };
    tbn_yaml
        .get("metrics")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|m| {
            let id = s(m, "id")?.to_string();
            let t = m.get("tolerance");
            Some((id, num(t.and_then(|t| t.get("abs"))), num(t.and_then(|t| t.get("rel")))))
        })
        .collect()
}

/// `|a − b| ≤ max(abs, rel × max(|a|, |b|))` (14.2). With no tolerance, the exact values. Else
/// as written, and on halves only where a side would run over for large finite numbers: halving
/// small ones would round them to 0.
pub fn within(a: f64, b: f64, abs: f64, rel: f64) -> bool {
    if a == b {
        return true;
    }
    if abs == 0.0 && rel == 0.0 {
        return false;
    }
    let diff = (a - b).abs();
    let bound = rel * a.abs().max(b.abs());
    if diff.is_finite() && bound.is_finite() {
        return diff <= abs.max(bound);
    }
    let diff = (a * 0.5 - b * 0.5).abs();
    diff <= (abs * 0.5).max((rel * 0.5) * a.abs().max(b.abs()))
}

/// A metric's value as written: a whole number is kept exact (3.2.3 rule 9).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    fn f(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(x) => x,
        }
    }

    /// As written: a whole number stays one.
    fn json(self) -> Value {
        match self {
            Num::Int(i) => json!(i),
            Num::Float(x) => json!(x),
        }
    }
}

/// Nonnegative binary rational. The significands here are at most 117 bits:
/// a binary64 significand multiplied by the magnitude of an i64 or another binary64.
#[derive(Clone, Copy)]
struct Magnitude {
    bits: u128,
    shift: i32,
}

impl Magnitude {
    fn of(number: Num) -> Self {
        match number {
            Num::Int(n) => Self { bits: u128::from(n.unsigned_abs()), shift: 0 },
            Num::Float(n) => {
                let bits = n.abs().to_bits();
                let exponent = ((bits >> 52) & 0x7ff) as i32;
                let fraction = bits & ((1 << 52) - 1);
                if exponent == 0 {
                    Self { bits: u128::from(fraction), shift: -1074 }
                } else {
                    Self { bits: u128::from((1 << 52) | fraction), shift: exponent - 1075 }
                }
            }
        }
    }

    fn cmp(self, other: Self) -> std::cmp::Ordering {
        if self.bits == 0 || other.bits == 0 {
            return self.bits.cmp(&other.bits);
        }
        let top = |x: Self| x.shift + 128 - x.bits.leading_zeros().cast_signed();
        top(self).cmp(&top(other)).then_with(|| {
            let shift = self.shift.min(other.shift);
            self.at(shift).cmp(&other.at(shift))
        })
    }

    fn at(self, shift: i32) -> u128 {
        if self.bits == 0 {
            0
        } else {
            self.bits << (self.shift - shift)
        }
    }
}

/// Compare a sum with a third magnitude. The only subtraction is between numbers apart by
/// at most a factor of two, so their significands can be aligned without dropping a bit.
fn sum_cmp(a: Magnitude, b: Magnitude, target: Magnitude) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (large, small) = if a.cmp(b).is_lt() { (b, a) } else { (a, b) };
    match target.cmp(large) {
        Ordering::Less => Ordering::Greater,
        Ordering::Equal => small.bits.cmp(&0),
        Ordering::Greater => {
            if target.cmp(Magnitude { shift: large.shift + 1, ..large }).is_gt() {
                return Ordering::Less;
            }
            let shift = target.shift.min(large.shift);
            small.cmp(Magnitude { bits: target.at(shift) - large.at(shift), shift })
        }
    }
}

fn within_num(a: Num, b: Num, abs: f64, rel: f64) -> bool {
    if let (Num::Float(x), Num::Float(y)) = (a, b) {
        return within(x, y, abs, rel);
    }
    let (x, y) = (Magnitude::of(a), Magnitude::of(b));
    let (large, small) = if x.cmp(y).is_lt() { (y, x) } else { (x, y) };
    let rel = Magnitude::of(Num::Float(rel));
    let relative = Magnitude { bits: rel.bits * large.bits, shift: rel.shift + large.shift };
    let absolute = Magnitude::of(Num::Float(abs));
    let bound = if absolute.cmp(relative).is_lt() { relative } else { absolute };
    // Use the sum relation in the direction that avoids rounding a mixed difference.
    if a.f().is_sign_negative() == b.f().is_sign_negative() {
        !sum_cmp(small, bound, large).is_lt()
    } else {
        !sum_cmp(x, y, bound).is_gt()
    }
}

fn outcome(a: Option<f64>, b: Option<f64>, abs: f64, rel: f64) -> Outcome {
    match (a, b) {
        (Some(x), Some(y)) if within(x, y, abs, rel) => Outcome::Agrees,
        (None, None) => Outcome::Neither,
        _ => Outcome::Differs,
    }
}

fn verdict(outcomes: &[Outcome]) -> Verdict {
    if outcomes.contains(&Outcome::Differs) {
        Verdict::Disagree
    } else if outcomes.contains(&Outcome::Agrees) {
        Verdict::Agree
    } else {
        Verdict::Insufficient
    }
}

fn file_items(m: &Node) -> Vec<FileItem> {
    object::dependencies(m).file
}

/// A field of the input whose values differ: the field, and the values of the two records.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    pub field: String,
    pub a: Value,
    pub b: Value,
}

/// Where the input of two records is not the same (16.4); empty when it is.
/// A value as the comparison reads it (16.4): a whole number written `1.0` is `1`; an empty
/// mapping or list is the same as none written.
fn normal(v: &Value) -> Value {
    match v {
        Value::Object(m) if m.is_empty() => Value::Null,
        Value::Array(a) if a.is_empty() => Value::Null,
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), normal(x))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(normal).collect()),
        _ => v.clone(),
    }
}

fn input_differences(a: &Rec, b: &Rec) -> Vec<Difference> {
    let mut out = Vec::new();
    // numbers by their exact values, as the check of a record compares them (16.4)
    let mut d = |field: String, x: Value, y: Value| {
        if !toa_core::manifest::same_json(&normal(&x), &normal(&y)) {
            out.push(Difference { field, a: x, b: y });
        }
    };
    let j = |r: &Rec, k: &str| r.evd.get(k).map(to_json).unwrap_or(Value::Null);
    for k in ["dut", "adp", "probes"] {
        d(k.into(), j(a, k), j(b, k));
    }
    let c = |r: &Rec| r.evd.get("conditions").map(to_json).unwrap_or(json!({}));
    let (ca, cb) = (c(a), c(b));
    for k in ["parameters", "options"] {
        d(
            format!("conditions.{k}"),
            ca.get(k).cloned().unwrap_or(Value::Null),
            cb.get(k).cloned().unwrap_or(Value::Null),
        );
    }
    let models = |c: &Value| toa_types::evd::model_inputs(c["models"].clone());
    d("conditions.models".into(), models(&ca), models(&cb));
    // the samples run, and how, are not the input (16.4)
    let plan = |c: &Value| {
        let mut st = c.get("statistics").cloned().unwrap_or(Value::Null);
        if let Some(o) = st.as_object_mut() {
            for k in ["first", "last", "mode"] {
                o.remove(k);
            }
        }
        st
    };
    d("conditions.statistics".into(), plan(&ca), plan(&cb));
    let (fa, fb) = (file_items(&a.manifest), file_items(&b.manifest));
    for x in &fa {
        if let Some(y) = fb.iter().find(|y| y.file == x.file) {
            d(
                format!("dependencies.file {}", x.file),
                json!({"match": x.matches, "sha256": x.sha256}),
                json!({"match": y.matches, "sha256": y.sha256}),
            );
        }
    }
    let sim = |r: &Rec, k: &str| {
        r.evd
            .get("environment")
            .and_then(|e| e.get("simulator"))
            .and_then(|x| s(x, k))
            .map(|v| json!(v))
            .unwrap_or(Value::Null)
    };
    // the simulator's name in any case: Spectre is spectre
    let lower = |v: Value| v.as_str().map(|s| json!(s.to_ascii_lowercase())).unwrap_or(v);
    d("environment.simulator.name".into(), lower(sim(a, "name")), lower(sim(b, "name")));
    d("environment.simulator.version".into(), sim(a, "version"), sim(b, "version"));
    out
}

/// What the testbench advises for the simulator, held against one record (16.4).
fn advice(r: &Rec, tbn_yaml: &Node) -> Option<String> {
    let sim = r.evd.get("environment").and_then(|e| e.get("simulator"))?;
    let name = s(sim, "name").unwrap_or("");
    let version = s(sim, "version").unwrap_or("");
    let command = s(sim, "command").unwrap_or("");
    let entries = tbn_yaml.get("simulators").and_then(Node::as_seq).unwrap_or(&[]);
    let Some(e) = entries.iter().find(|e| s(e, "name").is_some_and(|n| n.eq_ignore_ascii_case(name))) else {
        return Some(format!("{}: the simulator {name} is not among the testbench's simulators", r.name));
    };
    let mut why = Vec::new();
    if let Some(v) = s(e, "version") {
        if v != version {
            why.push(format!("the testbench gives version {v}, the record {version}"));
        }
    }
    let words = crate::run::words(command);
    for f in e.get("flags").and_then(Node::as_seq).unwrap_or(&[]).iter().filter_map(Node::as_str) {
        if !words.iter().any(|w| w == f) {
            why.push(format!("the command lacks the flag {f}"));
        }
    }
    (!why.is_empty())
        .then(|| format!("{}: the environment differs from what the testbench advises: {}", r.name, why.join("; ")))
}

fn metric_values(r: &Rec) -> BTreeMap<String, Num> {
    let mut out = BTreeMap::new();
    for (k, v) in r.evd.get("metrics").and_then(Node::as_map).unwrap_or(&[]) {
        match &v.value {
            V::Float(f) => {
                out.insert(k.text.clone(), Num::Float(*f));
            }
            V::Int(i) => {
                out.insert(k.text.clone(), Num::Int(*i));
            }
            _ => {}
        }
    }
    out
}

fn fraction(failed: u64, n: u64) -> Option<f64> {
    (n + failed > 0).then(|| failed as f64 / (n + failed) as f64)
}

/// Compare two records of the testbench whose `tbn.yaml` is given.
pub fn compare(a: &Rec, b: &Rec, tbn_yaml: &Node) -> Result<Comparison, String> {
    if s(&a.evd, "tbn") != s(&b.evd, "tbn") {
        return Err("two records are compared only when they ran the same testbench (16.4)".into());
    }
    let (ka, kb) = (s(&a.evd, "kind").unwrap_or(""), s(&b.evd, "kind").unwrap_or(""));
    if ka != kb || !(ka == "sim" || ka == "mc") {
        return Err(format!(
            "two records of the kind sim, or two of the kind mc, are compared; these are {ka} and {kb}"
        ));
    }
    let tol = tolerances(tbn_yaml);
    let mut c = Comparison { differences: input_differences(a, b), ..Default::default() };
    c.advice = [advice(a, tbn_yaml), advice(b, tbn_yaml)].into_iter().flatten().collect();
    if ka == "sim" {
        c.how = "sim".into();
        let (va, vb) = (metric_values(a), metric_values(b));
        let mut outs = Vec::new();
        for (id, abs, rel) in &tol {
            let (x, y) = (va.get(id).copied(), vb.get(id).copied());
            let o = match (x, y) {
                (Some(p), Some(q)) if within_num(p, q, *abs, *rel) => Outcome::Agrees,
                (None, None) => Outcome::Neither,
                _ => Outcome::Differs,
            };
            outs.push(o);
            c.metrics.push((id.clone(), None, x.map(Num::json), y.map(Num::json), Some(o)));
        }
        c.verdict = Some(verdict(&outs));
        return Ok(c);
    }
    let (Some(sa), Some(sb)) = (&a.samples, &b.samples) else {
        return Err("a record of the kind mc has evidence/samples.csv (16.3)".into());
    };
    if c.differences.is_empty() {
        c.how = "mc by sample".into();
        let rows = |x: &Samples| x.rows.iter().cloned().collect::<BTreeMap<i64, Vec<Option<f64>>>>();
        let (ra, rb) = (rows(sa), rows(sb));
        let col = |x: &Samples, id: &str| x.metrics.iter().position(|m| m == id);
        let mut outs = Vec::new();
        for (k, xa) in &ra {
            let Some(xb) = rb.get(k) else { continue };
            for (id, abs, rel) in &tol {
                let x = col(sa, id).and_then(|i| xa.get(i).copied().flatten());
                let y = col(sb, id).and_then(|i| xb.get(i).copied().flatten());
                let o = outcome(x, y, *abs, *rel);
                outs.push(o);
                c.metrics.push((id.clone(), Some(*k), x.map(|v| json!(v)), y.map(|v| json!(v)), Some(o)));
            }
        }
        c.verdict = Some(verdict(&outs));
        return Ok(c);
    }
    c.how = "mc by statistics".into();
    for (id, _, _) in &tol {
        let st = |x: &Samples| x.column(id).and_then(|v| stats(&v).ok());
        let (Some(x), Some(y)) = (st(sa), st(sb)) else { continue };
        c.stats.push(StatRow {
            id: id.clone(),
            n: (x.n, y.n),
            failed_fraction: (fraction(x.failed, x.n), fraction(y.failed, y.n)),
            mean: (x.mean, y.mean),
            sigma: (x.sigma, y.sigma),
        });
    }
    Ok(c)
}

impl StatRow {
    /// The second minus the first, when both are there.
    pub fn diff(p: (Option<f64>, Option<f64>)) -> Option<f64> {
        match p {
            (Some(a), Some(b)) => Some(b - a),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tolerance_keeps_integer_precision() {
        let big = Num::Int(9_007_199_254_740_993);
        assert!(!within_num(big, Num::Float(9_007_199_254_740_992.0), 0.25, 0.0));
        assert!(within_num(big, Num::Float(9_007_199_254_740_992.0), 1.0, 0.0));
        assert!(!within_num(big, Num::Int(0), 9_007_199_254_740_992.0, 0.0));
        assert!(!within_num(Num::Int(i64::MIN), Num::Int(i64::MAX), 0.0, 1.0));
        assert!(within_num(Num::Int(i64::MIN), Num::Int(i64::MAX), 0.0, 2.0));
        assert!(!within_num(big, Num::Float(-1.0e300), 0.0, 1.0));
    }

    /// With no tolerance, the exact values: neither a float that only rounds to the other, nor a
    /// tiny number that halving rounds to 0 (review 8, M27; Codex R8-5).
    #[test]
    fn no_tolerance_is_exact() {
        assert!(!within(5.0e-324, 0.0, 0.0, 0.0));
        assert!(!within_num(Num::Int(9_007_199_254_740_993), Num::Float(9_007_199_254_740_992.0), 0.0, 0.0));
        assert!(within_num(Num::Int(125), Num::Float(125.0), 0.0, 0.0));
        assert!(within(1.0, 1.0 + 1.0e-9, 1.0e-6, 0.0));
        assert!(within(f64::MAX, -f64::MAX, 0.0, 2.0), "large ones on halves");
        assert!(!within(f64::MAX, -f64::MAX, 0.0, 1.0));
        assert_eq!(Num::Int(2).json(), serde_json::json!(2), "written as written");
    }
    use toa_core::manifest::parse;

    const T: &str = "tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b";

    fn rec(name: &str, evd: &str, csv: Option<&str>) -> Rec {
        Rec {
            name: name.into(),
            manifest: parse(b"toa: 1\ntype: evd\ntitle: x\n").unwrap(),
            evd: parse(evd.as_bytes()).unwrap(),
            samples: csv.map(|c| Samples::parse(c.as_bytes()).unwrap()),
        }
    }

    fn tbn() -> Node {
        parse(
            b"simulators:\n- {name: spectre, version: '23.1', flags: ['+aps']}\nmetrics:\n- {id: offset, unit: V, better: lower, tolerance: {abs: 1.0e-3}}\n- {id: delay, unit: s, better: lower, tolerance: {rel: 1.0e-2}}\n",
        )
        .unwrap()
    }

    fn sim(m: &str, version: &str) -> String {
        format!(
            "kind: sim\ndut: ckt_a\ntbn: {T}\nconditions: {{}}\nenvironment:\n  simulator: {{name: spectre, version: '{version}', command: spectre input.scs +aps}}\nmetrics: {m}\n"
        )
    }

    #[test]
    fn inputs_as_read() {
        // 2 and 2.0 by their exact values, nothing and {}, the same
        let same = |a: Value, b: Value| toa_core::manifest::same_json(&normal(&a), &normal(&b));
        assert!(same(json!({"vdd": 2.0, "x": []}), json!({"vdd": 2, "x": {}})));
        assert!(!same(json!(2.5), json!(2)));
        assert_eq!(normal(&json!({})), Value::Null);
    }

    #[test]
    fn exact_and_large() {
        // whole numbers apart by one, beyond what binary64 tells apart: different at zero tolerance
        let (a, b) = (Num::Int(9_007_199_254_740_992), Num::Int(9_007_199_254_740_993));
        assert!(!within_num(a, b, 0.0, 0.0));
        assert!(within_num(a, a, 0.0, 0.0));
        assert!(within_num(a, b, 1.0, 0.0));
        // large finite numbers: no overflow to infinity on either side
        assert!(!within(f64::MAX, -f64::MAX, 0.0, 0.5));
        assert!(within(f64::MAX, f64::MAX * 0.75, 0.0, 0.5));
    }

    #[test]
    fn two_simulations() {
        let t = tbn();
        let a = rec("a", &sim("{offset: 1.0e-3, delay: 1.0e-9}", "23.1"), None);
        let b = rec("b", &sim("{offset: 1.5e-3, delay: 1.005e-9}", "23.1"), None);
        let c = compare(&a, &b, &t).unwrap();
        assert_eq!(c.verdict, Some(Verdict::Agree));
        assert!(c.differences.is_empty() && c.advice.is_empty());
        // one side without a metric: they disagree
        let d = rec("d", &sim("{offset: 1.0e-3}", "23.1"), None);
        assert_eq!(compare(&a, &d, &t).unwrap().verdict, Some(Verdict::Disagree));
        // neither has anything
        let e = rec("e", &sim("{}", "23.1"), None);
        assert_eq!(compare(&e, &e, &t).unwrap().verdict, Some(Verdict::Insufficient));
        // another version: still compared, and told as not what the testbench advises
        let f = rec("f", &sim("{offset: 1.0e-3, delay: 1.0e-9}", "24.1"), None);
        let x = compare(&a, &f, &t).unwrap();
        assert_eq!(x.verdict, Some(Verdict::Agree));
        assert_eq!(x.advice.len(), 1);
        assert_eq!(x.differences.len(), 1);
        assert_eq!(x.differences[0].field, "environment.simulator.version");
        assert_eq!(x.differences[0].b, json!("24.1"));
    }

    #[test]
    fn two_monte_carlo_records() {
        let t = tbn();
        let mc = |st: &str| {
            format!(
                "kind: mc\ndut: ckt_a\ntbn: {T}\nconditions:\n  statistics: {st}\nenvironment:\n  simulator: {{name: spectre, version: '23.1', command: spectre input.scs +aps}}\nmetrics: {{}}\n"
            )
        };
        let a = rec(
            "a",
            &mc("{method: mismatch, sampling: lds, points: 4, seed: 1, mode: batch}"),
            Some("sample,offset,delay\n1,0.0,1.0\n2,0.001,1.0\n3,,\n4,0.002,1.0\n"),
        );
        let b = rec(
            "b",
            &mc("{method: mismatch, sampling: lds, points: 4, seed: 1, first: 3, mode: each}"),
            Some("sample,offset,delay\n3,,\n4,0.0025,1.001\n"),
        );
        let c = compare(&a, &b, &t).unwrap();
        assert_eq!(c.how, "mc by sample");
        assert_eq!(c.verdict, Some(Verdict::Agree));
        assert_eq!(c.metrics.len(), 4, "samples 3 and 4, two metrics each");
        let other = rec(
            "c",
            &mc("{method: mismatch, sampling: lds, points: 4, seed: 2, mode: batch}"),
            Some("sample,offset,delay\n1,0.0,1.0\n2,0.004,1.0\n3,0.0,1.0\n4,0.0,1.0\n"),
        );
        let s = compare(&a, &other, &t).unwrap();
        assert_eq!(s.how, "mc by statistics");
        assert_eq!(s.verdict, None);
        let off = &s.stats[0];
        assert_eq!(off.n, (3, 4));
        assert_eq!(off.failed_fraction, (Some(0.25), Some(0.0)));
        assert!((StatRow::diff(off.mean).unwrap() - 0.0).abs() < 1e-12);
    }
}
