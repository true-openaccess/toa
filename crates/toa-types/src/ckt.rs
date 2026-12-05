//! `ckt`, the circuit netlist (chapter 13): `ckt.yaml` with the module definition it implements,
//! its subcircuit, its form, its netlist files and the circuit netlists it uses.

use std::borrow::Cow;
use toa_core::manifest::Node;
use toa_core::{spdx, Problem};

use crate::netlist::{self, Lang};
use crate::v::{self, V};
use crate::{files_beyond, in_dependencies, is_verilog, pins, port_count, prefix, Lookup, Object, CKT, IFC};

/// `[A-Za-z_][A-Za-z0-9_]*`, a subcircuit or module name (13.2).
pub(crate) fn is_subckt(s: &str) -> bool {
    v::word(s, v::letter_us, v::alnum_us, 0, usize::MAX)
}

/// `[a-z][a-z0-9_-]*` (13.2).
pub(crate) fn is_form(s: &str) -> bool {
    v::word(s, v::lower, v::lower_digit_us_dash, 0, usize::MAX)
}

/// A path inside an object, `/` between levels, each level a name (3.1 item 3).
pub(crate) fn is_object_path(s: &str) -> bool {
    !s.is_empty() && s.split('/').all(|p| toa_core::tree::component_problem(p, false).is_none())
}

/// The forms that use devices of a process (13.2).
const PROCESS_FORMS: &[&str] = &["transistor", "passive", "gates"];

/// The components Spectre has built in, which an instance in Spectre may name as its master
/// without a definition (13.4 item 6); never one on a SPICE `X` line, which names a subcircuit.
/// Names of the simulator, not of any process.
pub(crate) const SPECTRE_PRIMITIVES: &[&str] = &[
    "resistor",
    "capacitor",
    "inductor",
    "mutual_inductor",
    "vsource",
    "isource",
    "vcvs",
    "vccs",
    "ccvs",
    "cccs",
    "pvcvs",
    "pvccs",
    "pccvs",
    "pcccs",
    "svcvs",
    "svccs",
    "sccvs",
    "scccs",
    "zvcvs",
    "zvccs",
    "zccvs",
    "zcccs",
    "diode",
    "bsource",
    "port",
    "switch",
    "relay",
    "tline",
    "mtline",
    "msline",
    "transformer",
    "winding",
    "core",
    "iprobe",
    "nport",
    "delay",
    "sample",
    "a2d",
    "d2a",
    "fourier",
    "paramtest",
    "quantity",
    "rdiff",
    "intcap",
    "nodcap",
    "assert",
];

/// The primitives of SPICE a Verilog-A module may instantiate without a definition (13.4 item 6):
/// those Verilog-AMS names, table E.1 of its annex E (Verilog-AMS 2023). Not `ccvs`, `cccs` or
/// a mutual inductor, which it cannot instantiate (E.3.1); not the other components a simulator
/// has, whose names differ from one to another (E.1.2), so that a module that names one says
/// where it comes from (code review E4, codex-4).
pub(crate) const VERILOG_A_PRIMITIVES: &[&str] = &[
    "resistor",
    "capacitor",
    "inductor",
    "iexp",
    "ipulse",
    "ipwl",
    "isine",
    "vexp",
    "vpulse",
    "vpwl",
    "vsine",
    "tline",
    "vccs",
    "vcvs",
    "diode",
    "bjt",
    "mosfet",
    "jfet",
    "mesfet",
];

/// The names of models an object's netlists define themselves (`model` and `.model`), for the
/// models of ideal elements inside subcircuits.
fn models_defined(path: &str, text: &str) -> Vec<String> {
    netlist::statements(path, text)
        .into_iter()
        .filter_map(|s| {
            let mut w = s.text.split_whitespace();
            let kw = w.next()?.to_ascii_lowercase();
            if matches!((s.lang, kw.as_str()), (Lang::Spectre, "model") | (Lang::Spice, ".model")) {
                w.next().map(str::to_string)
            } else {
                None
            }
        })
        .collect()
}

/// The netlist files of a `files.netlist`.
pub(crate) fn netlist_files(t: &Node) -> Vec<String> {
    t.get("files")
        .and_then(|f| f.get("netlist"))
        .and_then(Node::as_seq)
        .unwrap_or(&[])
        .iter()
        .filter_map(|n| n.as_str().map(str::to_string))
        .collect()
}

/// `files: {netlist: [...]}`: format, and the files in the object without a path twice.
pub(crate) fn check_files(v: &mut V, t: &Node, o: &Object) {
    let Some(f) = t.get("files") else { return };
    if !v.fields(f, "files", &["netlist"], &["netlist"]) {
        return;
    }
    let Some(items) = f.get("netlist").and_then(|n| v.list(n, "files/netlist", 1)) else { return };
    let mut seen: Vec<&str> = Vec::new();
    for (i, n) in items.iter().enumerate() {
        let at = format!("files/netlist/{i}");
        let Some(p) = v.string(n, &at) else { continue };
        if !is_object_path(p) {
            v.err("E_FIELD", &at, "a path in the object, '/' between levels");
        } else if !o.has(p) {
            v.err("E_FILE_MISSING", &at, format!("{p} is not a file of the object"));
        }
        if seen.contains(&p) {
            v.err("E_FIELD", &at, format!("{p} is listed twice"));
        }
        seen.push(p);
    }
}

pub(crate) fn check(o: &Object, lookup: &dyn Lookup, out: &mut Vec<Problem>) {
    let Some(t) = o.type_file else {
        files_beyond(CKT, o, &|_| false, &|_| false, "13.4", out);
        return;
    };
    // 13.4 item 1: the fields
    let mut used: Vec<(String, String)> = Vec::new();
    {
        let mut v = V { out: &mut *out, section: "13.2", file: "ckt.yaml".into() };
        if v.fields(t, "", &["ifc", "subckt", "form", "files", "uses", "process"], &["ifc", "subckt", "form", "files"])
        {
            if let Some(n) = t.get("ifc").and_then(|n| v.name(n, "ifc", IFC)) {
                used.push(("ifc".into(), n));
            }
            if let Some(n) = t.get("subckt") {
                v.shaped(n, "subckt", is_subckt, "a subcircuit name: [A-Za-z_][A-Za-z0-9_]*");
            }
            if let Some(n) = t.get("form") {
                v.shaped(n, "form", is_form, "a word: [a-z][a-z0-9_-]*");
            }
            check_files(&mut v, t, o);
            if let Some(u) = t.get("uses") {
                match u.as_map() {
                    Some(m) => {
                        for (i, (k, val)) in m.iter().enumerate() {
                            let at = format!("uses/{}", k.text);
                            if !is_subckt(&k.text) {
                                v.err("E_FIELD", &at, "a key of uses is a subcircuit name");
                            }
                            // netlists read names without regard to case: one name, twice
                            if m[..i].iter().any(|(x, _)| x.text.eq_ignore_ascii_case(&k.text)) {
                                v.err("E_FIELD", &at, "a key of uses differs from another only in case");
                            }
                            if let Some(n) = v.name(val, &at, CKT) {
                                used.push((at, n));
                            }
                        }
                    }
                    None => v.err("E_FIELD", "uses", "uses maps subcircuit names to circuit netlists"),
                }
            }
            if let Some(p) = t.get("process") {
                v.string(p, "process");
            }
        }
    }
    // item 2: with the dependencies; what the named objects are is told by their prefixes
    let deps = o.dependencies();
    in_dependencies(CKT, &deps, &used, "13.4", out);
    let _ = prefix;

    let files = netlist_files(t);
    let read = |p: &str| o.bytes(p).and_then(|b| std::str::from_utf8(b).ok()).map(Cow::Borrowed);
    let (reached, unknown) = netlist::reached(&files, &read);
    let form = t.get("form").and_then(Node::as_str).unwrap_or("");
    let license = o.manifest.get("license").and_then(Node::as_str).map(str::to_string);
    check_netlists(CKT, o, &reached, license.as_deref(), out);
    // item 4: only definitions at the top level, a warning: in every file reached, those the
    // listed ones include too
    for p in reached.iter().filter(|p| !netlist::is_rnl(p) && netlist::lang(p) != netlist::Lang::Verilog) {
        if let Some(text) = read(p) {
            let others = netlist::top_level_others(p, &text);
            if !others.is_empty() {
                let shown: Vec<String> = others.iter().map(|(l, s)| format!("line {l}: {s}")).collect();
                out.push(Problem::warning(
                    "W_TOP_LEVEL",
                    "13.4",
                    p.clone(),
                    format!("the top level of a netlist should hold only definitions; also: {}", shown.join("; ")),
                ));
            }
        }
    }
    // item 9: the terminals named in the module definition's symbol are ports of the subcircuit
    if !unknown {
        if let Some(sym) = t.get("ifc").and_then(Node::as_str).and_then(|i| lookup.file(i, "symbol.rnl")) {
            symbol_ports(t, &String::from_utf8_lossy(&sym), &reached, &read, out);
        }
    }
    // items 5 and 6: the subcircuit and what is used
    let subckt = t.get("subckt").and_then(Node::as_str).unwrap_or("");
    let mut defined: Vec<netlist::Defined> = Vec::new();
    let mut instances: Vec<netlist::Instance> = Vec::new();
    for p in &reached {
        if let Some(text) = read(p) {
            defined.extend(netlist::defined(p, &text));
            instances.extend(netlist::instances(p, &text));
        }
    }
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    // two definitions that differ only in case collide when assembled (13.4), a warning
    for (i, d) in defined.iter().enumerate() {
        if defined[..i].iter().any(|e| same(&e.name, &d.name) && e.name != d.name) {
            out.push(Problem::warning(
                "W_CASE",
                "13.4",
                "",
                format!("{} is defined twice, differing only in case: assembly stops on it", d.name),
            ));
        }
    }
    if !subckt.is_empty() && !unknown {
        match defined.iter().find(|d| same(&d.name, subckt)) {
            None => out.push(Problem::content(
                "E_SUBCKT",
                "13.4",
                "ckt.yaml:subckt",
                format!("{subckt} is not defined in the files of files.netlist"),
            )),
            Some(d) => {
                let want = t
                    .get("ifc")
                    .and_then(Node::as_str)
                    .and_then(|i| lookup.type_file(i))
                    .and_then(|y| port_count(&pins(&y)));
                if let (Some(w), Some(have)) = (want, d.ports) {
                    if w != have as u64 {
                        out.push(Problem::content(
                            "E_SUBCKT_PORTS",
                            "13.4",
                            "ckt.yaml:subckt",
                            format!(
                                "{subckt} has {have} ports; the module definition has {w} (its pins counted by width)"
                            ),
                        ));
                    }
                } else if want.is_some() {
                    out.push(Problem::warning(
                        "W_SUBCKT_PORTS",
                        "13.4",
                        "ckt.yaml:subckt",
                        format!("the port count of {subckt} could not be determined from the netlist"),
                    ));
                }
            }
        }
    }
    if let Some(u) = t.get("uses").and_then(Node::as_map) {
        for (k, _) in u {
            if defined.iter().any(|d| same(&d.name, &k.text)) {
                out.push(Problem::content(
                    "E_USES",
                    "13.4",
                    format!("ckt.yaml:uses/{}", k.text),
                    format!(
                        "{} is defined in this object: a key of uses is defined by the circuit netlist it names",
                        k.text
                    ),
                ));
            // instantiated as the language at the instance matches names (13.4, 7.6)
            } else if !unknown && !instances.iter().any(|i| i.refers_to(&k.text)) {
                out.push(Problem::content(
                    "E_USES",
                    "13.4",
                    format!("ckt.yaml:uses/{}", k.text),
                    format!("{} is not instantiated in the netlist", k.text),
                ));
            }
        }
    }
    // item 6: every subcircuit instantiated comes from somewhere
    if !unknown {
        let mut models: Vec<String> = Vec::new();
        for p in &reached {
            if let Some(text) = read(p) {
                models.extend(models_defined(p, &text));
            }
        }
        let keys: Vec<String> =
            t.get("uses").and_then(Node::as_map).unwrap_or(&[]).iter().map(|(k, _)| k.text.clone()).collect();
        let mut left: Vec<String> = Vec::new();
        for i in &instances {
            let m = &i.master;
            // what it refers to, as its language matches names (13.4, 7.6)
            let known = defined.iter().any(|d| i.refers_to(&d.name))
                || keys.iter().any(|k| i.refers_to(k))
                || models.iter().any(|x| i.refers_to(x))
                // the simulator's components: Spectre's from Spectre; from Verilog-A, the
                // primitives of Verilog-AMS, matched without regard to case when no definition
                // matches as written (annex E, E.2.1); a SPICE `X` line names a subcircuit (code
                // review E4)
                || match i.lang {
                    Lang::Spice => false,
                    Lang::Spectre => SPECTRE_PRIMITIVES.iter().any(|x| i.refers_to(x)),
                    Lang::VerilogA | Lang::Verilog => VERILOG_A_PRIMITIVES.iter().any(|x| m.eq_ignore_ascii_case(x)),
                };
            if !known && !left.iter().any(|x| same(x, m)) {
                left.push(m.clone());
            }
        }
        if !left.is_empty() {
            if deps.file.is_empty() {
                out.push(Problem::content(
                    "E_UNDEFINED",
                    "13.4",
                    "",
                    format!(
                        "instantiated, but defined neither in the object nor by uses, and no device definition file is listed in dependencies.file: {}",
                        left.join(", ")
                    ),
                ));
            } else {
                // the device definition files are outside the object: the names are listed
                out.push(Problem::info(
                    "I_ELEMENTS",
                    "13.4",
                    "",
                    format!(
                        "to be defined by the device definition files of dependencies.file, which are not read here: {}",
                        left.join(", ")
                    ),
                ));
            }
        }
    }
    if PROCESS_FORMS.contains(&form) && deps.file.is_empty() {
        out.push(Problem::warning(
            "W_NO_DEVICES",
            "13.4",
            "toa.yaml:dependencies",
            format!("the form {form} uses devices of a process, and no device definition file is listed in dependencies.file"),
        ));
    }
    // item 7: only the files of 13.3; .v and .sv never
    files_beyond(
        CKT,
        o,
        &|p| reached.iter().any(|r| r == p) && !is_verilog(p),
        &|p| unknown && !is_verilog(p),
        "13.4",
        out,
    );
}

/// 13.4 item 9: the terminals of the module definition's `symbol.rnl` that are written as names
/// are ports of `subckt`, case ignored; those written as numbers are not looked at. A warning,
/// when the subcircuit's ports can be read (a subcircuit of Spectre or SPICE).
fn symbol_ports<'a>(
    t: &Node,
    symbol: &str,
    reached: &[String],
    read: &dyn Fn(&str) -> Option<Cow<'a, str>>,
    out: &mut Vec<Problem>,
) {
    let subckt = t.get("subckt").and_then(Node::as_str).unwrap_or("");
    let body = reached
        .iter()
        .filter_map(|p| read(p).map(|x| (p, x)))
        .find_map(|(p, x)| crate::places::bodies(p, &x).into_iter().find(|b| b.name.eq_ignore_ascii_case(subckt)));
    let Some(b) = body.filter(|b| matches!(b.lang, Lang::Spectre | Lang::Spice)) else { return };
    let mut stray: Vec<String> = Vec::new();
    for g in crate::ifc::rnl_terminals(symbol) {
        for term in g {
            if let crate::ifc::Terminal::Name(n) = term {
                if !b.ports.iter().any(|p| p.eq_ignore_ascii_case(&n)) && !stray.contains(&n) {
                    stray.push(n);
                }
            }
        }
    }
    if !stray.is_empty() {
        out.push(Problem::warning(
            "W_SYMBOL_PORTS",
            "13.4",
            "ckt.yaml:subckt",
            format!(
                "the symbol of the module definition has terminals that are no ports of {}: {}",
                b.name,
                stray.join(", ")
            ),
        ));
    }
}

/// The rules of 13.4 item 3 for each netlist and Verilog-A file reached, and the license headers
/// of 13.3: errors of content.
pub(crate) fn check_netlists(
    prefix: &str,
    o: &Object,
    reached: &[String],
    license: Option<&str>,
    out: &mut Vec<Problem>,
) {
    // what the object's license names: its licenses, LicenseRef- references and exceptions
    let allowed = license.and_then(|l| spdx::parse(l).ok());
    for p in reached {
        if netlist::lang(p) == Lang::Verilog {
            continue;
        }
        let Some(text) = o.bytes(p).and_then(|b| std::str::from_utf8(b).ok()) else { continue };
        for (line, why) in netlist::content_problems(p, text, &|x| o.has(x)) {
            out.push(Problem::content(
                "E_NETLIST",
                if prefix == CKT { "13.4" } else { "14.4" },
                format!("{p}:{line}"),
                why,
            ));
        }
        // a model card whose kind cannot be told: said, no error (13.4 item 3, 3.5)
        for (line, why) in netlist::models_to_tell(p, text) {
            out.push(Problem::info("I_MODEL_CARD", "13.4", format!("{p}:{line}"), why));
        }
    }
    // the license headers: of every file of the object, not only the netlists (13.3, 14.3: "a
    // file may start with a licence header"), the analysis script of a testbench too
    for (p, b) in o.files.iter() {
        if p == "toa.yaml" || toa_core::object::is_license_file(p) {
            continue;
        }
        let Ok(text) = std::str::from_utf8(b) else { continue };
        let Some(h) = netlist::license_header(text) else { continue };
        let ok = allowed.as_ref().is_some_and(|a| {
            spdx::parse(&h).is_ok_and(|e| {
                e.licenses.iter().all(|x| a.licenses.contains(x))
                    && e.refs.iter().all(|x| a.refs.contains(x))
                    && e.exceptions.iter().all(|x| a.exceptions.contains(x))
            })
        });
        if !ok {
            out.push(Problem::content(
                "E_LICENSE_HEADER",
                if prefix == CKT { "13.3" } else { "14.3" },
                format!("{p}:1"),
                format!("the license header '{h}' names a license the object's license does not"),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check_type as type_check, Lookup, Object};
    use toa_core::manifest::parse;

    const I: &str = "ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5";
    const L: &str = "ckt_f1ede73af6ba50ae0621e34b2b6f6b946dbf1ff1";

    struct One;
    impl Lookup for One {
        fn manifest(&self, _: &str) -> Option<Node> {
            None
        }
        fn type_file(&self, n: &str) -> Option<Node> {
            (n == I).then(|| parse(b"module: comp\npins:\n- {name: a}\n- {name: b}\n- {name: d, width: 2}\n").unwrap())
        }
        fn file(&self, n: &str, p: &str) -> Option<Vec<u8>> {
            (n == I && p == "symbol.rnl")
                .then(|| b"@PIN(terminal=\"A\"); @PIN(terminal=\"b\"); @PIN(terminal=[\"d1\", \"d_0\", 4]);\n".to_vec())
        }
    }

    fn run(manifest: &str, tf: &str, files: &[(&str, &str)]) -> Vec<Problem> {
        let m = parse(manifest.as_bytes()).unwrap();
        let t = parse(tf.as_bytes()).unwrap();
        let mut fs: Vec<(String, Vec<u8>)> =
            files.iter().map(|(p, b)| (p.to_string(), b.as_bytes().to_vec())).collect();
        fs.push(("toa.yaml".into(), Vec::new()));
        fs.push(("ckt.yaml".into(), Vec::new()));
        type_check(CKT, &Object { manifest: &m, type_file: Some(&t), files: &fs }, &One)
    }

    fn errors(p: &[Problem]) -> Vec<String> {
        p.iter().filter(|p| p.is_error()).map(|p| p.code.to_string()).collect()
    }

    #[test]
    fn license_headers() {
        // 13.3: what a header names, LicenseRef- references and exceptions too, the license names
        let t = format!("ifc: {I}\nsubckt: comp\nform: ideal\nfiles:\n  netlist: [comp.scs]\n");
        let net = |h: &str| format!("// SPDX-License-Identifier: {h}\nsubckt comp (a b d0 d1)\nends comp\n");
        let m = |l: &str| format!("toa: 1\ntype: ckt\ntitle: x\nlicense: {l}\ndependencies:\n  toa: [{I}]\n");
        let headers = |l: &str, h: &str| {
            run(&m(l), &t, &[("comp.scs", &net(h))]).iter().filter(|p| p.code == "E_LICENSE_HEADER").count()
        };
        assert_eq!(headers("MIT", "MIT"), 0);
        assert_eq!(headers("MIT", "LicenseRef-Proprietary"), 1);
        assert_eq!(headers("LicenseRef-Mine", "LicenseRef-Mine"), 0);
        assert_eq!(headers("GPL-2.0-only", "GPL-2.0-only WITH Classpath-exception-2.0"), 1);
        // another file than a netlist, such as a script, the same
        let p =
            run(&m("MIT"), &t, &[("comp.scs", &net("MIT")), ("tool.py", "# SPDX-License-Identifier: GPL-3.0-only\n")]);
        assert_eq!(p.iter().filter(|x| x.code == "E_LICENSE_HEADER").count(), 1, "{p:?}");
    }

    #[test]
    fn a_circuit_netlist() {
        let m = format!("toa: 1\ntype: ckt\ntitle: x\ndependencies:\n  toa: [{I}, {L}]\n");
        let t =
            format!("ifc: {I}\nsubckt: comp\nform: composition\nfiles:\n  netlist: [comp.scs]\nuses:\n  latch: {L}\n");
        let net = "include \"sub/x.scs\"\nsubckt comp (a b d0 d1)\nI0 (a b) latch\nends comp\n";
        let p = run(&m, &t, &[("comp.scs", net), ("sub/x.scs", "// helper\n"), ("README.md", "")]);
        assert!(errors(&p).is_empty(), "{p:?}");
        // two keys of uses that differ only in case: one subcircuit, twice
        let twice = format!("{t}  Latch: {L}\n");
        let p = run(&m, &twice, &[("comp.scs", net), ("sub/x.scs", "// helper\n"), ("README.md", "")]);
        assert!(p.iter().any(|x| x.code == "E_FIELD" && x.path.ends_with("uses/Latch")), "{p:?}");
        // item 9: the symbol's terminal d_0 is no port of comp (a b d0 d1); the number 4 is not
        // looked at, and case is ignored. A warning only
        let w: Vec<&Problem> = p.iter().filter(|x| x.code == "W_SYMBOL_PORTS").collect();
        assert_eq!(w.len(), 1, "{p:?}");
        assert!(!w[0].is_error() && !w[0].forceable && w[0].message.ends_with("of comp: d_0"), "{:?}", w[0]);
        // a file nothing includes, a Verilog file, a picture: forceable
        let p = run(&m, &t, &[("comp.scs", net), ("sub/x.scs", ""), ("x.v", ""), ("a.png", "")]);
        assert_eq!(errors(&p), ["E_FILES_EXTRA"]);
        assert!(p.iter().all(|x| !x.is_error() || x.forceable));
        // not in the dependencies, a port too few, uses not instantiated
        let m2 = "toa: 1\ntype: ckt\ntitle: x\n";
        let net2 = "subckt comp (a b d0)\nends comp\n";
        let p = run(m2, &t, &[("comp.scs", net2), ("sub/x.scs", "")]);
        assert_eq!(
            errors(&p),
            ["E_TYPE_DEPENDENCY", "E_TYPE_DEPENDENCY", "E_SUBCKT_PORTS", "E_USES", "E_FILES_EXTRA"],
            "{p:?}"
        );
        assert!(!p.iter().find(|x| x.code == "E_TYPE_DEPENDENCY").unwrap().forceable);
        // item 6: what is instantiated comes from the object, uses, a model of its own, the
        // simulator, or the device definition files
        let net3 = "subckt comp (a b d0 d1)
I0 (a b) latch
R1 (a b) resistor r=1
M1 (a b d0 d1) nch
model sw0 switch
S1 (a b) sw0
ends comp
";
        let p = run(&m, &t, &[("comp.scs", net3)]);
        let e: Vec<&Problem> = p.iter().filter(|x| x.code == "E_UNDEFINED").collect();
        assert_eq!(e.len(), 1, "{p:?}");
        assert!(e[0].forceable && e[0].message.ends_with(": nch"), "{:?}", e[0]);
        let m3 = format!(
            "{m}  file:
  - {{file: devices.cdl, match: [x]}}
"
        );
        let p = run(&m3, &t, &[("comp.scs", net3)]);
        assert!(p.iter().any(|x| x.code == "I_ELEMENTS" && !x.is_error()), "{p:?}");
        assert!(!p.iter().any(|x| x.code == "E_UNDEFINED"));
    }

    /// Item 6 by the language at the instance (code review E4, codex-4): a component Spectre has
    /// built in needs no definition when a Spectre statement or a Verilog-A module instantiates
    /// it; a SPICE `X` line names a subcircuit, so a name of a component there is still said.
    #[test]
    fn components_of_the_simulator_by_the_language_at_the_instance() {
        let m = format!("toa: 1\ntype: ckt\ntitle: x\ndependencies:\n  toa: [{I}]\n");
        let undefined = |f: &str, net: &str| -> Vec<String> {
            let t = format!("ifc: {I}\nsubckt: comp\nform: ideal\nfiles:\n  netlist: [{f}]\n");
            run(&m, &t, &[(f, net)]).iter().filter(|x| x.code == "E_UNDEFINED").map(|x| x.message.clone()).collect()
        };
        let u = undefined("comp.scs", "subckt comp (a b d0 d1)\nR1 (a b) resistor r=1\nends comp\n");
        assert!(u.is_empty(), "{u:?}");
        let u = undefined("comp.sp", ".subckt comp a b d0 d1\nX1 a b Resistor\n.ends comp\n");
        assert!(u.len() == 1 && u[0].ends_with(": Resistor"), "{u:?}");
        // a section of SPICE in a Spectre file is SPICE
        let net =
            "simulator lang=spice\n.subckt comp a b d0 d1\nX1 a b capacitor\n.ends comp\nsimulator lang=spectre\n";
        let u = undefined("comp.scs", net);
        assert!(u.len() == 1 && u[0].ends_with(": capacitor"), "{u:?}");
        // Verilog-A instantiates the simulator's components (Verilog-AMS, annex E)
        let net = "`include \"disciplines.vams\"\nmodule comp(a, b, d0, d1);\nelectrical a, b, d0, d1;\nresistor #(.r(1)) r1 (a, b);\nendmodule\n";
        let u = undefined("comp.va", net);
        assert!(u.is_empty(), "{u:?}");
        // by its own table (table E.1): `ipulse` is one, written in any case where nothing is
        // defined by that name (E.2.1); `ccvs` is not (E.3.1), nor is Spectre's `vsource`
        let va = |body: &str| {
            format!("`include \"disciplines.vams\"\nmodule comp(a, b, d0, d1);\nelectrical a, b, d0, d1;\n{body}endmodule\n")
        };
        let u = undefined("comp.va", &va("ipulse #(.val1(1)) i1 (a, b);\nCapacitor #(.c(1)) c1 (a, b);\n"));
        assert!(u.is_empty(), "{u:?}");
        let u = undefined("comp.va", &va("ccvs #(.rm(1)) h1 (a, b);\nvsource #(.dc(1)) v1 (a, b);\n"));
        assert!(u.len() == 1 && u[0].ends_with(": ccvs, vsource"), "{u:?}");
    }

    /// An instance with attributes before it on its line, `(* … *)` (codex-s8): its component or
    /// module is checked as without them.
    #[test]
    fn attributes_before_an_instance() {
        let m = format!("toa: 1\ntype: ckt\ntitle: x\ndependencies:\n  toa: [{I}]\n");
        let undefined = |body: &str| -> Vec<String> {
            let net = format!(
                "`include \"disciplines.vams\"\nmodule comp(a, b, d0, d1);\nelectrical a, b, d0, d1;\n{body}endmodule\n"
            );
            let t = format!("ifc: {I}\nsubckt: comp\nform: ideal\nfiles:\n  netlist: [comp.va]\n");
            run(&m, &t, &[("comp.va", &net)])
                .iter()
                .filter(|x| x.code == "E_UNDEFINED")
                .map(|x| x.message.clone())
                .collect()
        };
        let u = undefined("(* src = \"a\" *) resistor #(.r(1)) r1 (a, b);\n(*keep*) (* x *) Capacitor c1 (a, b);\n");
        assert!(u.is_empty(), "{u:?}");
        let u = undefined("(* src = \"a\" *) vsource #(.dc(1)) v1 (a, b);\n");
        assert!(u.len() == 1 && u[0].ends_with(": vsource"), "{u:?}");
        let u = undefined("(* integer x = 1; *) stage s1 (a, b);\n(*keep*)stage2 s2 (a, b);\n");
        assert!(u.len() == 1 && u[0].ends_with(": stage, stage2"), "{u:?}");
        // a number with a base, `'h1`, and a string with an escaped quote, both in an attribute
        // and in the parameters, read as Verilog writes them (codex-t5): no quote begins at `'`,
        // and `\"` does not end a string
        for body in [
            "(* mode = 'h1 *) vsource #(.dc(1)) v1 (a, b);\n",
            "(* mode = 4'h1 *) vsource #(.dc(1)) v1 (a, b);\n",
            "(* s = \"a\\\"*)\" *) vsource #(.dc(1)) v1 (a, b);\n",
            "vsource #(.dc('sd3)) v1 (a, b);\n",
            "vsource #(.name(\"x\\\")\")) v1 (a, b);\n",
        ] {
            let u = undefined(body);
            assert!(u.len() == 1 && u[0].ends_with(": vsource"), "{body}: {u:?}");
        }
        let u = undefined("(* mode = 'h1 *) resistor #(.r('d5)) r1 (a, b);\n");
        assert!(u.is_empty(), "{u:?}");
    }
}
