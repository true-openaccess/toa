//! Assembling a run, step by step (see the module's documentation).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use serde_json::Value as J;
use toa_core::manifest::{Node, Style, Value};
use toa_core::object::{self, FileItem};
use toa_core::{name, Problem};
use toa_types::netlist::{self, Lang};
use toa_types::places::{self, Body};
use toa_types::Pin;

use super::{
    bodies_of, check_only_of, match_file, netlist_list, objects_of, quoted, reached, reserve, rewrites,
    safe_netlist_token, scalar, shown, stop, type_checked, unsafe_path, unsafe_paths, unsafe_value, walk,
    wrapper_ports, Assembled, Files, Found, Hashes, Input, LocalFiles, Naming, Objects, Options, Owner, Rep, Rewritten,
    Scalar, UsedFile, UsedModel, MC_STATEMENT, TOO_MANY_PORTS,
};

/// Assemble a run (see the module's documentation): its steps one after another, each stopping
/// the run with what it found.
pub fn assemble(
    input: &Input,
    owner: &Owner,
    objects: &mut dyn Objects,
    map: Option<&LocalFiles>,
    hashes: &mut Hashes,
    opts: &Options,
) -> Result<Assembled, Vec<Problem>> {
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
    // the circuits of the tree: the one tested first, then by object name
    let mut circuits: Vec<String> = dut_tree.iter().filter(|n| name::prefix_of(n) == Some("ckt")).cloned().collect();
    circuits.sort_by(|a, b| (a != &dut.name, &tree[a].hashed).cmp(&(b != &dut.name, &tree[b].hashed)));
    circuits.dedup();

    let (first, lang, results) = language_of(input, &tbn)?;
    input_written_safely(input)?;
    let c = conditions_of(input, &tbn)?;
    let files = run_files(&tree, &circuits, &tbn, lang, &c)?;

    let (bodies, defined) = bodies_of(&files)?;
    // 5. the run's names
    let socket_low = c.socket.to_ascii_lowercase();
    let naming = Naming::of(&tree, &defined, &circuits, Some(&socket_low))?;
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

    let first_text = files[&tbn.name].iter().find(|(p, _)| *p == first).map(|(_, t)| t.clone()).unwrap_or_default();
    let step = Step {
        input,
        tree: &tree,
        circuits: &circuits,
        tbn: &tbn,
        dut: &dut,
        first: &first,
        first_text: &first_text,
        lang,
        c: &c,
        files: &files,
    };
    let probes = probes_of(&step, &bodies, &defined, &naming, &dut_low)?;
    let (ports, n_ports) = wrapper_ports_of(&tree, &tbn, &dut, &adp)?;
    let (models, file_items, mut mapped) = local_models(input, owner, map, hashes)?;
    let check_only = check_only_of(&tree, map, hashes, &mut mapped, &mut notices);

    // 5 and 7: what changes in each file
    let tbn_key = (tbn.name.clone(), first.clone());
    let mut extra: Vec<Rep> = probes.reps_first;
    monte_carlo(&step, opts, &probes.sockets, &mut extra)?;
    let mut rw = rewrites(&tree, &files, &defined, &naming, vec![(tbn_key, extra)]);
    // moved out, never copied: the top file needs only where each file is (codex-15)
    let renamed = std::mem::take(&mut rw.renamed);
    let written = std::mem::take(&mut rw.written);
    let (top_name, top) = top_file(&step, &models, &rw, &ports, n_ports, &dut_subckt, opts)?;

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
    let rewritten: Vec<String> = written.iter().map(|(p, _)| p.clone()).collect();
    let mut out_files = vec![(top_name.to_string(), top)];
    out_files.extend(written);
    Ok(Assembled {
        dir: opts.out.clone(),
        top: top_name.to_string(),
        lang,
        tbn: tbn.clone(),
        dut: dut.clone(),
        adp: adp.clone(),
        circuits: circuits.iter().map(|n| (n.clone(), tree[n].hashed.clone())).collect(),
        results,
        probes: probes.full,
        nets: input.probes.clone(),
        parameters: c.parameters,
        options: c.options,
        models,
        statistics: input.statistics.clone(),
        sockets: probes.sockets,
        file_items,
        renamed,
        rewritten,
        notices,
        files: used,
        check_only,
        objects: objects_of(&tree),
        written: out_files,
    })
}

/// Make the problem that stops a run of one message.
fn one(m: String) -> Vec<Problem> {
    vec![stop("E_RUN", "", m)]
}

/// Step 2 of [`assemble`]: the language of the run and its results, from the testbench's first
/// netlist, and the languages of the models. The first netlist, the language and the results.
fn language_of(input: &Input, tbn: &Found) -> Result<(String, Lang, String), Vec<Problem>> {
    let mut problems = Vec::new();
    let tbn_files = netlist_list(tbn);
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
    if problems.is_empty() {
        Ok((first, lang, results))
    } else {
        Err(problems)
    }
}

/// What [`assemble`] writes into the netlist as it is given: one line, no control character, so
/// that no value can start a statement of its own (7.6, chapter 11).
fn input_written_safely(input: &Input) -> Result<(), Vec<Problem>> {
    let mut problems = Vec::new();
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
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// What step 3 of [`assemble`] makes of the input against the testbench: its socket and probes,
/// the parameters and options it declares, and their values with its defaults in them.
struct Conditions {
    socket: String,
    probe_names: Vec<String>,
    declared_parameters: Vec<String>,
    declared_options: Vec<String>,
    parameters: BTreeMap<String, Scalar>,
    options: BTreeMap<String, Scalar>,
}

/// Step 3 of [`assemble`]: the input against the testbench.
fn conditions_of(input: &Input, tbn: &Found) -> Result<Conditions, Vec<Problem>> {
    let mut problems = Vec::new();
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
    if problems.is_empty() {
        Ok(Conditions {
            socket,
            probe_names,
            declared_parameters: declared("parameters").into_iter().map(|(x, _)| x).collect(),
            declared_options: declared("options").into_iter().map(|(x, _)| x).collect(),
            parameters,
            options,
        })
    } else {
        Err(problems)
    }
}

/// The files of the run, for [`assemble`]: each in a language the run includes, and the testbench
/// declaring none of the parameters and setting none of the options the conditions give (14.3).
fn run_files(
    tree: &BTreeMap<String, Found>,
    circuits: &[String],
    tbn: &Found,
    lang: Lang,
    c: &Conditions,
) -> Result<Files, Vec<Problem>> {
    let mut problems = Vec::new();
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
            if c.parameters.keys().any(|x| same(x)) || c.declared_parameters.iter().any(|x| same(x)) {
                problems.push(stop(
                    "E_RUN_TBN",
                    format!("{}:{p}:{line}", tbn.name),
                    format!("the netlist declares the parameter {k}, which the conditions give"),
                ));
            }
        }
        for (line, k) in netlist::set_options(p, t) {
            if c.declared_options.contains(&k) {
                problems.push(stop(
                    "E_RUN_TBN",
                    format!("{}:{p}:{line}", tbn.name),
                    format!("the netlist sets the option {k}, which the conditions give"),
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(files)
    } else {
        Err(problems)
    }
}

/// What the later steps of [`assemble`] share: the input, the tree and its circuits, the
/// testbench and the circuit tested, the testbench's first netlist and its text, the language,
/// the conditions and the files.
#[derive(Clone, Copy)]
struct Step<'a> {
    input: &'a Input,
    tree: &'a BTreeMap<String, Found>,
    circuits: &'a [String],
    tbn: &'a Found,
    dut: &'a Found,
    first: &'a str,
    first_text: &'a str,
    lang: Lang,
    c: &'a Conditions,
    files: &'a Files,
}

/// What step 6 of [`assemble`] finds: the instances of the socket, the probes as the run names
/// them, and where the first netlist says them.
struct Probes {
    sockets: Vec<String>,
    full: BTreeMap<String, String>,
    reps_first: Vec<Rep>,
}

/// Step 6 of [`assemble`]: the probes, each net found in the circuit tested.
fn probes_of(
    s: &Step,
    bodies: &BTreeMap<(String, String), Body>,
    defined: &BTreeMap<String, Vec<(String, String)>>,
    naming: &Naming,
    dut_low: &str,
) -> Result<Probes, Vec<Problem>> {
    let Step { input, tree, tbn, dut, first, first_text, lang, c, files, .. } = *s;
    let (socket, probe_names) = (&c.socket, &c.probe_names);
    let uses_of = |n: &str| naming.uses_of(n);
    let (wrapper_inst, sep) = if lang == Lang::Spectre { ("toa_dut", ".") } else { ("Xtoa_dut", ".") };
    let mut problems = Vec::new();
    let mut sockets: Vec<String> = Vec::new();
    for (p, t) in &files[&tbn.name] {
        for s in places::stmts(p, t) {
            if let Some((ni, mi, _)) = places::instance(&s) {
                // the module without the `#` of parameters written close (codex-t1)
                if places::master_name(&s, mi).eq_ignore_ascii_case(socket) && !sockets.iter().any(|x| x == s.word(ni))
                {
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
                if places::master_name(s, mi).eq_ignore_ascii_case(socket) && (*p != first || s.depth > 0) {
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
        match places::probe_places(p, t, &sockets, probe_names) {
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
        let mut at = (dut.name.clone(), dut_low.to_string());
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
    let probes = places::probe_places(first, first_text, &sockets, probe_names)
        .map_err(|why| vec![stop("E_RUN_PROBE", format!("{}:{first}", tbn.name), why)])?;
    for (s, e, inst, probe) in probes {
        let Some(net) = input.probes.get(&probe) else { continue };
        let full = format!("{inst}{sep}{wrapper_inst}{sep}{net}");
        probe_full.insert(first_text[s..e].to_string(), full.clone());
        reps_first.push((s, e, full));
    }
    Ok(Probes { sockets, full: probe_full, reps_first })
}

/// The wrapper's ports, for [`assemble`]: the testbench's pins, through the adapter when the
/// module definitions differ; and how many the wrapper has.
fn wrapper_ports_of(
    tree: &BTreeMap<String, Found>,
    tbn: &Found,
    dut: &Found,
    adp: &Option<Found>,
) -> Result<(Vec<String>, u64), Vec<Problem>> {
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
    Ok((ports, n_ports))
}

/// The models and files of this machine a run uses, as [`assemble`] matches them: the models,
/// the file items of the owner they come from, and the files each file name was matched to.
type LocalModels = (Vec<UsedModel>, Vec<FileItem>, BTreeMap<String, BTreeSet<PathBuf>>);

/// Step 4 of [`assemble`]: the files of this machine.
fn local_models(
    input: &Input,
    owner: &Owner,
    map: Option<&LocalFiles>,
    hashes: &mut Hashes,
) -> Result<LocalModels, Vec<Problem>> {
    let mut problems = Vec::new();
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
    if problems.is_empty() {
        Ok((models, file_items, mapped))
    } else {
        Err(problems)
    }
}

/// The Monte Carlo statement around the analyses (Annex D.2), for [`assemble`]: put in what
/// changes in the first netlist, when the input asks for statistics.
fn monte_carlo(s: &Step, opts: &Options, sockets: &[String], extra: &mut Vec<Rep>) -> Result<(), Vec<Problem>> {
    let Step { input, tbn, first, first_text, files, .. } = *s;
    if let Some(st) = &input.statistics {
        for (name, netlists) in files {
            for (path, text) in netlists {
                if (name != &tbn.name || path != first) && places::has_analysis(path, text) {
                    return Err(one(format!(
                        "the analysis in {name}:{path} is outside the testbench's first netlist {first} (Annex D.2)"
                    )));
                }
            }
        }
        let (s, e) = places::analyses_span(first, first_text).ok_or_else(|| {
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
            let _ = write!(head, " dut=[{}]", sockets.join(" "));
        }
        head.push_str(" {\n");
        extra.push((s, s, head));
        extra.push((e, e, "\n}".into()));
    }
    Ok(())
}

/// The top file of a run and its name, for [`assemble`] (Annex D).
fn top_file(
    s: &Step,
    models: &[UsedModel],
    rw: &Rewritten,
    ports: &[String],
    n_ports: u64,
    dut_subckt: &str,
    opts: &Options,
) -> Result<(&'static str, String), Vec<Problem>> {
    let Step { tree, circuits, tbn, dut, first, lang, c, .. } = *s;
    let (socket, parameters, options) = (&c.socket, &c.parameters, &c.options);
    let wrapper_inst = if lang == Lang::Spectre { "toa_dut" } else { "Xtoa_dut" };
    // the top file (Annex D): every file by its full path, a rewritten copy by the one it has in
    // the run directory, as files not rewritten by theirs in the object directories
    let run_abs = std::path::absolute(&opts.out).unwrap_or_else(|_| opts.out.clone());
    let path_of = |n: &str, p: &str| {
        let at = rw.path_of(tree, n, p);
        if rw.rewrite.contains(&(n.to_string(), p.to_string())) {
            shown(&run_abs.join(&at))
        } else {
            at
        }
    };
    // every path written into the top file, the run directory's own too, checked as it is
    // quoted: one that cannot be written stops the run (7.6)
    let mut bad = rw.bad.clone();
    let mut quoted = |p: &str| {
        if unsafe_path(p) {
            bad.push(p.to_string());
        }
        quoted(p)
    };
    let mut top = String::new();
    let spice_in_spectre = |p: &str| lang == Lang::Spectre && netlist::lang(p) == Lang::Spice && opts.lang_switch;
    let spectre = lang == Lang::Spectre;
    if spectre {
        top.push_str("simulator lang=spectre\n");
    } else {
        let _ = writeln!(top, "* toa: {} on {}", tbn.hashed, dut.hashed);
    }
    for m in models {
        // by its absolute path, as every path of the entry file (7.6)
        let p = shown(&std::path::absolute(&m.path).unwrap_or_else(|_| m.path.clone()));
        // a model of Verilog-A is included as Verilog-A (Annex D.1, D.2)
        if netlist::lang(&m.file) == Lang::VerilogA {
            let _ = writeln!(top, "ahdl_include {}", quoted(&p));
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
            let _ = writeln!(top, "simulator lang=spice\n{spice}simulator lang=spectre");
        } else {
            top.push_str(&line);
        }
    }
    for n in circuits {
        for p in netlist_list(&tree[n]) {
            let at = quoted(&path_of(n, &p));
            match (spectre, netlist::lang(&p)) {
                (true, Lang::VerilogA) => {
                    let _ = writeln!(top, "ahdl_include {at}");
                }
                (true, _) if spice_in_spectre(&p) => {
                    let _ = writeln!(top, "simulator lang=spice\n.include {at}\nsimulator lang=spectre");
                }
                (true, _) => {
                    let _ = writeln!(top, "include {at}");
                }
                (false, _) => {
                    let _ = writeln!(top, ".include {at}");
                }
            }
        }
    }
    let joined = ports.join(" ");
    let all_ports: Vec<String> = (1..=n_ports).map(|i| format!("p{i}")).collect();
    if spectre {
        let _ = write!(
            top,
            "subckt {socket} ({})\n{wrapper_inst} ({joined}) {dut_subckt}\nends {socket}\n",
            all_ports.join(" ")
        );
        let _ = writeln!(top, "include {}", quoted(&path_of(&tbn.name, first)));
        if !parameters.is_empty() {
            let ps: Vec<String> = parameters.iter().map(|(k, v)| format!("{k}={}", v.netlist)).collect();
            let _ = writeln!(top, "parameters {}", ps.join(" "));
        }
        if !options.is_empty() {
            let os: Vec<String> = options.iter().map(|(k, v)| format!("{k}={}", v.netlist)).collect();
            let _ = writeln!(top, "toaConditions options {}", os.join(" "));
        }
    } else {
        let _ = writeln!(top, ".subckt {socket} {}\n{wrapper_inst} {joined} {dut_subckt}\n.ends", all_ports.join(" "));
        let _ = writeln!(top, ".include {}", quoted(&path_of(&tbn.name, first)));
        if !parameters.is_empty() {
            let ps: Vec<String> = parameters.iter().map(|(k, v)| format!("{k}={}", v.netlist)).collect();
            let _ = writeln!(top, ".param {}", ps.join(" "));
        }
        if let Some(t) = options.get("temp") {
            let _ = writeln!(top, ".temp {}", t.netlist);
        }
        let os: Vec<String> =
            options.iter().filter(|(k, _)| *k != "temp").map(|(k, v)| format!("{k}={}", v.netlist)).collect();
        if !os.is_empty() {
            let _ = writeln!(top, ".options {}", os.join(" "));
        }
        top.push_str(".end\n");
    }
    if !bad.is_empty() {
        return Err(unsafe_paths(&bad));
    }
    let top_name = if spectre { "input.scs" } else { "input.sp" };
    Ok((top_name, top))
}
