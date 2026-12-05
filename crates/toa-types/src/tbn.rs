//! `tbn`, the testbench (chapter 14): `tbn.yaml` with the module definition it measures, the
//! socket, probes, netlist files, the analysis script, metrics, parameters, options and simulators.

use std::borrow::Cow;
use toa_core::manifest::Node;
use toa_core::Problem;

use crate::ckt::{check_files, check_netlists, is_object_path, is_subckt, netlist_files};
use crate::netlist;
use crate::v::{self, V};
use crate::{files_beyond, in_dependencies, is_verilog, pins, port_count, Lookup, Object, IFC, TBN};

/// The formats of results a testbench's analysis reads (14.2).
pub const RESULTS: &[&str] = &["psfascii", "nutascii"];
/// `statistics.method` (16.3).
pub const METHODS: &[&str] = &["mismatch", "process", "both"];
/// `statistics.sampling` (16.3).
pub const SAMPLINGS: &[&str] = &["random", "lds", "lhs"];
/// `statistics.mode` (16.3).
pub const MODES: &[&str] = &["each", "batch"];

pub(crate) const BETTER: &[&str] = &["lower", "higher", "none"];

/// `[a-zA-Z][a-zA-Z0-9_]*`: a metric id or a probe name (14.2).
pub(crate) fn is_id(s: &str) -> bool {
    v::word(s, v::letter, v::alnum_us, 0, usize::MAX)
}

/// `[a-z][a-z0-9_]*`: an option name (14.2).
pub(crate) fn is_option(s: &str) -> bool {
    v::word(s, v::lower, v::lower_digit_us, 0, usize::MAX)
}

pub(crate) fn check(o: &Object, lookup: &dyn Lookup, out: &mut Vec<Problem>) {
    let Some(t) = o.type_file else {
        files_beyond(TBN, o, &|_| false, &|_| false, "14.4", out);
        return;
    };
    let mut used: Vec<(String, String)> = Vec::new();
    let mut params: Vec<String> = Vec::new();
    let mut options: Vec<String> = Vec::new();
    let mut probes: Vec<String> = Vec::new();
    {
        let mut v = V { out: &mut *out, section: "14.2", file: "tbn.yaml".into() };
        let all = ["ifc", "socket", "probes", "files", "analyze", "metrics", "parameters", "options", "simulators"];
        if v.fields(t, "", &all, &["ifc", "socket", "files", "analyze", "metrics"]) {
            if let Some(n) = t.get("ifc").and_then(|n| v.name(n, "ifc", IFC)) {
                used.push(("ifc".into(), n));
            }
            if let Some(n) = t.get("socket") {
                v.shaped(n, "socket", is_subckt, "a subcircuit name: [A-Za-z_][A-Za-z0-9_]*");
            }
            if let Some(ps) = t.get("probes").and_then(|n| v.list(n, "probes", 0)) {
                for (i, p) in ps.iter().enumerate() {
                    let at = format!("probes/{i}");
                    if v.fields(p, &at, &["name", "description"], &["name", "description"]) {
                        if let Some(n) = p
                            .get("name")
                            .and_then(|n| v.shaped(n, &format!("{at}/name"), is_id, "[a-zA-Z][a-zA-Z0-9_]*"))
                        {
                            if probes.contains(&n) {
                                v.err("E_FIELD", &format!("{at}/name"), format!("the probe {n} is there twice"));
                            }
                            probes.push(n);
                        }
                        if let Some(d) = p.get("description") {
                            v.string(d, &format!("{at}/description"));
                        }
                    }
                }
            }
            check_files(&mut v, t, o);
            if let Some(a) = t.get("analyze") {
                if v.fields(a, "analyze", &["entry", "python", "results", "packages"], &["entry", "python", "results"])
                {
                    for f in ["entry", "packages"] {
                        if let Some(n) = a.get(f) {
                            let at = format!("analyze/{f}");
                            if let Some(p) = v.shaped(n, &at, is_object_path, "a path in the object") {
                                if !o.has(&p) {
                                    v.err("E_FILE_MISSING", &at, format!("{p} is not a file of the object"));
                                }
                            }
                        }
                    }
                    if let Some(n) = a.get("python") {
                        v.string(n, "analyze/python");
                    }
                    if let Some(n) = a.get("results") {
                        v.one_of(n, "analyze/results", RESULTS);
                    }
                }
            }
            if let Some(ms) = t.get("metrics").and_then(|n| v.list(n, "metrics", 1)) {
                let mut ids: Vec<String> = Vec::new();
                for (i, m) in ms.iter().enumerate() {
                    let at = format!("metrics/{i}");
                    if !v.fields(
                        m,
                        &at,
                        &["id", "unit", "better", "tolerance", "description"],
                        &["id", "unit", "better", "tolerance"],
                    ) {
                        continue;
                    }
                    if let Some(id) =
                        m.get("id").and_then(|n| v.shaped(n, &format!("{at}/id"), is_id, "[a-zA-Z][a-zA-Z0-9_]*"))
                    {
                        if ids.contains(&id) {
                            v.err("E_FIELD", &format!("{at}/id"), format!("the metric {id} is there twice"));
                        }
                        ids.push(id);
                    }
                    if let Some(n) = m.get("unit") {
                        v.string(n, &format!("{at}/unit"));
                    }
                    if let Some(n) = m.get("better") {
                        v.one_of(n, &format!("{at}/better"), BETTER);
                    }
                    if let Some(tol) = m.get("tolerance") {
                        let tat = format!("{at}/tolerance");
                        if v.fields(tol, &tat, &["abs", "rel"], &[]) {
                            if tol.get("abs").is_none() && tol.get("rel").is_none() {
                                v.err("E_FIELD", &tat, "tolerance has abs, rel or both");
                            }
                            for k in ["abs", "rel"] {
                                if let Some(x) = tol.get(k) {
                                    v.number(x, &format!("{tat}/{k}"));
                                }
                            }
                        }
                    }
                    if let Some(n) = m.get("description") {
                        v.string(n, &format!("{at}/description"));
                    }
                }
            }
            if let Some(ps) = t.get("parameters") {
                match ps.as_map() {
                    Some(m) => {
                        for (k, p) in m {
                            let at = format!("parameters/{}", k.text);
                            params.push(k.text.clone());
                            // description must be written; unit may be left out, with a warning (14.2)
                            if v.fields(p, &at, &["unit", "description", "default"], &["description"]) {
                                for f in ["unit", "description"] {
                                    if let Some(n) = p.get(f) {
                                        v.string(n, &format!("{at}/{f}"));
                                    }
                                }
                                if p.get("unit").is_none() {
                                    v.out.push(Problem::warning(
                                        "W_TBN_UNIT",
                                        "14.2",
                                        format!("tbn.yaml:{at}"),
                                        format!("the parameter {} has no unit", k.text),
                                    ));
                                }
                                if let Some(d) = p.get("default") {
                                    v.scalar(d, &format!("{at}/default"));
                                    if matches!(d.value, toa_core::manifest::Value::Float(f) if !f.is_finite()) {
                                        v.err(
                                            "E_FIELD",
                                            &format!("{at}/default"),
                                            "no .inf or .nan: a default goes into a netlist",
                                        );
                                    }
                                }
                            }
                        }
                    }
                    None => v.err("E_FIELD", "parameters", "parameters maps names to {unit, description, default}"),
                }
            }
            if let Some(os) = t.get("options") {
                match os.as_map() {
                    Some(m) => {
                        for (k, p) in m {
                            let at = format!("options/{}", k.text);
                            if !is_option(&k.text) {
                                v.err("E_FIELD", &at, "an option name is [a-z][a-z0-9_]*");
                            }
                            if params.contains(&k.text) {
                                v.err("E_FIELD", &at, format!("{} is also a parameter", k.text));
                            }
                            options.push(k.text.clone());
                            // description must be written; default may be left out (14.2)
                            if v.fields(p, &at, &["description", "default"], &["description"]) {
                                if let Some(n) = p.get("description") {
                                    v.string(n, &format!("{at}/description"));
                                }
                                if let Some(d) = p.get("default") {
                                    v.scalar(d, &format!("{at}/default"));
                                }
                            }
                        }
                    }
                    None => v.err("E_FIELD", "options", "options maps names to {description, default}"),
                }
            }
            if let Some(ss) = t.get("simulators").and_then(|n| v.list(n, "simulators", 0)) {
                for (i, s) in ss.iter().enumerate() {
                    let at = format!("simulators/{i}");
                    if v.fields(s, &at, &["name", "version", "flags"], &["name"]) {
                        if let Some(n) = s.get("name") {
                            v.string(n, &format!("{at}/name"));
                        }
                        if let Some(n) = s.get("version") {
                            v.string(n, &format!("{at}/version"));
                        }
                        if let Some(fs) = s.get("flags").and_then(|n| v.list(n, &format!("{at}/flags"), 0)) {
                            for (j, f) in fs.iter().enumerate() {
                                v.string(f, &format!("{at}/flags/{j}"));
                            }
                        }
                    }
                }
            }
        }
    }
    // item 3: with the dependencies
    in_dependencies(TBN, &o.dependencies(), &used, "14.4", out);

    // items 4 to 7: the netlists
    let files = netlist_files(t);
    let read = |p: &str| o.bytes(p).and_then(|b| std::str::from_utf8(b).ok()).map(Cow::Borrowed);
    let (reached, unknown) = netlist::reached(&files, &read);
    let license = o.manifest.get("license").and_then(Node::as_str).map(str::to_string);
    check_netlists(TBN, o, &reached, license.as_deref(), out);
    let socket = t.get("socket").and_then(Node::as_str).unwrap_or("");
    let want =
        t.get("ifc").and_then(Node::as_str).and_then(|i| lookup.type_file(i)).and_then(|y| port_count(&pins(&y)));
    let mut socket_instances: Vec<String> = Vec::new();
    for p in &reached {
        let Some(text) = read(p) else { continue };
        for d in netlist::defined(p, &text) {
            if !socket.is_empty() && d.name.eq_ignore_ascii_case(socket) {
                out.push(Problem::content(
                    "E_SOCKET",
                    "14.4",
                    format!("{p}:{}", d.line),
                    format!("the netlist defines {socket}: the block under test is the circuit netlist's"),
                ));
            }
        }
        for i in netlist::instances(p, &text) {
            if !socket.is_empty() && i.master.eq_ignore_ascii_case(socket) {
                if let (Some(w), Some(have)) = (want, i.terminals) {
                    if w != have as u64 {
                        out.push(Problem::content(
                            "E_SOCKET",
                            "14.4",
                            format!("{p}:{}", i.line),
                            format!("{} has {have} terminals; the module definition has {w} ports", i.name),
                        ));
                    }
                }
                socket_instances.push(i.name);
            }
        }
        // 14.3: the assembling tool ends the netlist it writes; a SPICE netlist ends nothing
        for st in netlist::statements(p, &text) {
            if st.lang == netlist::Lang::Spice
                && st.text.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case(".end"))
            {
                out.push(Problem::content(
                    "E_NETLIST",
                    "14.3",
                    format!("{p}:{}", st.line),
                    "a netlist of a testbench in SPICE holds no .end: the netlist of the run ends where the tool writes it",
                ));
            }
        }
        for (line, k, fold) in netlist::declared_parameters(p, &text) {
            if params.iter().any(|x| *x == k || (fold && x.eq_ignore_ascii_case(&k))) {
                out.push(Problem::content(
                    "E_TBN_PARAMETER",
                    "14.4",
                    format!("{p}:{line}"),
                    format!("the netlist declares the parameter {k}: the tool writes it with the conditions"),
                ));
            }
        }
        for (line, k) in netlist::set_options(p, &text) {
            if options.contains(&k) {
                out.push(Problem::content(
                    "E_TBN_OPTION",
                    "14.4",
                    format!("{p}:{line}"),
                    format!("the netlist sets the option {k}: the tool writes it with the conditions"),
                ));
            }
        }
    }
    if !socket.is_empty() && socket_instances.is_empty() && !unknown {
        out.push(Problem::content(
            "E_SOCKET",
            "14.4",
            "tbn.yaml:socket",
            format!("the netlist does not instantiate {socket}"),
        ));
    }
    for p in &reached {
        let Some(text) = read(p) else { continue };
        for w in crate::places::probes_written(p, &text, &socket_instances) {
            let (line, inst, probe) = (w.line, w.instance, w.probe);
            if !probes.iter().any(|x| *x == probe || (w.fold && x.eq_ignore_ascii_case(&probe))) {
                out.push(Problem::content(
                    "E_PROBE",
                    "14.4",
                    format!("{p}:{line}"),
                    format!("{inst}.{probe}: {probe} is not a probe of probes; the netlist writes nothing else inside the block"),
                ));
            }
        }
    }
    // items 5 and 6: the instances of socket and the probes only at the top level of the first
    // netlist (7.6): not in a file it includes, not inside a subcircuit
    let first = files.first().cloned().unwrap_or_default();
    for p in &reached {
        let Some(text) = read(p) else { continue };
        let all = crate::places::stmts(p, &text);
        let depth_at = |pos: usize| all.iter().find(|s| s.start <= pos && pos < s.end).map_or(0, |s| s.depth);
        for s in &all {
            if let Some((ni, mi, _)) = crate::places::instance(s) {
                let master = crate::places::master_name(s, mi);
                if !socket.is_empty() && master.eq_ignore_ascii_case(socket) && (*p != first || s.depth > 0) {
                    out.push(Problem::content(
                        "E_SOCKET",
                        "14.4",
                        format!("{p}:{}", s.line),
                        format!(
                            "the instance {} of {socket} is not at the top level of the first netlist {first}",
                            s.word(ni)
                        ),
                    ));
                }
            }
        }
        match crate::places::probe_places(p, &text, &socket_instances, &probes) {
            Ok(places) => {
                for (at, _, inst, probe) in places {
                    if *p != first || depth_at(at) > 0 {
                        out.push(Problem::content(
                            "E_PROBE",
                            "14.4",
                            p.clone(),
                            format!("{inst}.{probe} is not at the top level of the first netlist {first}"),
                        ));
                    }
                }
            }
            Err(why) => out.push(Problem::content("E_PROBE", "14.4", p.clone(), why)),
        }
    }
    // item 9: every netlist listed but the first is included by the first
    if !first.is_empty() {
        let (from_first, unknown_first) = netlist::reached(std::slice::from_ref(&first), &read);
        for f in files.iter().skip(1) {
            if !unknown_first && !from_first.contains(f) {
                out.push(Problem::content(
                    "E_NETLIST",
                    "14.4",
                    "tbn.yaml:files/netlist",
                    format!("{f} is listed, and the first netlist {first} does not include it"),
                ));
            }
        }
    }
    // item 8: the files; those of the analysis script are what is in its directory or below
    let entry_dir = t
        .get("analyze")
        .and_then(|a| a.get("entry"))
        .and_then(Node::as_str)
        .map(|e| e.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default());
    let packages = t.get("analyze").and_then(|a| a.get("packages")).and_then(Node::as_str).map(str::to_string);
    let own = |p: &str| {
        !is_verilog(p)
            && (reached.iter().any(|r| r == p)
                || packages.as_deref() == Some(p)
                || entry_dir.as_deref().is_some_and(|d| p.starts_with(d)))
    };
    files_beyond(TBN, o, &own, &|p| unknown && !is_verilog(p), "14.4", out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check_type as type_check, Object};
    use toa_core::manifest::parse;

    const I: &str = "ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5";

    struct One;
    impl Lookup for One {
        fn manifest(&self, _: &str) -> Option<Node> {
            None
        }
        fn type_file(&self, n: &str) -> Option<Node> {
            (n == I).then(|| parse(b"module: comp\npins:\n- {name: a}\n- {name: b}\n- {name: c}\n").unwrap())
        }
    }

    fn errors(tf: &str, files: &[(&str, &str)]) -> Vec<String> {
        let m = parse(format!("toa: 1\ntype: tbn\ntitle: x\ndependencies:\n  toa: [{I}]\n").as_bytes()).unwrap();
        let t = parse(tf.as_bytes()).unwrap();
        let mut fs: Vec<(String, Vec<u8>)> =
            files.iter().map(|(p, b)| (p.to_string(), b.as_bytes().to_vec())).collect();
        fs.push(("toa.yaml".into(), Vec::new()));
        fs.push(("tbn.yaml".into(), Vec::new()));
        type_check(TBN, &Object { manifest: &m, type_file: Some(&t), files: &fs }, &One)
            .into_iter()
            .filter(|p| p.is_error())
            .map(|p| p.code.to_string())
            .collect()
    }

    /// The whole check is by the field definition too (code review gemini-3, A1): a tolerance of
    /// `.inf`, which the type's own check lets pass, is an error of the field definition, for a
    /// draft and for an object read.
    #[test]
    fn by_the_field_definition_too() {
        let tf = format!(
            "ifc: {I}\nsocket: comp\nfiles:\n  netlist: [tb.scs]\n\
             analyze: {{entry: analyze/main.py, python: '>=3.10', results: psfascii}}\n\
             metrics:\n- {{id: offset, unit: V, better: lower, tolerance: {{abs: .inf}}}}\n"
        );
        let tb = "simulator lang=spectre\nI0 (a b c) comp\n";
        let files = [("tb.scs", tb), ("analyze/main.py", "")];
        assert!(errors(&tf, &files).is_empty(), "{:?}", errors(&tf, &files));
        let m = parse(format!("toa: 1\ntype: tbn\ntitle: x\ndependencies:\n  toa: [{I}]\n").as_bytes()).unwrap();
        let t = parse(tf.as_bytes()).unwrap();
        let mut fs: Vec<(String, Vec<u8>)> =
            files.iter().map(|(p, b)| (p.to_string(), b.as_bytes().to_vec())).collect();
        fs.push(("toa.yaml".into(), Vec::new()));
        fs.push(("tbn.yaml".into(), Vec::new()));
        let o = Object { manifest: &m, type_file: Some(&t), files: &fs };
        for what in [crate::Checked::Draft, crate::Checked::Object] {
            let e: Vec<String> = crate::check(TBN, &o, &One, what)
                .into_iter()
                .filter(|p| p.is_error())
                .map(|p| format!("{} {}", p.code, p.path))
                .collect();
            assert_eq!(e, ["E_TYPE_FIELD tbn.yaml:metrics/0/tolerance/abs"], "{what:?}");
        }
    }

    /// The socket instantiated in a Verilog-A module the first netlist includes, by its name
    /// with the parameters written right after it, `stage#(…)`, with attributes before it or
    /// not (codex-t1): each is not at the top level of the first netlist (14.4 item 5).
    #[test]
    fn a_socket_with_its_parameters_written_close() {
        let tf = format!(
            "ifc: {I}\nsocket: stage\nfiles:\n  netlist: [tb.scs, wrap.va]\n\
             analyze: {{entry: analyze/main.py, python: '>=3.10', results: psfascii}}\n\
             metrics:\n- {{id: offset, unit: V, better: lower, tolerance: {{abs: 2.0e-4}}}}\n"
        );
        let tb = "simulator lang=spectre\nahdl_include \"wrap.va\"\nI0 (a b c) stage\n";
        for inst in [
            "stage#(.k(1)) x0(a,b);",
            "stage #(.k(1)) x0(a,b);",
            "(* keep *) stage#(.k(1)) x0(a,b);",
            "(* keep *) stage #(.k(1)) x0(a,b);",
        ] {
            let va =
                format!("`include \"disciplines.vams\"\nmodule wrap(a, b);\nelectrical a, b;\n{inst}\nendmodule\n");
            let files = [("tb.scs", tb), ("wrap.va", va.as_str()), ("analyze/main.py", "")];
            assert_eq!(errors(&tf, &files), ["E_SOCKET"], "{inst}");
        }
    }

    #[test]
    fn a_testbench() {
        let tf = format!(
            "ifc: {I}\nsocket: comp\nprobes:\n- {{name: latch_p, description: a node}}\nfiles:\n  netlist: [tb.scs]\n\
             analyze: {{entry: analyze/main.py, python: '>=3.10', results: psfascii}}\nmetrics:\n- {{id: offset, unit: V, better: lower, tolerance: {{abs: 2.0e-4}}}}\n\
             parameters:\n  vdd: {{unit: V, description: Supply, default: 1.8}}\noptions:\n  temp: {{description: Temperature, default: 27}}\n\
             simulators:\n- {{name: spectre, version: '21.1', flags: ['+aps']}}\n"
        );
        let tb = "simulator lang=spectre\nI0 (a b c) comp\nsave I0.latch_p\nacc options reltol=1.0e-4\n";
        let ok = [("tb.scs", tb), ("analyze/main.py", ""), ("analyze/lib/util.py", ""), ("README.md", "")];
        assert!(errors(&tf, &ok).is_empty(), "{:?}", errors(&tf, &ok));
        let bad = "simulator lang=spectre\nparameters vdd=1\nI0 (a b) comp\nsave I0.latch_q\nacc options temp=30\nsubckt comp (a b c)\nends comp\n";
        assert_eq!(
            errors(&tf, &[("tb.scs", bad), ("analyze/main.py", ""), ("other.txt", "")]),
            ["E_SOCKET", "E_SOCKET", "E_TBN_PARAMETER", "E_TBN_OPTION", "E_PROBE", "E_FILES_EXTRA"]
        );
        // items 5, 6 and 9: the socket and the probes in a file the first includes; a netlist
        // listed that the first does not include
        let tf2 = tf.replace("netlist: [tb.scs]", "netlist: [tb.scs, more.scs, alone.scs]");
        let first = "simulator lang=spectre\ninclude \"more.scs\"\n";
        let more = "simulator lang=spectre\nI0 (a b c) comp\nsave I0.latch_p\n";
        let files =
            [("tb.scs", first), ("more.scs", more), ("alone.scs", "simulator lang=spectre\n"), ("analyze/main.py", "")];
        assert_eq!(errors(&tf2, &files), ["E_SOCKET", "E_PROBE", "E_NETLIST"], "{:?}", errors(&tf2, &files));
        // 14.3: a SPICE netlist holds no .end; a probe in a comment is none; SPICE reads the
        // parameter VDD as vdd
        let tf3 = tf.replace("netlist: [tb.scs]", "netlist: [tb.sp]");
        let sp = "X0 a b c comp\n* .save v(X0.ghost)\n.save v(X0.latch_p)\n.param VDD=1\n.end\n";
        let files = [("tb.sp", sp), ("analyze/main.py", "")];
        assert_eq!(errors(&tf3, &files), ["E_NETLIST", "E_TBN_PARAMETER"], "{:?}", errors(&tf3, &files));
    }

    /// An error of the type's check that `-f` lets pass does not take out the error of the field
    /// definition at the same field: that one `-f` does not let pass, and is said (code review,
    /// stage 3). Here `files/netlist` lists `b.scs` twice, which the field definition forbids, and
    /// the first netlist does not include it, which the type's check says and `-f` lets pass.
    #[test]
    fn a_forceable_error_hides_no_hard_one() {
        let tf = format!(
            "ifc: {I}\nsocket: comp\nfiles:\n  netlist: [tb.scs, b.scs, b.scs]\n\
             analyze: {{entry: analyze/main.py, python: '>=3.10', results: psfascii}}\n\
             metrics:\n- {{id: offset, unit: V, better: lower, tolerance: {{abs: 1.0}}}}\n"
        );
        let m = parse(format!("toa: 1\ntype: tbn\ntitle: x\ndependencies:\n  toa: [{I}]\n").as_bytes()).unwrap();
        let t = parse(tf.as_bytes()).unwrap();
        let said = |tb: &str, what: crate::Checked| -> Vec<String> {
            let fs: Vec<(String, Vec<u8>)> = vec![
                ("tb.scs".into(), tb.as_bytes().to_vec()),
                ("b.scs".into(), b"* b\n".to_vec()),
                ("analyze/main.py".into(), Vec::new()),
                ("toa.yaml".into(), Vec::new()),
                ("tbn.yaml".into(), Vec::new()),
            ];
            let o = Object { manifest: &m, type_file: Some(&t), files: &fs };
            let mut e: Vec<String> = crate::check(TBN, &o, &One, what)
                .into_iter()
                .filter(|p| p.is_error())
                .map(|p| format!("{} {} {}", p.code, p.path, if p.forceable { "-f" } else { "hard" }))
                .collect();
            e.sort();
            e.dedup();
            e
        };
        for what in [crate::Checked::Draft, crate::Checked::Object] {
            // b.scs included: the field definition says the item twice
            let included = said("simulator lang=spectre\ninclude \"b.scs\"\nI0 (a b c) comp\n", what);
            assert_eq!(
                included,
                ["E_FIELD tbn.yaml:files/netlist/2 hard", "E_TYPE_FIELD tbn.yaml:files/netlist hard"],
                "{what:?}"
            );
            // not included as well: the same, and the error -f lets pass
            let not = said("simulator lang=spectre\nI0 (a b c) comp\n", what);
            assert_eq!(
                not,
                [
                    "E_FIELD tbn.yaml:files/netlist/2 hard",
                    "E_NETLIST tbn.yaml:files/netlist -f",
                    "E_TYPE_FIELD tbn.yaml:files/netlist hard"
                ],
                "{what:?}"
            );
        }
    }
}
