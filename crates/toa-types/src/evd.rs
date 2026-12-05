//! `evd`, the evidence record (chapter 16): `evd.yaml` with its kind and, for `sim` and `mc`, the
//! whole input of one run, the environment and the metrics.

use std::fmt::Write as _;
use toa_core::manifest::{Node, Value};
use toa_core::{name, Problem};

use crate::mc::{stats, SAMPLES};
use crate::tbn::is_id;
use crate::tpl::{check_input_against, check_statistics, expand};
use crate::v::{self, V};
use crate::{files_beyond, files_in_dependencies, in_dependencies, Lookup, Object, ADP, CKT, EVD, MC, SIM, TBN, TPL};

/// The formats of the files of `evidence` (16.2).
pub const FORMATS: &[&str] = &["spectrum", "curve", "waveform", "table", "json"];

/// The first word of a command that is an absolute path of a machine: `/…`, `~/…`, a drive
/// (`C:\…`, `C:/…`) or a share (`\\host\…`), alone or as the value of an option (`-o=/x`).
fn local_path_in(command: &str) -> Option<String> {
    for w in command.split_whitespace() {
        let v = w.rsplit_once('=').map_or(w, |(_, v)| v).trim_matches(['"', '\'']);
        let b = v.as_bytes();
        let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\');
        if v.starts_with('/') || v.starts_with("~/") || v.starts_with("\\\\") || drive {
            return Some(w.to_string());
        }
    }
    None
}

/// `[a-z][a-z0-9_-]*`, a kind (16.2).
fn is_kind(s: &str) -> bool {
    v::word(s, v::lower, v::lower_digit_us_dash, 0, usize::MAX)
}

pub(crate) fn check(o: &Object, lookup: &dyn Lookup, out: &mut Vec<Problem>) {
    let kind = o.type_file.and_then(|t| t.get("kind")).and_then(Node::as_str).unwrap_or("").to_string();
    let known = kind == SIM || kind == MC;
    // item 1: only the files of 16.5; a kind this tool does not know may have files of its own,
    // so its files are not judged (16.2)
    if known || o.type_file.is_none() {
        files_beyond(EVD, o, &|p| p.starts_with("evidence/"), &|_| false, "16.6", out);
    }
    let Some(t) = o.type_file else { return };
    let mut used: Vec<(String, String)> = Vec::new();
    let mut used_files: Vec<(String, String)> = Vec::new();
    {
        let mut v = V { out: &mut *out, section: "16.2", file: "evd.yaml".into() };
        if !known {
            // a kind this tool does not know: only the common rules and kind (16.2)
            match t.get("kind") {
                Some(k) => {
                    v.shaped(k, "kind", is_kind, "a kind: [a-z][a-z0-9_-]*");
                }
                None => v.err("E_FIELD_MISSING", "kind", "kind is required"),
            }
            return;
        }
        let all = ["kind", "dut", "tbn", "adp", "test", "conditions", "probes", "environment", "metrics", "evidence"];
        if !v.fields(t, "", &all, &["kind", "dut", "tbn", "conditions", "environment", "metrics"]) {
            return;
        }
        for (f, p) in [("dut", CKT), ("tbn", TBN), ("adp", ADP)] {
            if let Some(n) = t.get(f).and_then(|n| v.name(n, f, p)) {
                used.push((f.into(), n));
            }
        }
        if let Some(n) = t.get("test") {
            v.string(n, "test");
        }
        if let Some(c) = t.get("conditions") {
            let mut keys = vec!["parameters", "options", "models"];
            if kind == MC {
                keys.push("statistics");
            }
            let required: &[&str] = if kind == MC { &["statistics"] } else { &[] };
            if v.fields(c, "conditions", &keys, required) {
                for f in ["parameters", "options"] {
                    let Some(n) = c.get(f) else { continue };
                    match n.as_map() {
                        Some(m) => {
                            for (k, x) in m {
                                let at = format!("conditions/{f}/{}", k.text);
                                v.scalar(x, &at);
                                if matches!(x.value, Value::Float(f) if !f.is_finite()) {
                                    v.err("E_FIELD", &at, "no .inf or .nan in conditions: they go into JSON (3.2.3)");
                                }
                            }
                        }
                        None => v.err("E_FIELD", &format!("conditions/{f}"), format!("{f} is a mapping")),
                    }
                }
                if let Some(items) = c.get("models").and_then(|n| v.list(n, "conditions/models", 0)) {
                    for (i, m) in items.iter().enumerate() {
                        let at = format!("conditions/models/{i}");
                        if v.fields(m, &at, &["file", "section"], &["file"]) {
                            if let Some(f) = m
                                .get("file")
                                .and_then(|f| v.shaped(f, &format!("{at}/file"), v::file_name, "a file name"))
                            {
                                used_files.push((format!("{at}/file"), f));
                            }
                            if let Some(s) = m.get("section") {
                                v.string(s, &format!("{at}/section"));
                            }
                        }
                    }
                }
                if let Some(s) = c.get("statistics") {
                    check_statistics(&mut v, s, "conditions/statistics", true);
                }
            }
        }
        if let Some(p) = t.get("probes") {
            match p.as_map() {
                Some(m) => {
                    for (k, x) in m {
                        v.string(x, &format!("probes/{}", k.text));
                    }
                }
                None => v.err("E_FIELD", "probes", "probes maps probe names to nets"),
            }
        }
        if let Some(e) = t.get("environment") {
            if v.fields(e, "environment", &["simulator", "pdk", "analysis", "system", "note"], &["simulator"]) {
                if let Some(s) = e.get("simulator") {
                    if v.fields(
                        s,
                        "environment/simulator",
                        &["name", "version", "command"],
                        &["name", "version", "command"],
                    ) {
                        for f in ["name", "version", "command"] {
                            if let Some(x) = s.get(f) {
                                v.string(x, &format!("environment/simulator/{f}"));
                            }
                        }
                        // the command with its paths relative to the run directory (16.2): no
                        // path of the machine it ran on
                        if let Some(c) = s.get("command").and_then(Node::as_str) {
                            if let Some(w) = local_path_in(c) {
                                v.err(
                                    "E_EVD_COMMAND",
                                    "environment/simulator/command",
                                    format!("{w} is a path of the machine it ran on: the paths of the command are relative to the run directory"),
                                );
                            }
                        }
                    }
                }
                for (f, keys) in [
                    ("pdk", &["process", "release"][..]),
                    ("analysis", &["python", "packages"][..]),
                    ("system", &["os", "cpu", "threads"][..]),
                ] {
                    if let Some(x) = e.get(f) {
                        v.fields(x, &format!("environment/{f}"), keys, &[]);
                    }
                }
                if let Some(x) = e.get("note") {
                    v.string(x, "environment/note");
                }
            }
        }
        if let Some(m) = t.get("metrics") {
            match m.as_map() {
                Some(entries) => {
                    for (id, x) in entries {
                        let at = format!("metrics/{}", id.text);
                        if !is_id(&id.text) {
                            v.err("E_FIELD", &at, "a metric id");
                        }
                        if kind == SIM {
                            if v.number(x, &at).is_some_and(|f| !f.is_finite()) {
                                v.err("E_FIELD", &at, "no .inf or .nan in metrics: they go into JSON (3.2.3)");
                            }
                        } else if v.fields(x, &at, &["n", "failed", "mean", "sigma", "min", "max"], &["n", "failed"]) {
                            for f in ["mean", "sigma", "min", "max"] {
                                if let Some(y) = x.get(f) {
                                    v.number(y, &format!("{at}/{f}"));
                                }
                            }
                        }
                    }
                }
                None => v.err("E_FIELD", "metrics", "metrics maps metric ids to values"),
            }
        }
        if let Some(items) = t.get("evidence").and_then(|n| v.list(n, "evidence", 0)) {
            for (i, e) in items.iter().enumerate() {
                let at = format!("evidence/{i}");
                if v.fields(e, &at, &["path", "format", "label"], &["path", "format"]) {
                    // item 3: a file of the object under evidence/
                    if let Some(p) = e.get("path").and_then(|p| v.string(p, &format!("{at}/path"))) {
                        if !p.starts_with("evidence/") || !o.has(p) {
                            v.err(
                                "E_EVIDENCE",
                                &format!("{at}/path"),
                                format!("{p} is not a file of the object under evidence/"),
                            );
                        }
                    }
                    if let Some(f) = e.get("format") {
                        v.one_of(f, &format!("{at}/format"), FORMATS);
                    }
                    if let Some(l) = e.get("label") {
                        v.string(l, &format!("{at}/label"));
                    }
                }
            }
        }
    }
    // item 2: with the dependencies
    let deps = o.dependencies();
    in_dependencies(EVD, &deps, &used, "16.6", out);
    files_in_dependencies(EVD, &deps, &used_files, "16.6", out);
    // item 6: the record names objects only, never drafts (16.2)
    let refs = o.references();
    let mut drafts: Vec<String> = used.iter().map(|(_, n)| n.clone()).filter(|n| name::is_draft_name(n)).collect();
    drafts.extend(deps.objects().into_iter().chain(refs.objects()).filter(|n| name::is_draft_name(n)));
    drafts.dedup();
    if !drafts.is_empty() {
        out.push(Problem::error(
            "E_EVD_DRAFT",
            "16.6",
            "evd.yaml",
            format!(
                "an evidence record names objects only, never drafts ({}): it records what ran (16.2, 7.1)",
                drafts.join(", ")
            ),
        ));
    }
    // item 4: against the testbench, when it can be found
    let tbn_yaml = t.get("tbn").and_then(Node::as_str).and_then(|n| lookup.type_file(n));
    if let Some(ty) = &tbn_yaml {
        let mut input_problems = Vec::new();
        let mut input: Vec<(toa_core::manifest::Key, Node)> = Vec::new();
        if let Some(p) = t.get("probes") {
            input.push((toa_core::manifest::Key { text: "probes".into(), span: p.span }, p.clone()));
        }
        if let Some(c) = t.get("conditions").and_then(Node::as_map) {
            for (k, x) in c {
                if k.text == "parameters" || k.text == "options" {
                    input.push((k.clone(), x.clone()));
                }
            }
        }
        let node = Node { value: Value::Map(input), span: t.span, style: t.style };
        check_input_against(ty, &node, &mut |m| input_problems.push(m), true);
        let ids: Vec<String> = ty
            .get("metrics")
            .and_then(Node::as_seq)
            .unwrap_or(&[])
            .iter()
            .filter_map(|m| m.get("id").and_then(Node::as_str).map(str::to_string))
            .collect();
        for (k, _) in t.get("metrics").and_then(Node::as_map).unwrap_or(&[]) {
            if !ids.contains(&k.text) {
                input_problems.push(format!("{} is not a metric of the testbench", k.text));
            }
        }
        for m in input_problems {
            out.push(Problem::error("E_EVD_INPUT", "16.6", "evd.yaml", m));
        }
        // the adapter: there exactly when the module definitions differ
        let dut_ifc = t
            .get("dut")
            .and_then(Node::as_str)
            .and_then(|d| lookup.type_file(d))
            .and_then(|y| y.get("ifc").and_then(Node::as_str).map(str::to_string));
        let tbn_ifc = ty.get("ifc").and_then(Node::as_str).map(str::to_string);
        if let (Some(a), Some(b)) = (&dut_ifc, &tbn_ifc) {
            let adp = t.get("adp").and_then(Node::as_str);
            if (a == b) != adp.is_none() {
                out.push(Problem::error(
                    "E_EVD_INPUT",
                    "16.6",
                    "evd.yaml:adp",
                    if a == b {
                        "the module definitions are the same: no adp"
                    } else {
                        "the module definitions differ: adp is needed"
                    },
                ));
            } else if let Some(ay) = adp.and_then(|x| lookup.type_file(x)) {
                // the adapter joins these two module definitions, as for a test of a plan (15.4)
                if !crate::tpl::joins(&ay, a, b) {
                    out.push(Problem::error(
                        "E_EVD_INPUT",
                        "16.6",
                        "evd.yaml:adp",
                        format!("the adapter does not join the module definitions {a} and {b}"),
                    ));
                }
            }
        }
        // the mc metrics are written for every metric of the testbench (16.3)
        if kind == MC {
            for id in &ids {
                if t.get("metrics").and_then(|m| m.get(id)).is_none() {
                    out.push(Problem::error(
                        "E_MC_METRIC",
                        "16.3",
                        format!("evd.yaml:metrics/{id}"),
                        format!("{id} is written, though no sample gave it"),
                    ));
                }
            }
        }
    }
    // item 5: test and the plan
    if let Some(test) = t.get("test").and_then(Node::as_str) {
        let plans: Vec<String> = refs.objects().into_iter().filter(|n| name::prefix_of(n) == Some(TPL)).collect();
        if plans.len() != 1 {
            out.push(Problem::error(
                "E_EVD_TEST",
                "16.6",
                "evd.yaml:test",
                "with test, references.toa lists exactly one test plan",
            ));
        } else if let Some(py) = lookup.type_file(&plans[0]) {
            let (tests, _) = expand(&py);
            match tests.iter().find(|x| x.name == test) {
                None => out.push(Problem::error(
                    "E_EVD_TEST",
                    "16.6",
                    "evd.yaml:test",
                    format!("the test plan has no test {test}"),
                )),
                Some(x) => {
                    let plan_files = lookup.manifest(&plans[0]).map(|m| toa_core::object::dependencies(&m).file);
                    for why in input_differences(x, tbn_yaml.as_ref(), t, &deps.file, plan_files.as_deref()) {
                        out.push(Problem::error(
                            "E_EVD_TEST",
                            "16.6",
                            "evd.yaml:test",
                            format!("the record and the test {test} of the plan differ: {why}"),
                        ));
                    }
                }
            }
        } else {
            out.push(Problem::warning(
                "W_EVD_TEST",
                "16.6",
                "evd.yaml:test",
                format!("the test plan {} is not found: whether the record has its inputs is not checked", plans[0]),
            ));
        }
    }
    // items 7 to 9: the statistics and samples.csv
    if kind == MC {
        check_mc(o, t, tbn_yaml.as_ref(), out);
    }
}

/// Keep the fields that determine a model input in 16.4 and 16.6, in list order.
pub fn model_inputs(mut models: serde_json::Value) -> serde_json::Value {
    if let Some(items) = models.as_array_mut() {
        for item in items {
            if let Some(fields) = item.as_object_mut() {
                fields.retain(|key, _| matches!(key.as_str(), "file" | "section"));
            }
        }
    }
    models
}

/// Item 5: how the inputs of a record differ from those of the test of its plan, as 16.4 compares
/// them, the simulators aside: `tbn`, `dut`, `adp`, `probes`; `conditions` (`models` item by item
/// in order, `statistics` but `first`, `last` and `mode`), the testbench's defaults where the test
/// gives none (14.2); and the files both list by the same name, written the same way.
fn input_differences(
    test: &crate::Test,
    tbn_yaml: Option<&Node>,
    record: &Node,
    record_files: &[toa_core::object::FileItem],
    plan_files: Option<&[toa_core::object::FileItem]>,
) -> Vec<String> {
    use serde_json::Value as J;
    use toa_core::manifest::same_json;
    let json = |n: Option<&Node>| n.map(toa_core::manifest::to_json).unwrap_or(J::Null);
    let mut out = Vec::new();
    for f in ["tbn", "dut", "adp", "probes"] {
        let (a, b) = (json(test.get(f)), json(record.get(f)));
        let empty = |x: &J| x.is_null() || x.as_object().is_some_and(|m| m.is_empty());
        if !same_json(&a, &b) && !(empty(&a) && empty(&b)) {
            out.push(format!("{f}: {a} and {b}"));
        }
    }
    let cond = record.get("conditions");
    // parameters and options: the test's, the testbench's defaults where it gives none
    for f in ["parameters", "options"] {
        let mut want = serde_json::Map::new();
        if let Some(m) = tbn_yaml.and_then(|y| y.get(f)).and_then(Node::as_map) {
            for (k, d) in m {
                if let Some(x) = d.get("default") {
                    want.insert(k.text.clone(), toa_core::manifest::to_json(x));
                }
            }
        }
        if let J::Object(m) = json(test.get(f)) {
            want.extend(m);
        }
        let got = match json(cond.and_then(|c| c.get(f))) {
            J::Object(m) => m,
            _ => serde_json::Map::new(),
        };
        // without the testbench, its defaults are not known: what the test writes is compared,
        // and the record may write more (the defaults it ran with)
        let differs = if tbn_yaml.is_some() {
            !same_json(&J::Object(got.clone()), &J::Object(want.clone()))
        } else {
            want.iter().any(|(k, v)| !got.get(k).is_some_and(|g| same_json(g, v)))
        };
        if differs {
            out.push(format!("conditions.{f}: {} and {}", J::Object(want), J::Object(got)));
        }
    }
    let (a, b) = (model_inputs(json(test.get("models"))), model_inputs(json(cond.and_then(|c| c.get("models")))));
    let none = |x: &J| x.is_null() || x.as_array().is_some_and(|v| v.is_empty());
    if !same_json(&a, &b) && !(none(&a) && none(&b)) {
        out.push(format!("conditions.models: {a} and {b}"));
    }
    let strip = |x: J| match x {
        J::Object(mut m) => {
            for k in ["first", "last", "mode"] {
                m.remove(k);
            }
            J::Object(m)
        }
        other => other,
    };
    let (a, b) = (strip(json(test.get("statistics"))), strip(json(cond.and_then(|c| c.get("statistics")))));
    if !same_json(&a, &b) {
        out.push(format!("conditions.statistics: {a} and {b}"));
    }
    // a file item by its file, match and sha256 (16.4): `note` is for people, no tool reads it
    if let Some(plan_files) = plan_files {
        for f in record_files {
            if let Some(p) = plan_files.iter().find(|p| p.file == f.file) {
                if (&p.matches, &p.sha256) != (&f.matches, &f.sha256) {
                    out.push(format!("dependencies.file {} is written otherwise", f.file));
                }
            }
        }
    }
    out
}

fn check_mc(o: &Object, t: &Node, tbn_yaml: Option<&Node>, out: &mut Vec<Problem>) {
    let st = t.get("conditions").and_then(|c| c.get("statistics"));
    let int =
        |k: &str| st.and_then(|s| s.get(k)).and_then(|n| if let Value::Int(i) = n.value { Some(i) } else { None });
    let points = int("points").unwrap_or(1);
    let first = int("first").unwrap_or(1);
    let last = int("last").unwrap_or(points);
    let count = u64::try_from(last - first + 1).unwrap_or(0);
    let err = |code, at: String, m: String| Problem::error(code, "16.6", at, m);
    for (id, m) in t.get("metrics").and_then(Node::as_map).unwrap_or(&[]) {
        let at = format!("evd.yaml:metrics/{}", id.text);
        let get = |k: &str| m.get(k).and_then(|n| if let Value::Int(i) = n.value { Some(i) } else { None });
        let (n, failed) = (get("n").unwrap_or(-1), get("failed").unwrap_or(-1));
        if n < 0 || failed < 0 || n.checked_add(failed).and_then(|v| u64::try_from(v).ok()) != Some(count) {
            out.push(err("E_MC_METRIC", at.clone(), format!("n + failed is the number of samples, {count}")));
            continue;
        }
        let has = |k: &str| m.get(k).is_some();
        // all three when n is 1 or more, none of them when it is 0; sigma when n is 2 or more
        let three = [has("mean"), has("min"), has("max")];
        let three_ok = if n >= 1 { three.iter().all(|x| *x) } else { !three.iter().any(|x| *x) };
        if !three_ok || (n >= 2) != has("sigma") {
            out.push(err(
                "E_MC_METRIC",
                at,
                "mean, min and max are written when n is 1 or more, sigma when n is 2 or more".into(),
            ));
        }
    }
    let listed = t.get("evidence").and_then(Node::as_seq).unwrap_or(&[]).iter().any(|e| {
        e.get("path").and_then(Node::as_str) == Some(SAMPLES) && e.get("format").and_then(Node::as_str) == Some("table")
    });
    let Some(bytes) = o.bytes(SAMPLES) else {
        out.push(err("E_MC_SAMPLES", SAMPLES.into(), "a record of the kind mc has evidence/samples.csv".into()));
        return;
    };
    if !listed {
        out.push(err(
            "E_MC_SAMPLES",
            "evd.yaml:evidence".into(),
            format!("{SAMPLES} is listed in evidence with the format table"),
        ));
    }
    let ids: Option<Vec<String>> = tbn_yaml.map(|ty| {
        ty.get("metrics")
            .and_then(Node::as_seq)
            .unwrap_or(&[])
            .iter()
            .filter_map(|m| m.get("id").and_then(Node::as_str).map(str::to_string))
            .collect()
    });
    let s = match crate::mc::check_samples(bytes, ids.as_deref(), first, last) {
        Ok(s) => s,
        Err(m) => {
            out.push(err("E_MC_SAMPLES", SAMPLES.into(), m));
            return;
        }
    };
    // without the testbench at hand, the record's metrics and the columns are the same ones
    if ids.is_none() {
        let mut keys: Vec<String> =
            t.get("metrics").and_then(Node::as_map).unwrap_or(&[]).iter().map(|(k, _)| k.text.clone()).collect();
        let mut cols = s.metrics.clone();
        keys.sort();
        cols.sort();
        if keys != cols {
            out.push(err("E_MC_SAMPLES", SAMPLES.into(), "its columns are the metrics the record writes".into()));
        }
    }
    // the statistics recomputed from samples.csv as 16.3 says, compared number for number; where
    // one differs or is not written yet, all of them are said as they are to be written (rule 9
    // of 3.2.3), so that they can be copied: in the message, and in `statistics` for --json
    for id in &s.metrics {
        let Some(col) = s.column(id) else { continue };
        // samples whose statistics overflow were refused by check_samples already (16.3)
        let Ok(st) = stats(&col) else { continue };
        let m = t.get("metrics").and_then(|m| m.get(id));
        let written = |k: &str| m.and_then(|m| m.get(k)).map(|n| &n.value);
        let wants: [(&str, Expected); 6] = [
            ("n", Expected::Count(st.n)),
            ("failed", Expected::Count(st.failed)),
            ("mean", Expected::Number(st.mean)),
            ("sigma", Expected::Number(st.sigma)),
            ("min", Expected::Number(st.min)),
            ("max", Expected::Number(st.max)),
        ];
        let differ: Vec<&str> = wants.iter().filter(|(k, w)| !w.is(written(k))).map(|(k, _)| *k).collect();
        if differ.is_empty() {
            continue;
        }
        let to_write: Vec<(String, String)> =
            wants.iter().filter_map(|(k, w)| w.text().map(|t| (k.to_string(), t))).collect();
        // one line of the subset, to be copied into evd.yaml as it is: a key quoted where 3.2.3
        // needs it (`'n'`, rule 10), as chapter 16 writes `{'n': 199, failed: 1, …}`
        let key = |k: &str| match toa_core::manifest::plain_value(k) {
            Ok(Value::Str(v)) if v == k => k.to_string(),
            _ => format!("'{k}'"),
        };
        let line = format!(
            "{}: {{{}}}",
            key(id),
            to_write.iter().map(|(k, v)| format!("{}: {v}", key(k))).collect::<Vec<_>>().join(", ")
        );
        let mut p = err(
            "E_MC_SAMPLES",
            format!("evd.yaml:metrics/{id}"),
            format!(
                "{} not as samples.csv gives by 16.3; write under metrics:  {line}",
                if differ.len() == 1 { format!("{} is", differ[0]) } else { format!("{} are", differ.join(", ")) }
            ),
        );
        p.more.statistics = Some(to_write);
        out.push(p);
    }
}

/// One value `toa-evd check --fix` changed: the metric, the statistic, what was written and what
/// is written now (`None`: not written).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fixed {
    pub metric: String,
    pub field: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// `toa-evd check --fix` (B55): the statistics of each metric computed from `samples.csv` as 16.3
/// says and written into the text of `evd.yaml`, the six values only: every other field, comment
/// and order as it is; the numbers as rule 9 of 3.2.3 writes them, keys quoted where rule 10 needs
/// it. A metric not written yet, or written as a placeholder, gets a flow mapping; one written as
/// a mapping gets its values replaced, the ones missing added in its own style and the ones not to
/// be written for its `n` taken out. `ids` are the metrics of the testbench, when it is here.
/// Samples that do not keep 16.3, or statistics that overflow, give `Err` and nothing is changed.
pub fn fix_statistics(text: &[u8], samples: &[u8], ids: Option<&[String]>) -> Result<(Vec<u8>, Vec<Fixed>), String> {
    let t =
        toa_core::manifest::parse_as(text, "evd.yaml").map_err(|ps| format!("evd.yaml cannot be read: {}", ps[0]))?;
    if t.get("kind").and_then(Node::as_str) != Some(MC) {
        return Err("only a record of the kind mc has statistics to compute (16.3)".into());
    }
    let st = t
        .get("conditions")
        .and_then(|c| c.get("statistics"))
        .filter(|n| n.as_map().is_some())
        .ok_or("evd.yaml must have a conditions/statistics mapping")?;
    let integer = |k: &str, default: Option<i64>| match (st.get(k).map(|n| &n.value), default) {
        (Some(Value::Int(i)), _) if *i > 0 => Ok(*i),
        (None, Some(d)) => Ok(d),
        _ => Err(format!("conditions/statistics/{k} must be a positive integer")),
    };
    let points = integer("points", None)?;
    let (first, last) = (integer("first", Some(1))?, integer("last", Some(points))?);
    if first > last || last > points {
        return Err("conditions/statistics must keep first <= last <= points".into());
    }
    let samples = crate::mc::check_samples(samples, ids, first, last).map_err(|m| format!("{SAMPLES}: {m}"))?;
    let Some(metrics) = t.get("metrics") else {
        return Err("evd.yaml has no metrics to write them into".into());
    };
    let Value::Map(entries) = &metrics.value else {
        return Err("metrics is not a mapping: write each metric's id under it first".into());
    };
    let src = std::str::from_utf8(text).map_err(|_| "evd.yaml is not UTF-8".to_string())?;
    let flow_of = |n: &Node| src[n.span.start..].starts_with('{');
    let before = |i: usize| src[..i].rfind('\n').map_or(0, |j| j + 1);
    let after = |i: usize| src[i..].find('\n').map_or(src.len(), |j| i + j + 1);
    let replace = |n: &Node, value: String| {
        let at = n.span.start;
        let spacing = if at == n.span.end && src[..at].ends_with(':') { " " } else { "" };
        (at, n.span.end, format!("{spacing}{value}"))
    };
    let key = |k: &str| match toa_core::manifest::plain_value(k) {
        Ok(Value::Str(v)) if v == k => k.to_string(),
        _ => format!("'{k}'"),
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut insertions = std::collections::BTreeMap::<usize, String>::new();
    let mut missing = Vec::new();
    let mut fixed = Vec::new();
    for id in &samples.metrics {
        let Some(col) = samples.column(id) else { continue };
        let st = stats(&col).map_err(|m| format!("{SAMPLES}, {id}: {m}"))?;
        let wants: [(&str, Expected); 6] = [
            ("n", Expected::Count(st.n)),
            ("failed", Expected::Count(st.failed)),
            ("mean", Expected::Number(st.mean)),
            ("sigma", Expected::Number(st.sigma)),
            ("min", Expected::Number(st.min)),
            ("max", Expected::Number(st.max)),
        ];
        let flow_all = || {
            let fields: Vec<String> =
                wants.iter().filter_map(|(k, w)| w.text().map(|t| format!("{}: {t}", key(k)))).collect();
            format!("{{{}}}", fields.join(", "))
        };
        let entry = entries.iter().find(|(k, _)| k.text == *id);
        let written = |k: &str| entry.and_then(|(_, n)| n.get(k));
        let shown = |n: &Node| src[n.span.start..n.span.end].to_string();
        // what changes, field by field, for the list said
        let mut changed = false;
        for (k, w) in &wants {
            let old = written(k);
            if w.is(old.map(|n| &n.value)) {
                continue;
            }
            changed = true;
            fixed.push(Fixed { metric: id.clone(), field: k.to_string(), from: old.map(shown), to: w.text() });
        }
        if !changed {
            continue;
        }
        let Some((_, n)) = entry else {
            missing.push(format!("{}: {}", key(id), flow_all()));
            continue;
        };
        let Some(fields) = n.as_map() else {
            if node_end(src, n) != n.span.end || matches!(n.style, toa_core::manifest::Style::Literal) {
                return Err(format!("metrics/{id}: write the placeholder on one line"));
            }
            edits.push(replace(n, flow_all()));
            continue;
        };

        let mut added = Vec::new();
        let mut removed = vec![false; fields.len()];
        for (w, e) in &wants {
            let here = fields.iter().enumerate().find(|(_, (k, _))| k.text == *w);
            if e.is(here.map(|(_, (_, v))| &v.value)) {
                continue;
            }
            match (here, e.text()) {
                (Some((_, (_, v))), Some(t)) => {
                    if node_end(src, v) != v.span.end || matches!(v.style, toa_core::manifest::Style::Literal) {
                        return Err(format!("metrics/{id}/{w}: write the statistic on one line"));
                    }
                    edits.push(replace(v, t));
                }
                (Some((i, _)), None) => removed[i] = true,
                (None, Some(t)) => added.push(format!("{}: {t}", key(w))),
                (None, None) => {}
            }
        }
        if flow_of(n) {
            // Delete only the removed members and one adjacent delimiter for each run.
            let mut i = 0;
            while i < fields.len() {
                if !removed[i] {
                    i += 1;
                    continue;
                }
                let first = i;
                while i < fields.len() && removed[i] {
                    i += 1;
                }
                let start = if i == fields.len() && first > 0 {
                    fields[first - 1].1.span.end
                } else {
                    fields[first].0.span.start
                };
                let end = fields.get(i).map_or(fields[i - 1].1.span.end, |(k, _)| k.span.start);
                edits.push((start, end, String::new()));
            }
            if !added.is_empty() {
                let sep = if removed.iter().all(|r| *r) { "" } else { ", " };
                let insertion = insertions.entry(n.span.end - 1).or_default();
                insertion.push_str(sep);
                insertion.push_str(&added.join(", "));
            }
        } else {
            let (k0, _) = &fields[0];
            let indent = &src[before(k0.span.start)..k0.span.start];
            for ((k, v), remove) in fields.iter().zip(removed) {
                if !remove {
                    continue;
                }
                let value_end = node_end(src, v);
                if value_end != v.span.end || matches!(v.style, toa_core::manifest::Style::Literal) {
                    return Err(format!("metrics/{id}/{}: write the statistic on one line", k.text));
                }
                let end = after(value_end);
                let tail = src[value_end..end].trim_start_matches(' ');
                let comment = if tail.starts_with('#') { format!("{indent}{tail}") } else { String::new() };
                edits.push((before(k.span.start), end, comment));
            }
            let at = after(node_end(src, n));
            let insertion = insertions.entry(at).or_default();
            for field in added {
                let _ = writeln!(insertion, "{indent}{field}");
            }
        }
    }
    if !missing.is_empty() {
        if flow_of(metrics) {
            let sep = if entries.is_empty() { "" } else { ", " };
            let insertion = insertions.entry(metrics.span.end - 1).or_default();
            insertion.push_str(sep);
            insertion.push_str(&missing.join(", "));
        } else {
            let (k0, _) = &entries[0];
            let indent = &src[before(k0.span.start)..k0.span.start];
            let insertion = insertions.entry(after(node_end(src, metrics))).or_default();
            for metric in missing {
                let _ = writeln!(insertion, "{indent}{metric}");
            }
        }
    }
    edits.extend(insertions.into_iter().map(|(at, text)| (at, at, text)));
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = src.to_string();
    for (s0, e0, t0) in edits {
        out.replace_range(s0..e0, &t0);
    }
    // what is written reads back, and is what was computed
    toa_core::manifest::parse_as(out.as_bytes(), "evd.yaml")
        .map_err(|ps| format!("the statistics could not be written into evd.yaml as it is written: {}", ps[0]))?;
    Ok((out.into_bytes(), fixed))
}

/// The parser records only the first line of a block collection in its span.
fn node_end(src: &str, node: &Node) -> usize {
    match &node.value {
        Value::Map(entries) if !src[node.span.start..].starts_with('{') => {
            entries.last().map_or(node.span.end, |(k, v)| k.span.end.max(node_end(src, v)))
        }
        Value::Seq(items) if !src[node.span.start..].starts_with('[') => {
            items.last().map_or(node.span.end, |v| node_end(src, v))
        }
        _ => node.span.end,
    }
}

/// What 16.3 computes for one statistic of a metric: a count, or a number, `None` when it is not
/// written for this `n`.
enum Expected {
    Count(u64),
    Number(Option<f64>),
}

impl Expected {
    /// Whether what is written is it: a count as an integer; a number as the same binary64
    /// number, written as an integer or a floating-point number; nothing where nothing is to be.
    fn is(&self, written: Option<&Value>) -> bool {
        match (self, written) {
            (Expected::Count(c), Some(Value::Int(i))) => u64::try_from(*i).is_ok_and(|i| i == *c),
            (Expected::Number(None), None) => true,
            (Expected::Number(Some(w)), Some(Value::Float(f))) => f.to_bits() == w.to_bits() || f == w,
            (Expected::Number(Some(w)), Some(Value::Int(i))) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "within ±2^127 a float that is whole converts exactly"
                )]
                let whole = (w.is_finite() && w.fract() == 0.0 && w.abs() < 1.7e38).then_some(*w as i128);
                whole == Some(i128::from(*i))
            }
            _ => false,
        }
    }

    /// The text to write, by rule 9 of 3.2.3; `None` when nothing is written.
    fn text(&self) -> Option<String> {
        match self {
            Expected::Count(c) => Some(c.to_string()),
            Expected::Number(w) => w.map(crate::mc::number_text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check_type as type_check, Nothing, Object};
    use toa_core::manifest::parse;

    const D: &str = "ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a";
    const T: &str = "tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b";

    fn errors(tf: &str, deps: &str, files: &[(&str, &str)]) -> Vec<String> {
        let m = parse(format!("toa: 1\ntype: evd\ntitle: x\ndependencies:\n{deps}").as_bytes()).unwrap();
        let t = parse(tf.as_bytes()).unwrap();
        let mut fs: Vec<(String, Vec<u8>)> =
            files.iter().map(|(p, b)| (p.to_string(), b.as_bytes().to_vec())).collect();
        fs.push(("toa.yaml".into(), Vec::new()));
        fs.push(("evd.yaml".into(), Vec::new()));
        type_check(EVD, &Object { manifest: &m, type_file: Some(&t), files: &fs }, &Nothing)
            .into_iter()
            .filter(|p| p.is_error())
            .map(|p| p.code.to_string())
            .collect()
    }

    #[test]
    fn a_simulation() {
        let deps = format!("  toa: [{D}, {T}]\n  file:\n  - {{file: m.lib, match: [v1]}}\n");
        let tf = format!(
            "kind: sim\ndut: {D}\ntbn: {T}\nconditions:\n  parameters: {{vdd: 1.8}}\n  models:\n  - {{file: m.lib, section: ss}}\n\
             environment:\n  simulator: {{name: spectre, version: '23.1', command: spectre input.scs}}\nmetrics:\n  offset: 1.7e-3\n\
             evidence:\n- {{path: evidence/a.csv, format: curve}}\n"
        );
        assert!(errors(&tf, &deps, &[("evidence/a.csv", "")]).is_empty());
        // a path of the machine it ran on in the command (16.2)
        let local = tf.replace("command: spectre input.scs", "command: /home/alice/cds/bin/spectre input.scs");
        assert_eq!(errors(&local, &deps, &[("evidence/a.csv", "")]), ["E_EVD_COMMAND"]);
        assert_eq!(local_path_in("spectre -raw=C:/x/results"), Some("-raw=C:/x/results".into()));
        assert_eq!(local_path_in("spectre input.scs +aps -raw results"), None);
        assert_eq!(errors(&tf, &deps, &[("evidence/a.csv", ""), ("raw.psf", "")]), ["E_FILES_EXTRA"]);
        assert_eq!(errors(&tf, &deps, &[]), ["E_EVIDENCE"]);
        let drafted = tf.replace(D, "ckt_draft-x");
        assert_eq!(errors(&drafted, &deps.replace(D, "ckt_draft-x"), &[("evidence/a.csv", "")]), ["E_EVD_DRAFT"]);
        // an unknown kind: only kind is looked at, its files too (16.2)
        assert!(errors("kind: signoff\nwhatever: 1\n", &deps, &[]).is_empty());
        assert!(errors("kind: signoff\n", &deps, &[("signoff.pdf", "")]).is_empty());
        // a type file that cannot be read is no check passed
        let m = parse(b"toa: 1\ntype: evd\ntitle: x\n").unwrap();
        let fs: Vec<(String, Vec<u8>)> = vec![("evd.yaml".into(), b"kind: sim\n\tdut: x\n".to_vec())];
        let ps = type_check(EVD, &Object { manifest: &m, type_file: None, files: &fs }, &Nothing);
        assert!(ps.iter().any(|p| p.code == "E_TYPE_FILE" && p.is_error()), "{ps:?}");
    }

    #[test]
    fn a_monte_carlo() {
        let deps = format!("  toa: [{D}, {T}]\n");
        let tf = format!(
            "kind: mc\ndut: {D}\ntbn: {T}\nconditions:\n  statistics: {{method: mismatch, sampling: lds, points: 200, seed: 1, first: 1, last: 3, mode: batch}}\n\
             environment:\n  simulator: {{name: spectre, version: '23.1', command: spectre input.scs}}\n\
             metrics:\n  offset: {{'n': 2, failed: 1, mean: 1.0, sigma: 1.4142135623730951, min: 0.0, max: 2.0}}\n\
             evidence:\n- {{path: evidence/samples.csv, format: table}}\n"
        );
        let csv = "sample,offset\n1,0.0\n2,\n3,2.0\n";
        assert!(
            errors(&tf, &deps, &[("evidence/samples.csv", csv)]).is_empty(),
            "{:?}",
            errors(&tf, &deps, &[("evidence/samples.csv", csv)])
        );
        // samples.csv says every sample gave the metric; the record says one failed
        assert_eq!(
            errors(&tf, &deps, &[("evidence/samples.csv", "sample,offset\n1,0.0\n2,1.0\n3,2.0\n")]),
            ["E_MC_SAMPLES"]
        );
        assert_eq!(errors(&tf, &deps, &[]), ["E_EVIDENCE", "E_MC_SAMPLES"]);
        // a mean that is not the one computed from samples.csv, number for number (16.6 item 9)
        let off = tf.replace("mean: 1.0", "mean: 1.0000000000000002");
        assert_eq!(errors(&off, &deps, &[("evidence/samples.csv", csv)]), ["E_MC_SAMPLES"]);
        // n is 0: nothing but n and failed
        let none = "sample,offset\n1,\n2,\n3,\n";
        let tf0 = tf.replace(
            "{'n': 2, failed: 1, mean: 1.0, sigma: 1.4142135623730951, min: 0.0, max: 2.0}",
            "{'n': 0, failed: 3, mean: 1.0}",
        );
        assert_eq!(errors(&tf0, &deps, &[("evidence/samples.csv", none)]), ["E_MC_METRIC", "E_MC_SAMPLES"]);
    }

    /// What 16.3 computes is said as it is to be written (review 8, M28): where a statistic differs
    /// or is not written yet, all of them, as rule 9 of 3.2.3 writes them, in the message and in
    /// `statistics`; samples whose statistics overflow are no record.
    #[test]
    fn the_statistics_to_write() {
        let deps = format!("  toa: [{D}, {T}]\n");
        let record = |metric: &str, last: u32| {
            format!(
                "kind: mc\ndut: {D}\ntbn: {T}\nconditions:\n  statistics: {{method: mismatch, sampling: lds, points: {last}, seed: 1, mode: batch}}\n\
                 environment:\n  simulator: {{name: spectre, version: '23.1', command: spectre input.scs}}\n\
                 metrics:\n  offset: {metric}\n\
                 evidence:\n- {{path: evidence/samples.csv, format: table}}\n"
            )
        };
        let problems = |tf: &str, csv: &str| -> Vec<Problem> {
            let m = parse(format!("toa: 1\ntype: evd\ntitle: x\ndependencies:\n{deps}").as_bytes()).unwrap();
            let t = parse(tf.as_bytes()).unwrap();
            let fs: Vec<(String, Vec<u8>)> = vec![
                ("toa.yaml".into(), Vec::new()),
                ("evd.yaml".into(), Vec::new()),
                ("evidence/samples.csv".into(), csv.as_bytes().to_vec()),
            ];
            type_check(EVD, &Object { manifest: &m, type_file: Some(&t), files: &fs }, &Nothing)
                .into_iter()
                .filter(|p| p.is_error())
                .collect()
        };
        let pairs = |v: &[(&str, &str)]| -> Vec<(String, String)> {
            v.iter().map(|(k, x)| (k.to_string(), x.to_string())).collect()
        };
        // the order of the samples counts: 0.1 + 0.2 + 0.3 in this order is 0.6000000000000001
        let csv = "sample,offset\n1,0.1\n2,0.2\n3,0.3\n";
        let want = pairs(&[
            ("n", "3"),
            ("failed", "0"),
            ("mean", "0.20000000000000004"),
            ("sigma", "0.09999999999999999"),
            ("min", "0.1"),
            ("max", "0.3"),
        ]);
        let right = "{'n': 3, failed: 0, mean: 0.20000000000000004, sigma: 0.09999999999999999, min: 0.1, max: 0.3}";
        assert!(problems(&record(right, 3), csv).is_empty(), "{:?}", problems(&record(right, 3), csv));
        // a mean of another order of adding, 0.3 + 0.2 + 0.1
        let other = right.replace("mean: 0.20000000000000004", "mean: 0.19999999999999998");
        let ps = problems(&record(&other, 3), csv);
        assert_eq!(ps.len(), 1, "{ps:?}");
        assert_eq!((&*ps[0].code, ps[0].path.as_str()), ("E_MC_SAMPLES", "evd.yaml:metrics/offset"));
        assert_eq!(ps[0].more.statistics.as_ref(), Some(&want));
        assert!(ps[0].message.starts_with("mean is not as samples.csv gives"), "{}", ps[0].message);
        let line =
            "offset: {'n': 3, failed: 0, mean: 0.20000000000000004, sigma: 0.09999999999999999, min: 0.1, max: 0.3}";
        assert!(ps[0].message.ends_with(&format!("write under metrics:  {line}")), "{}", ps[0].message);
        // the line said reads back, as it is, as the numbers computed (Virtuoso line 20): copied
        // into the record, it passes
        let said = ps[0].message.rsplit_once("write under metrics:  ").unwrap().1;
        let back = parse(format!("{said}\n").as_bytes()).unwrap();
        let m = back.get("offset").unwrap();
        assert_eq!(m.get("n").unwrap().value, Value::Int(3));
        assert_eq!(m.get("mean").unwrap().value, Value::Float(0.20000000000000004));
        assert_eq!(m.get("sigma").unwrap().value, Value::Float(0.09999999999999999));
        let copied = record(&format!("{{{}", said.split_once('{').unwrap().1), 3);
        assert!(problems(&copied, csv).is_empty(), "{:?}", problems(&copied, csv));
        // not filled in yet: a placeholder, or fields left out
        for placeholder in ["TOA-FILL-IN", "{'n': 3, failed: 0}"] {
            let ps: Vec<Problem> =
                problems(&record(placeholder, 3), csv).into_iter().filter(|p| p.code == "E_MC_SAMPLES").collect();
            assert_eq!(ps.len(), 1, "{placeholder}: {ps:?}");
            assert_eq!(ps[0].more.statistics.as_ref(), Some(&want), "{placeholder}");
        }
        // what is not to be written for this n is left out: n = 1 has no sigma
        let ps = problems(&record("TOA-FILL-IN", 1), "sample,offset\n1,1.0e-9\n");
        let p = ps.iter().find(|p| p.code == "E_MC_SAMPLES").unwrap();
        assert_eq!(
            p.more.statistics.as_ref(),
            Some(&pairs(&[("n", "1"), ("failed", "0"), ("mean", "1.0e-9"), ("min", "1.0e-9"), ("max", "1.0e-9")]))
        );
        // a mean written as an integer is the same binary64 number; n written as 3.0 is no count
        let whole = "{'n': 2, failed: 0, mean: 2, sigma: 0.0, min: 2.0, max: 2.0}";
        assert!(problems(&record(whole, 2), "sample,offset\n1,2.0\n2,2.0\n").is_empty());
        let ps = problems(&record(&whole.replace("'n': 2", "'n': 2.0"), 2), "sample,offset\n1,2.0\n2,2.0\n");
        assert!(ps.iter().any(|p| p.code == "E_MC_SAMPLES" && p.more.statistics.is_some()), "{ps:?}");
        // the sum overflows, though the mean could be written: no statistics, no record (16.3)
        let ps = problems(&record("TOA-FILL-IN", 2), "sample,offset\n1,1.0e+308\n2,1.0e+308\n");
        assert!(ps.iter().any(|p| p.code == "E_MC_SAMPLES" && p.message.contains("overflows")), "{ps:?}");
        assert!(ps.iter().all(|p| p.more.statistics.is_none()), "{ps:?}");
    }

    /// `--fix` (B55): only the six values change, in the style each metric is written in; the rest
    /// of the text, comments and order, as it was; samples that overflow change nothing.
    #[test]
    fn statistics_written_into_the_text() {
        let head = format!(
            "kind: mc\ndut: {D}\ntbn: {T}\nconditions:\n  statistics: {{method: mismatch, sampling: lds, points: 3, seed: 1, mode: batch}}\n"
        );
        let csv = b"sample,a,b,c\n1,0.1,1.0,2.0\n2,0.2,,\n3,0.3,,\n";
        let text = format!(
            "{head}# the statistics\nmetrics:\n  a:\n    'n': 9 # wrong\n    failed: 0\n    mean: 0.2\n  b: {{note: kept, 'n': 1}}\n  c: TOA-FILL-IN\n"
        );
        let (new, fixed) = fix_statistics(text.as_bytes(), csv, None).unwrap();
        let new = String::from_utf8(new).unwrap();
        assert!(
            new.starts_with(&format!("{head}# the statistics\nmetrics:\n  a:\n    'n': 3 # wrong\n    failed: 0\n")),
            "{new}"
        );
        // a: a block mapping, the rest added at its indentation
        assert!(
            new.contains("    mean: 0.20000000000000004\n    sigma: 0.09999999999999999\n    min: 0.1\n    max: 0.3\n"),
            "{new}"
        );
        // b: n is 1: no sigma; its other key kept in its place
        assert!(new.contains("  b: {note: kept, 'n': 1, failed: 2, mean: 1.0, min: 1.0, max: 1.0}\n"), "{new}");
        assert!(new.contains("  c: {'n': 1, failed: 2, mean: 2.0, min: 2.0, max: 2.0}\n"), "{new}");
        assert!(fixed.iter().any(|f| f.metric == "a" && f.field == "n" && f.from.as_deref() == Some("9")));
        // written once, the same again gives nothing to change
        let (again, none) = fix_statistics(new.as_bytes(), csv, None).unwrap();
        assert!(none.is_empty() && again == new.as_bytes(), "{none:?}");
        // a sigma that n no longer has is taken out
        let one = format!("{head}metrics:\n  a: {{'n': 1, failed: 0, mean: 0.1, sigma: 0.0, min: 0.1, max: 0.1}}\n");
        let (new, _) = fix_statistics(one.as_bytes(), b"sample,a\n1,0.1\n2,\n3,\n", None).unwrap();
        assert!(String::from_utf8(new).unwrap().contains("  a: {'n': 1, failed: 2, mean: 0.1, min: 0.1, max: 0.1}\n"));
        // the sum overflows: nothing to write
        assert!(fix_statistics(one.as_bytes(), b"sample,a\n1,1.0e+308\n2,1.0e+308\n3,\n", None).is_err());
    }

    #[test]
    fn fixing_statistics_preserves_the_yaml_around_the_fields() {
        let before = "kind: mc\nconditions: {statistics: {points: 1}}\n";
        let rest = "# after metrics\nother: keep-me\n";
        let fix = |metrics: &str| {
            let text = format!("{before}{metrics}{rest}");
            let (yaml, _) = fix_statistics(text.as_bytes(), b"sample,z,x\n1,3.0,2.0\n", None).unwrap();
            String::from_utf8(yaml).unwrap()
        };
        let z = "z: {'n': 1, failed: 0, mean: 3.0, min: 3.0, max: 3.0}";
        let x = "x: {'n': 1, failed: 0, mean: 2.0, min: 2.0, max: 2.0}";
        assert_eq!(fix("metrics: {} # keep\n"), format!("{before}metrics: {{{z}, {x}}} # keep\n{rest}"));
        assert_eq!(fix("metrics:\n  z:\n"), format!("{before}metrics:\n  {z}\n  {x}\n{rest}"));
        let metrics = "metrics:\n  z:\n    'n': 1\n    failed: 0\n    sigma: 2 # keep sigma note\n    custom:\n      untouched: kept # preserve\n";
        assert_eq!(
            fix(metrics),
            format!("{before}metrics:\n  z:\n    'n': 1\n    failed: 0\n    # keep sigma note\n    custom:\n      untouched: kept # preserve\n    mean: 3.0\n    min: 3.0\n    max: 3.0\n  {x}\n{rest}"),
        );
        let metrics = "metrics: {z: {sigma: 99, custom: [1, 2], 'n': 1, failed: 0}} # keep\n";
        assert_eq!(fix(metrics), format!("{before}metrics: {{z: {{custom: [1, 2], 'n': 1, failed: 0, mean: 3.0, min: 3.0, max: 3.0}}, {x}}} # keep\n{rest}"));
        assert!(fix_statistics(b"kind: mc\nmetrics: {}\n", b"sample,z\n1,1.0\n", None).is_err());
    }

    /// Item 5: the record and the test of its plan have the same inputs, the testbench's defaults
    /// where the test gives none; a test the plan does not have is an error.
    #[test]
    fn the_test_of_the_plan() {
        const P: &str = "tpl_0123456789abcdef0123456789abcdef01234567";
        struct Plan;
        impl crate::Lookup for Plan {
            fn manifest(&self, _: &str) -> Option<Node> {
                None
            }
            fn type_file(&self, n: &str) -> Option<Node> {
                match n {
                    P => Some(
                        parse(
                            format!(
                                "configs:\n  a: {{tbn: {T}, dut: {D}}}\n  hot: {{options: {{temp: 125}}}}\ntests:\n- [a, hot]\n"
                            )
                            .as_bytes(),
                        )
                        .unwrap(),
                    ),
                    T => Some(
                        parse(
                            b"ifc: x\nparameters:\n  vdd: {description: v, default: 1.8}\noptions:\n  temp: {description: t, default: 27}\nmetrics:\n- {id: offset, unit: V, better: lower}\n",
                        )
                        .unwrap(),
                    ),
                    _ => None,
                }
            }
            fn file(&self, _: &str, _: &str) -> Option<Vec<u8>> {
                None
            }
        }
        let record = |test: &str, temp: &str| {
            format!(
                "kind: sim\ndut: {D}\ntbn: {T}\ntest: {test}\nconditions:\n  parameters: {{vdd: 1.8}}\n  options: {{temp: {temp}}}\n  models: []\n\
                 environment:\n  simulator: {{name: spectre, version: '23.1', command: spectre input.scs}}\nmetrics:\n  offset: 1.0e-3\n"
            )
        };
        let codes = |tf: &str| -> Vec<String> {
            let m = parse(
                format!("toa: 1\ntype: evd\ntitle: x\ndependencies:\n  toa: [{D}, {T}]\nreferences:\n  toa: [{P}]\n")
                    .as_bytes(),
            )
            .unwrap();
            let t = parse(tf.as_bytes()).unwrap();
            let fs: Vec<(String, Vec<u8>)> = vec![("toa.yaml".into(), Vec::new()), ("evd.yaml".into(), Vec::new())];
            type_check(EVD, &Object { manifest: &m, type_file: Some(&t), files: &fs }, &Plan)
                .into_iter()
                .filter(|p| p.code == "E_EVD_TEST")
                .map(|p| p.code.to_string())
                .collect()
        };
        assert!(codes(&record("a/hot", "125")).is_empty(), "{:?}", codes(&record("a/hot", "125")));
        // numbers by their exact values, whole and floating alike (16.4; review 8, M27)
        assert!(codes(&record("a/hot", "125.0")).is_empty(), "125.0 is 125: {:?}", codes(&record("a/hot", "125.0")));
        assert_eq!(codes(&record("a/hot", "125.5")), ["E_EVD_TEST"], "another number");
        assert_eq!(codes(&record("a/hot", "27")), ["E_EVD_TEST"], "another temperature");
        assert_eq!(codes(&record("a/cold", "125")), ["E_EVD_TEST"], "no such test");
    }
}
