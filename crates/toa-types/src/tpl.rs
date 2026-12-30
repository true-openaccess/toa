//! `tpl`, the test plan (chapter 15): named configs, and tests that join them (rule 1) and expand
//! where a place holds a list of configs (rule 2).

use toa_core::manifest::{Key, Node, Span, Style, Value};
use toa_core::Problem;

use crate::tbn::{is_id, METHODS, MODES, SAMPLINGS};
use crate::v::{self, V};
use crate::{files_beyond, files_in_dependencies, in_dependencies, Lookup, Object, ADP, CKT, IFC, TBN, TPL};

/// The keys a config may write (15.2).
pub const CONFIG_KEYS: &[&str] =
    &["tbn", "dut", "adp", "probes", "models", "options", "parameters", "statistics", "requirements"];

/// `[A-Za-z0-9][A-Za-z0-9_.-]*`, a config name (15.2).
pub fn is_config(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}

/// One test of a plan: its name (the config names joined by `/`), the configs in order, and the
/// input they join into: a mapping with the keys of [`CONFIG_KEYS`].
#[derive(Debug, Clone, PartialEq)]
pub struct Test {
    pub name: String,
    pub configs: Vec<String>,
    pub input: Node,
}

impl Test {
    pub fn get(&self, key: &str) -> Option<&Node> {
        self.input.get(key)
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Node::as_str)
    }
}

fn map_node(entries: Vec<(Key, Node)>) -> Node {
    Node { value: Value::Map(entries), span: Span { start: 0, end: 0 }, style: Style::Plain }
}

fn key(text: &str) -> Key {
    Key { text: text.to_string(), span: Span { start: 0, end: 0 } }
}

/// What a value is, for the conflicts of rule 1.
fn shape(n: &Node) -> &'static str {
    match n.value {
        Value::Map(_) => "a mapping",
        Value::Seq(_) => "a list",
        Value::Null => "null",
        _ => "a single value",
    }
}

/// Join `right` into `left` by rule 1: mappings key by key, lists appended without repeats,
/// single values from the right; `null` removes a key. A key that is a mapping on one side and
/// not on the other is a conflict, named by its path.
fn join(left: &mut Vec<(Key, Node)>, right: &[(Key, Node)], at: &str, conflicts: &mut Vec<String>) {
    for (k, r) in right {
        let path = if at.is_empty() { k.text.clone() } else { format!("{at}/{}", k.text) };
        let models = at.is_empty() && k.text == "models";
        let pos = left.iter().position(|(lk, _)| lk.text == k.text);
        if matches!(r.value, Value::Null) {
            if let Some(i) = pos {
                left.remove(i);
            }
            continue;
        }
        match pos {
            None => {
                // a mapping joined in is itself joined, so that nulls inside it go
                let v = match &r.value {
                    Value::Map(m) => {
                        let mut inner = Vec::new();
                        join(&mut inner, m, &path, conflicts);
                        map_node(inner)
                    }
                    // without repeats, as a list joined onto another is (Fable r7-29)
                    Value::Seq(items) => {
                        let mut once = Vec::new();
                        append_items(&mut once, items, models);
                        Node { value: Value::Seq(once), ..r.clone() }
                    }
                    _ => r.clone(),
                };
                left.push((key(&k.text), v));
            }
            Some(i) => {
                let l = &mut left[i].1;
                match (&mut l.value, &r.value) {
                    (Value::Map(lm), Value::Map(rm)) => join(lm, rm, &path, conflicts),
                    (Value::Seq(ls), Value::Seq(rs)) => append_items(ls, rs, models),
                    (Value::Map(_), _) | (_, Value::Map(_)) | (Value::Seq(_), _) | (_, Value::Seq(_)) => {
                        conflicts.push(format!("{path} is {} on one side and {} on the other", shape(l), shape(r)))
                    }
                    _ => *l = r.clone(),
                }
            }
        }
    }
}

fn model_key(model: &Node) -> Option<(&str, Option<&str>)> {
    let file = model.get("file")?.as_str()?;
    let section = match model.get("section") {
        Some(section) => Some(section.as_str()?),
        None => None,
    };
    Some((file, section))
}

fn append_items(left: &mut Vec<Node>, right: &[Node], models: bool) {
    for item in right {
        let identity = if models { model_key(item) } else { None };
        let duplicate = left.iter().any(|entry| match identity {
            Some(identity) => model_key(entry) == Some(identity),
            // Preserve ordinary list equality, including invalid items awaiting validation.
            None => toa_core::manifest::to_json(entry) == toa_core::manifest::to_json(item),
        });
        if !duplicate {
            left.push(item.clone());
        }
    }
}

/// The places of a row: each a config name or a list of names.
fn row_places(row: &Node) -> Option<Vec<Vec<String>>> {
    let items = row.as_seq()?;
    let mut out = Vec::new();
    for it in items {
        match &it.value {
            Value::Str(s) => out.push(vec![s.clone()]),
            Value::Seq(v) => out.push(v.iter().map(|x| x.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?),
            _ => return None,
        }
    }
    Some(out)
}

/// The tests of a plan's type file, by rules 1 and 2, with the problems of its rows (15.4 items 1
/// and 2): config names not defined, a config twice in a row, more than one config of a row
/// writing `tbn`, conflicts of rule 1, test names twice.
pub fn expand(tpl: &Node) -> (Vec<Test>, Vec<Problem>) {
    let mut tests: Vec<Test> = Vec::new();
    let mut names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut problems = Vec::new();
    let configs: &[(Key, Node)] = tpl.get("configs").and_then(Node::as_map).unwrap_or(&[]);
    let find = |n: &str| configs.iter().find(|(k, _)| k.text == n).map(|(_, v)| v);
    let err = |at: String, m: String| Problem::error("E_TPL", "15.4", format!("tpl.yaml:{at}"), m);
    for (r, row) in tpl.get("tests").and_then(Node::as_seq).unwrap_or(&[]).iter().enumerate() {
        let Some(places) = row_places(row) else {
            problems.push(err(
                format!("tests/{r}"),
                "a test is a list of config names, a place a name or a list of names".into(),
            ));
            continue;
        };
        let mut bad = false;
        for name in places.iter().flatten() {
            if find(name).is_none() {
                problems.push(err(format!("tests/{r}"), format!("the config {name} is not defined")));
                bad = true;
            }
        }
        if bad {
            continue;
        }
        // the cartesian product of the places: counted first, with care for overflow, then made
        // one by one, never laid out at once (chapter 11)
        let count = places.iter().try_fold(1u64, |n, p| n.checked_mul(p.len() as u64));
        let Some(count) = count.and_then(|n| usize::try_from(n).ok()) else {
            problems.push(err(format!("tests/{r}"), "the row expands to more tests than can be counted".into()));
            continue;
        };
        if tests.try_reserve(count).is_err() {
            problems.push(err(
                format!("tests/{r}"),
                format!("the row expands to {count} tests: more than this machine holds"),
            ));
            continue;
        }
        let combo_at = |mut i: usize| -> Vec<String> {
            let mut c = vec![String::new(); places.len()];
            for (k, p) in places.iter().enumerate().rev() {
                c[k].clone_from(&p[i % p.len()]);
                i /= p.len();
            }
            c
        };
        for combo in (0..count).map(combo_at) {
            // (the names so far kept in a set: no test is compared with every earlier one)
            let name = combo.join("/");
            let mut seen: Vec<&String> = Vec::new();
            for c in &combo {
                if seen.contains(&c) {
                    problems.push(err(format!("tests/{r}"), format!("{name}: the config {c} is there twice")));
                }
                seen.push(c);
            }
            let tbns: Vec<&String> = combo.iter().filter(|c| find(c).and_then(|n| n.get("tbn")).is_some()).collect();
            if tbns.len() > 1 {
                problems.push(err(
                    format!("tests/{r}"),
                    format!(
                        "{name}: more than one config writes tbn ({})",
                        tbns.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                    ),
                ));
            }
            let mut acc: Vec<(Key, Node)> = Vec::new();
            let mut conflicts = Vec::new();
            for c in &combo {
                if let Some(m) = find(c).and_then(Node::as_map) {
                    join(&mut acc, m, "", &mut conflicts);
                }
            }
            for c in conflicts {
                problems.push(err(format!("tests/{r}"), format!("{name}: {c}")));
            }
            if !names.insert(name.clone()) {
                problems.push(err(format!("tests/{r}"), format!("the test {name} is there twice")));
            }
            tests.push(Test { name, configs: combo, input: map_node(acc) });
        }
    }
    (tests, problems)
}

/// `statistics` of a test or a record (16.3): `mode` required in a record, optional in a plan.
pub(crate) fn check_statistics(v: &mut V, n: &Node, at: &str, mode_required: bool) {
    let required: &[&str] = if mode_required {
        &["method", "sampling", "points", "seed", "mode"]
    } else {
        &["method", "sampling", "points", "seed"]
    };
    if !v.fields(n, at, &["method", "sampling", "points", "seed", "first", "last", "mode"], required) {
        return;
    }
    if let Some(x) = n.get("method") {
        v.one_of(x, &format!("{at}/method"), METHODS);
    }
    if let Some(x) = n.get("sampling") {
        v.one_of(x, &format!("{at}/sampling"), SAMPLINGS);
    }
    let points = n.get("points").and_then(|x| v.int(x, &format!("{at}/points"), 1, i64::MAX));
    if let Some(x) = n.get("seed") {
        v.int(x, &format!("{at}/seed"), 1, i64::MAX);
    }
    let p = points.unwrap_or(i64::MAX);
    let first = n.get("first").and_then(|x| v.int(x, &format!("{at}/first"), 1, p)).unwrap_or(1);
    if let Some(x) = n.get("last") {
        v.int(x, &format!("{at}/last"), first, p);
    }
    if let Some(x) = n.get("mode") {
        v.one_of(x, &format!("{at}/mode"), MODES);
    }
}

fn check_config(v: &mut V, k: &str, c: &Node) {
    let at = format!("configs/{k}");
    if !is_config(k) {
        v.err("E_FIELD", &at, "a config name is [A-Za-z0-9][A-Za-z0-9_.-]*");
    }
    if !v.fields(c, &at, CONFIG_KEYS, &[]) {
        return;
    }
    for (f, p) in [("tbn", TBN), ("dut", CKT), ("adp", ADP)] {
        if let Some(n) = c.get(f).filter(|n| !matches!(n.value, Value::Null)) {
            v.name(n, &format!("{at}/{f}"), p);
        }
    }
    for f in ["probes", "options", "parameters"] {
        let Some(n) = c.get(f).filter(|n| !matches!(n.value, Value::Null)) else { continue };
        match n.as_map() {
            Some(m) => {
                for (pk, pv) in m {
                    let pat = format!("{at}/{f}/{}", pk.text);
                    if matches!(pv.value, Value::Null) {
                        continue;
                    }
                    if f == "probes" {
                        v.string(pv, &pat);
                    } else {
                        v.scalar(pv, &pat);
                        if matches!(pv.value, Value::Float(x) if !x.is_finite()) {
                            v.err("E_FIELD", &pat, "no .inf or .nan in conditions (3.2.3)");
                        }
                    }
                }
            }
            None => v.err("E_FIELD", &format!("{at}/{f}"), format!("{f} is a mapping")),
        }
    }
    if let Some(n) = c.get("models").filter(|n| !matches!(n.value, Value::Null)) {
        if let Some(items) = v.list(n, &format!("{at}/models"), 0) {
            for (i, m) in items.iter().enumerate() {
                let mat = format!("{at}/models/{i}");
                if v.fields(m, &mat, &["file", "section"], &["file"]) {
                    if let Some(f) = m.get("file") {
                        v.shaped(f, &format!("{mat}/file"), v::file_name, "a file name of dependencies.file");
                    }
                    if let Some(s) = m.get("section") {
                        v.string(s, &format!("{mat}/section"));
                    }
                }
            }
        }
    }
    // statistics is checked on each combined test (15.4 item 6): a config may write a part of it
    if let Some(n) = c.get("statistics").filter(|n| !matches!(n.value, Value::Null)) {
        if n.as_map().is_none() {
            v.err("E_FIELD", &format!("{at}/statistics"), "statistics is a mapping");
        }
    }
    if let Some(n) = c.get("requirements").filter(|n| !matches!(n.value, Value::Null)) {
        match n.as_map() {
            Some(m) => {
                for (id, r) in m {
                    let rat = format!("{at}/requirements/{}", id.text);
                    if !is_id(&id.text) {
                        v.err("E_FIELD", &rat, "a metric id");
                    }
                    if matches!(r.value, Value::Null) {
                        continue;
                    }
                    if v.fields(r, &rat, &["min", "max"], &[]) {
                        for b in ["min", "max"] {
                            if let Some(x) = r.get(b).filter(|x| !matches!(x.value, Value::Null)) {
                                v.number(x, &format!("{rat}/{b}"));
                            }
                        }
                    }
                }
            }
            None => v.err("E_FIELD", &format!("{at}/requirements"), "requirements maps metric ids to {min, max}"),
        }
    }
}

pub(crate) fn check(o: &Object, lookup: &dyn Lookup, out: &mut Vec<Problem>) {
    files_beyond(TPL, o, &|_| false, &|_| false, "15.4", out);
    let Some(t) = o.type_file else { return };
    let mut used: Vec<(String, String)> = Vec::new();
    let mut used_files: Vec<(String, String)> = Vec::new();
    {
        let mut v = V { out: &mut *out, section: "15.2", file: "tpl.yaml".into() };
        if !v.fields(t, "", &["configs", "tests"], &["configs", "tests"]) {
            return;
        }
        match t.get("configs").and_then(Node::as_map) {
            Some(cs) => {
                for (k, c) in cs {
                    check_config(&mut v, &k.text, c);
                    for f in ["tbn", "dut", "adp"] {
                        if let Some(n) = c.get(f).and_then(Node::as_str) {
                            used.push((format!("configs/{}/{f}", k.text), n.to_string()));
                        }
                    }
                    for (i, m) in c.get("models").and_then(Node::as_seq).unwrap_or(&[]).iter().enumerate() {
                        if let Some(f) = m.get("file").and_then(Node::as_str) {
                            used_files.push((format!("configs/{}/models/{i}/file", k.text), f.to_string()));
                        }
                    }
                }
            }
            None => v.err("E_FIELD", "configs", "configs maps config names to configs"),
        }
        if t.get("tests").and_then(|n| v.list(n, "tests", 1)).is_none() {
            return;
        }
    }
    // items 1 and 2
    let (tests, problems) = expand(t);
    out.extend(problems);
    for (k, _) in t.get("configs").and_then(Node::as_map).unwrap_or(&[]) {
        if !tests.iter().any(|x| x.configs.contains(&k.text)) {
            out.push(Problem::warning(
                "W_CONFIG_UNUSED",
                "15.4",
                format!("tpl.yaml:configs/{}", k.text),
                "no test uses this config",
            ));
        }
    }
    // item 3
    let deps = o.dependencies();
    in_dependencies(TPL, &deps, &used, "15.4", out);
    files_in_dependencies(TPL, &deps, &used_files, "15.4", out);
    // items 4 and 5
    for test in &tests {
        check_test(test, lookup, out);
    }
}

/// Item 4 and 5 for one test: it has `tbn` and `dut`; when the objects can be found, the adapter
/// is there exactly when the module definitions differ, and the input fits the testbench.
pub(crate) fn check_test(test: &Test, lookup: &dyn Lookup, out: &mut Vec<Problem>) {
    let at = format!("tpl.yaml:tests ({})", test.name);
    let err = |m: String| Problem::error("E_TPL", "15.4", at.clone(), format!("{}: {m}", test.name));
    let (Some(tbn), Some(dut)) = (test.str("tbn"), test.str("dut")) else {
        out.push(err("a test has tbn and dut".into()));
        return;
    };
    let tbn_yaml = lookup.type_file(tbn);
    let ifc_of = |y: Option<Node>| y.and_then(|y| y.get("ifc").and_then(Node::as_str).map(str::to_string));
    let (ti, di) = (ifc_of(tbn_yaml.clone()), ifc_of(lookup.type_file(dut)));
    if let (Some(ti), Some(di)) = (&ti, &di) {
        match (ti == di, test.str("adp")) {
            (true, Some(_)) => {
                out.push(err("the testbench and the circuit netlist have the same module definition: no adp".into()))
            }
            (false, None) => {
                out.push(err(format!("the module definitions differ ({ti}, {di}): an adapter adp is needed")))
            }
            (false, Some(a)) => {
                if let Some(ay) = lookup.type_file(a) {
                    if !joins(&ay, ti, di) {
                        out.push(err(format!("the adapter {a} does not join {ti} and {di}")));
                    }
                }
            }
            (true, None) => {}
        }
    }
    // the statistics of the combined test, whole (16.3)
    if let Some(st) = test.get("statistics") {
        let mut found = Vec::new();
        {
            let mut v = V { out: &mut found, section: "15.4", file: "tpl.yaml".into() };
            check_statistics(&mut v, st, "statistics", false);
        }
        for p in found.into_iter().filter(Problem::is_error) {
            let mut diagnostic = err(format!("statistics: {}", p.message));
            diagnostic.code = p.code;
            out.push(diagnostic);
        }
    }
    let Some(ty) = tbn_yaml else { return };
    if test.get("statistics").is_some()
        && crate::ckt::netlist_files(&ty)
            .first()
            .is_some_and(|f| crate::netlist::lang(f) == crate::netlist::Lang::Spice)
    {
        out.push(Problem::warning("W_TPL_MC_SPICE", "D.3", &at,
            "The first testbench netlist is SPICE. TOA 0.3 Annex D.3 defines no SPICE Monte Carlo simulation form, so toa tpl assemble will stop for this test."));
    }
    check_input_against(&ty, &test.input, &mut |m| out.push(err(m)), false);
}

/// Whether an adapter's type file joins the two module definitions `a` and `b` (17.2): of the kind
/// `ifc`, with exactly these two.
pub(crate) fn joins(adp: &Node, a: &str, b: &str) -> bool {
    let pair: Vec<&str> =
        adp.get("ifc").and_then(Node::as_seq).unwrap_or(&[]).iter().filter_map(Node::as_str).collect();
    adp.get("kind").and_then(Node::as_str) == Some(IFC)
        && pair.len() == 2
        && ((pair[0] == a && pair[1] == b) || (pair[0] == b && pair[1] == a))
}

/// The input of a test or record against its testbench's `tbn.yaml` (15.4 item 5, 16.6 item 4):
/// probes exactly those of the testbench, parameters and options only declared ones, every
/// parameter with a value or default, requirements only of known metrics. `record` asks for the
/// record's rules: parameters written out, all of them.
pub(crate) fn check_input_against(ty: &Node, input: &Node, report: &mut dyn FnMut(String), record: bool) {
    let names = |n: Option<&Node>| -> Vec<String> {
        n.and_then(Node::as_map).map(|m| m.iter().map(|(k, _)| k.text.clone()).collect()).unwrap_or_default()
    };
    let probes: Vec<String> = ty
        .get("probes")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| p.get("name").and_then(Node::as_str).map(str::to_string))
        .collect();
    let mut given = names(input.get("probes"));
    let (mut want, mut g2) = (probes.clone(), given.clone());
    want.sort();
    g2.sort();
    if want != g2 {
        report(format!("probes are written for exactly the testbench's probes ({})", probes.join(", ")));
    }
    given.clear();
    let params = ty.get("parameters").and_then(Node::as_map).unwrap_or(&[]);
    let values = names(input.get("parameters"));
    for p in &values {
        if !params.iter().any(|(k, _)| &k.text == p) {
            report(format!("{p} is not a parameter of the testbench"));
        }
    }
    for (k, p) in params {
        let has = values.contains(&k.text);
        if !has && (record || p.get("default").is_none()) {
            report(format!(
                "the parameter {} has no value{}",
                k.text,
                if record { " written" } else { " and no default" }
            ));
        }
    }
    let options = names(ty.get("options"));
    let given_options = names(input.get("options"));
    for o in &given_options {
        if !options.contains(o) {
            report(format!("{o} is not an option the testbench declares"));
        }
    }
    // a record writes every option that has a default, as it writes every parameter (16.2)
    if record {
        for (k, o) in ty.get("options").and_then(Node::as_map).unwrap_or(&[]) {
            if o.get("default").is_some() && !given_options.contains(&k.text) {
                report(format!("the option {} has a default, and is written with the value used", k.text));
            }
        }
    }
    let metrics: Vec<String> = ty
        .get("metrics")
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|m| m.get("id").and_then(Node::as_str).map(str::to_string))
        .collect();
    for r in names(input.get("requirements")) {
        if !metrics.contains(&r) {
            report(format!("{r} is not a metric of the testbench"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use toa_core::manifest::parse;

    const T: &str = "tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b";
    const D: &str = "ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a";

    fn plan() -> String {
        format!(
            "configs:\n  offset:\n    tbn: {T}\n    dut: {D}\n    probes: {{latch_p: latch.LP}}\n    parameters: {{vdd: 9.0e-1, vin: 1.0e-4}}\n    requirements: {{offset: {{min: 0.0, max: 2.0e-3}}}}\n\
             \x20 tt: {{models: [{{file: m.lib, section: tt}}]}}\n  ss: {{models: [{{file: m.lib, section: ss}}]}}\n  hot: {{options: {{temp: 125}}}}\n\
             \x20 lo: {{parameters: {{vdd: 8.1e-1}}}}\n  loose: {{requirements: {{offset: {{max: 3.0e-3}}}}}}\n  nomin: {{requirements: {{offset: {{min: null}}}}}}\n\
             \x20 post: {{models: [{{file: post.scs}}]}}\n  clear: {{models: null}}\n\
             tests:\n- [offset, [tt, ss], hot]\n- [offset, tt, lo, loose, nomin, post]\n- [offset, tt, clear, ss]\n"
        )
    }

    #[test]
    fn join_and_expand() {
        let t = parse(plan().as_bytes()).unwrap();
        let (tests, problems) = expand(&t);
        assert!(problems.is_empty(), "{problems:?}");
        let names: Vec<&str> = tests.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["offset/tt/hot", "offset/ss/hot", "offset/tt/lo/loose/nomin/post", "offset/tt/clear/ss"]);
        let j = |t: &Test| toa_core::manifest::to_json(&t.input);
        let x = j(&tests[2]);
        assert_eq!(x["parameters"], serde_json::json!({"vdd": 0.81, "vin": 1.0e-4}));
        assert_eq!(x["requirements"], serde_json::json!({"offset": {"max": 3.0e-3}}));
        assert_eq!(x["models"], serde_json::json!([{"file": "m.lib", "section": "tt"}, {"file": "post.scs"}]));
        assert_eq!(j(&tests[3])["models"], serde_json::json!([{"file": "m.lib", "section": "ss"}]));
        assert_eq!(j(&tests[0])["options"], serde_json::json!({"temp": 125}));
    }

    #[test]
    fn problems_of_rows() {
        let bad = format!(
            "configs:\n  a: {{tbn: {T}, parameters: {{x: 1}}}}\n  b: {{tbn: {T}}}\n  c: {{parameters: 3}}\ntests:\n- [a, a]\n- [a, b]\n- [a, c]\n- [a, z]\n- [a, a]\n"
        );
        let (_, p) = expand(&parse(bad.as_bytes()).unwrap());
        let m: Vec<String> = p.iter().map(|x| x.message.clone()).collect();
        for want in [
            "a/a: the config a is there twice",
            "a/b: more than one config writes tbn",
            "a/c: parameters is a mapping on one side and a single value",
            "the config z is not defined",
            "the test a/a is there twice",
        ] {
            assert!(m.iter().any(|x| x.contains(want)), "{want}: {m:?}");
        }
    }
}
