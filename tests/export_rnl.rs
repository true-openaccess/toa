//! RNL libraries are opened where the objects already are.
#[path = "support.rs"]
mod support;

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;
use support::{temp, write};

fn cli(dir: &Path, args: &[&str], code: i32) -> String {
    let out = Command::new(support::bin_dir().join(format!("toa{}", std::env::consts::EXE_SUFFIX)))
        .current_dir(dir)
        .arg("--offline")
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?}: {stdout}\n{stderr}");
    if args.contains(&"--json") {
        let lines: Vec<Value> = stdout.lines().map(|s| serde_json::from_str(s).unwrap()).collect();
        assert_eq!(lines.last().unwrap()["kind"], "result");
        assert_eq!(lines.last().unwrap()["ok"], code == 0);
        if code == 0 {
            assert_eq!(lines[0]["kind"], "export");
        } else {
            assert!(lines.iter().any(|l| l["kind"] == "diag"));
        }
    }
    format!("{stdout}{stderr}")
}

fn read(dir: &Path) -> Value {
    let bytes = fs::read(dir.join("rnl.lib.json")).unwrap();
    assert!(bytes.ends_with(b"\n") && !bytes.contains(&b'\r') && !bytes.contains(&0));
    serde_json::from_slice(&bytes).unwrap()
}

fn draft(root: &Path, n: &str, title: &str, body: &str) {
    let kind = n.split_once('_').unwrap().0;
    let dir = root.join(n);
    write(&dir.join("toa.yaml"), format!("toa: 1\ntype: {kind}\ntitle: {title}\nlicense: MIT\n").as_bytes());
    write(&dir.join(format!("{kind}.yaml")), body.as_bytes());
}
fn circuit(root: &Path, n: &str, sub: &str, interface: &str, uses: &str, net: &str) {
    draft(root, n, sub, &format!("ifc: {interface}\nsubckt: {sub}\nfiles:\n  netlist: [unused.va, main.scs]\n{uses}"));
    write(&root.join(n).join("main.scs"), net.as_bytes());
    write(&root.join(n).join("unused.va"), b"// unused\n");
}

fn plan(root: &Path, n: &str, dut: &str) {
    draft(root,n,n,&format!("configs:\n  basic: {{tbn: tbn_draft-tb, dut: {dut}}}\n  hot: {{options: {{temp: 125}}}}\ntests:\n- [basic, hot]\n"));
}

fn bench(root: &Path) {
    draft(root, "ifc_draft-i", "Interface", "module: cell\n");
    draft(root, "tbn_draft-tb", "Bench", "ifc: ifc_draft-i\nsocket: dut\nfiles:\n  netlist: [tb.scs]\n");
    write(&root.join("tbn_draft-tb/tb.scs"), b"simulator lang=spectre\nI1 (a b) dut\n");
    circuit(root, "ckt_draft-a", "cell", "ifc_draft-i", "", "subckt cell (a b)\nends cell\n");
}

#[test]
fn original_files_aliases_packages_and_entries() {
    let root = temp("rnl-hierarchy");
    let lib = root.join("lib");
    draft(&lib, "ifc_draft-face", "Face", "module: face\n");
    draft(&lib, "ifc_draft-rule", "Rule", "module: rule\n");
    write(&lib.join("ifc_draft-face/symbol.rnl"), b"$FACE = @DEFINE-SYMBOL(box=[0,0,1,1]) { };\n");
    write(
        &lib.join("ifc_draft-rule/symbol.rnl"),
        br#"/* $FAKE = @DEFINE-SYMBOL { }; */
// $FAKE = @DEFINE-SYMBOL { };
# @TEXT("$Z = @DEFINE-SYMBOL { };");
# @SET-SYMBOL $S;
"#,
    );
    circuit(
        &lib,
        "ckt_draft-child",
        "cell",
        "ifc_draft-face",
        "",
        "subckt cell (a b)\nx (a b) nch_mac\nends cell\nsubckt extra (a)\nends extra\n",
    );
    circuit(
        &lib,
        "ckt_draft-mid",
        "mid",
        "ifc_draft-rule",
        "uses:\n  local: ckt_draft-child\n",
        "include \"parts.scs\"\nsubckt mid (a b)\nx (a b) local\ny (a b) inner\nends mid\n",
    );
    write(&lib.join("ckt_draft-mid/parts.scs"), b"subckt inner (a b)\nr (a b) resistor\nm (a b) nfet\nends inner\n");
    circuit(
        &lib,
        "ckt_draft-top",
        "top",
        "ifc_draft-rule",
        "uses:\n  mid: ckt_draft-mid\n",
        "subckt top (a b)\nx (a b) mid\nends top\n",
    );
    let before = files(&lib);
    let dry = cli(&root, &["-C", "lib", "export", "rnl", "--json", "-n", "-o", "out/test.json"], 0);
    assert!(dry.contains("\"dry_run\":true") && dry.contains("common parent"));
    assert!(!lib.join("out").exists());
    cli(&lib, &["export", "rnl"], 0);
    let m = read(&lib);
    assert_eq!(m["format"], 2);
    assert_eq!(m["entries"], json!(["ckt_draft-top"]));
    assert_eq!(m["leaves"], json!(["nch_mac", "nfet"]));
    assert_eq!(m["packageDirs"], json!(["ifc_draft-face", "ifc_draft-rule"]));
    let u = &m["units"];
    assert_eq!(u["ckt_draft-top"]["uses"]["mid"], "ckt_draft-mid");
    assert_eq!(u["ckt_draft-mid"]["uses"]["local"], json!({"unit":"ckt_draft-child","definition":"cell"}));
    assert_eq!(u["ckt_draft-mid"]["definitions"], json!(["mid"]));
    assert!(u["ckt_draft-mid"].get("symbol").is_none());
    assert_eq!(u["ckt_draft-child"]["symbol"], "ifc_draft-face/symbol.rnl");
    assert_eq!(u["ckt_draft-child"]["definitions"], json!(["cell", "extra"]));
    let original = fs::read(lib.join("rnl.lib.json")).unwrap();
    cli(&lib, &["export", "rnl"], 0);
    assert_eq!(original, fs::read(lib.join("rnl.lib.json")).unwrap());
    cli(
        &lib,
        &[
            "--json",
            "--no-workspace",
            "export",
            "rnl",
            "ckt_draft-top",
            "--title",
            "Test library",
            "--entry",
            "mid",
            "--entry",
            "./ckt_draft-child",
            "--leaf",
            "z",
            "--leaf",
            "nfet",
        ],
        0,
    );
    let custom = read(&lib);
    assert_eq!(custom["entries"], json!(["ckt_draft-mid", "ckt_draft-child"]));
    assert_eq!(custom["title"], "Test library");
    assert_eq!(custom["leaves"], json!(["nch_mac", "nfet", "z"]));
    fs::remove_file(lib.join("rnl.lib.json")).unwrap();
    assert_eq!(files(&lib), before);
}

fn files(dir: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    for item in fs::read_dir(dir).unwrap() {
        let p = item.unwrap().path();
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.insert(p.clone(), fs::read(p).unwrap());
        }
    }
    out
}

#[test]
fn a_shared_bench_bound_per_plan() {
    let root = temp("rnl-plans");
    bench(&root);
    cli(&root, &["export", "rnl"], 0);
    let first = read(&root);
    assert_eq!(first["entries"], json!(["ckt_draft-a", "tbn_draft-tb"]));
    assert_eq!(first["units"]["tbn_draft-tb"]["uses"]["dut"]["unit"], "ckt_draft-a");
    circuit(&root, "ckt_draft-b", "cell", "ifc_draft-i", "", "subckt cell (a b)\nends cell\n");
    let unbound = cli(&root, &["export", "rnl", "--json"], 0);
    assert!(unbound.contains("no unique DUT"));
    assert_eq!(read(&root)["leaves"], json!(["dut"]));
    plan(&root, "tpl_draft-one", "ckt_draft-a");
    cli(&root, &["export", "rnl"], 0);
    assert_eq!(read(&root)["units"]["tbn_draft-tb"]["uses"]["dut"]["unit"], "ckt_draft-a");
    plan(&root, "tpl_draft-two", "ckt_draft-b");
    cli(&root, &["export", "rnl"], 0);
    let m = read(&root);
    assert_eq!(m["entries"].as_array().unwrap().len(), 4);
    for c in ["a", "b"] {
        let alias = format!("tbn_draft-tb@ckt_draft-{c}");
        let unit = &m["units"][&alias];
        assert_eq!(unit["dir"], "tbn_draft-tb");
        assert_eq!(unit["entry"], "tb.scs");
        assert!(unit.get("symbol").is_none());
        assert_eq!(unit["uses"]["dut"]["unit"], format!("ckt_draft-{c}"));
    }
    cli(&root, &["export", "rnl", "--entry", "tpl_draft-two"], 0);
    assert_eq!(read(&root)["entries"], json!(["tbn_draft-tb@ckt_draft-b"]));
    cli(&root, &["export", "rnl", "tpl_draft-one"], 0);
    let selected = read(&root);
    assert_eq!(selected["entries"], json!(["tbn_draft-tb"]));
    assert_eq!(selected["units"].as_object().unwrap().len(), 2);
}

#[test]
fn failures_leave_the_old_manifest_and_objects_intact() {
    let root = temp("rnl-errors");
    cli(&root, &["export"], 2);
    cli(&root, &["export", "other"], 2);
    cli(&root, &["export", "rnl", "-o", "."], 2);
    cli(&root, &["export", "rnl", "--json"], 1);
    assert!(cli(&root, &["export", "rnl", "-h"], 0).contains("export rnl"));
    cli(&root, &["export", "rnl", "-V"], 0);
    let ckt = |n: &str, child: &str| {
        circuit(&root, n, "cell", "ifc_draft-i", &format!("uses:\n  cell: {child}\n"), "subckt cell (a b)\nends cell\n")
    };
    ckt("ckt_draft-a", "ckt_draft-b");
    ckt("ckt_draft-b", "ckt_draft-a");
    write(&root.join("rnl.lib.json"), b"old\n");
    let msg = cli(&root, &["export", "rnl", "--json"], 1);
    assert!(msg.contains("ckt_draft-a -> ckt_draft-b -> ckt_draft-a"), "{msg}");
    write(&root.join("ckt_draft-a/main.scs"), b"include \"inside.scs\"\n");
    write(&root.join("ckt_draft-a/inside.scs"), b"subckt cell (a b)\nends cell\n");
    assert!(cli(&root, &["export", "rnl"], 1).contains("subckt cell"));
    assert_eq!(fs::read(root.join("rnl.lib.json")).unwrap(), b"old\n");
    fs::rename(root.join("ckt_draft-a"), root.join(".hidden")).unwrap();
    cli(&root, &["export", "rnl", ".hidden"], 1);
    cli(&root, &["export", "rnl", "-o", "ckt_draft-b/other.json"], 1);
    assert!(!root.join("ckt_draft-b/other.json").exists());
    cli(&root, &["export", "rnl", "--entry", "absent"], 1);
}

#[test]
fn two_local_libraries_with_the_same_draft_names() {
    let root = temp("rnl-libraries");
    for dir in ["one", "two"] {
        bench(&root.join(dir));
    }
    cli(&root, &["export", "rnl"], 0);
    let m = read(&root);
    for dir in ["one", "two"] {
        let id = format!("{dir}/tbn_draft-tb");
        assert_eq!(m["units"][id]["uses"]["dut"]["unit"], format!("{dir}/ckt_draft-a"));
    }
    cli(&root, &["export", "rnl", "--entry", "ckt_draft-a"], 1);
}

#[test]
fn examples_by_directory_list_and_workspace_name() {
    let root = temp("rnl-examples");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    // The test checkout and the system temporary directory may be on different drives.
    let examples = root.join("examples");
    for (path, bytes) in files(&source) {
        write(&examples.join(path.strip_prefix(&source).unwrap()), &bytes);
    }
    let here = examples.to_str().unwrap();
    cli(&root, &["export", "rnl", here], 0);
    let m = read(&root);
    let units = m["units"].as_object().unwrap();
    assert_eq!(units.len(), 6);
    let same: Vec<_> = units.values().filter(|v| v["definitions"] == json!(["strongarm_comp"])).collect();
    assert!(same.len() >= 2);
    assert!(same.iter().any(|u| u["label"] != same[0]["label"]));
    let official = examples.join("official");
    let frozen = fs::read_dir(&official)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.is_dir() && path.file_name().unwrap().to_string_lossy().starts_with("lib_"))
        .unwrap();
    cli(&root, &["export", "rnl", frozen.to_str().unwrap(), "--entry", "strongarm-comp/offset.g1"], 0);
    let selected = read(&root);
    assert_eq!(selected["units"].as_object().unwrap().len(), 2);
    assert_eq!(selected["entries"].as_array().unwrap().len(), 1);
    assert!(selected["entries"][0].as_str().unwrap().starts_with("tbn_"));
    let lee = examples.join("lee");
    let list = lee.join("library.source.jsonl");
    cli(&root, &["export", "rnl", list.to_str().unwrap()], 0);
    let m = read(&root);
    let id = m["entries"][0].as_str().unwrap();
    assert_eq!(m["units"][id]["definitions"], json!(["dyn_latch_cmp"]));
    cli(&root, &["--no-workspace", "-w", lee.to_str().unwrap(), "export", "rnl", id, id], 0);
    assert_eq!(read(&root)["entries"], json!([id]));
}

#[test]
fn spice_models_and_case_and_spectre_escapes() {
    let root = temp("rnl-dialects");
    draft(&root, "ckt_draft-amp", "Amp", "subckt: Amp\nfiles:\n  netlist: [amp.sp]\n");
    write(&root.join("ckt_draft-amp/amp.sp"),b"* Amp\n.subckt Amp a b\n.model Local nmos\nM0 a b 0 0 LOCAL\nM1 a b 0 0 nfet\nX0 a b ext_cell\nR1 a b 1k\n.ends Amp\n");
    circuit(
        &root,
        "ckt_draft-top",
        "top",
        "ifc_draft-i",
        "uses:\n  a-b: ckt_draft-amp\n",
        "subckt top (a b)\nx (a b) a\\-b\nends top\n",
    );
    cli(&root, &["export", "rnl"], 0);
    let m = read(&root);
    assert_eq!(m["leaves"], json!(["ext_cell", "nfet"]));
    assert_eq!(m["units"]["ckt_draft-top"]["uses"]["a-b"]["definition"], "Amp");
    assert_eq!(m["units"]["ckt_draft-amp"]["definitions"], json!(["Amp"]));
}

#[test]
fn only_the_marked_implementation_is_inferred() {
    let root = temp("rnl-latest");
    let lib = root.join("lib");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/official-chen");
    let mut list = String::from("{\"toa\":\"source/2\"}\n");
    let mut chosen = String::new();
    for line in fs::read_to_string(source.join("library.source.jsonl")).unwrap().lines().skip(1) {
        let mut row: Value = serde_json::from_str(line).unwrap();
        let Some(n) = row["object"].as_str().map(str::to_owned) else { continue };
        if !n.starts_with("ckt_") && !n.starts_with("ifc_") && !n.starts_with("tbn_") {
            continue;
        }
        for (path, bytes) in files(&source.join(&n)) {
            write(&lib.join(path.strip_prefix(&source).unwrap()), &bytes);
        }
        if n.starts_with("ckt_") {
            if chosen.is_empty() {
                chosen = n;
            } else {
                row.as_object_mut().unwrap().remove("latest");
            }
        }
        list.push_str(&row.to_string());
        list.push('\n');
    }
    write(&lib.join("library.source.jsonl"), list.as_bytes());
    cli(&root, &["export", "rnl", "lib"], 0);
    let m = read(&root);
    let (_, bench) = m["units"].as_object().unwrap().iter().find(|(id, _)| id.starts_with("tbn_")).unwrap();
    assert_eq!(bench["uses"]["strongarm_comp"], json!({"unit":chosen,"definition":"strongarm_comp"}));
}

#[test]
fn shared_include_and_verilog_only_child() {
    let root = temp("rnl-includes");
    draft(&root, "ckt_draft-va", "VA", "subckt: device\nfiles:\n  netlist: [device.va]\n");
    write(&root.join("ckt_draft-va/device.va"), b"module device(a); endmodule\n");
    circuit(
        &root,
        "ckt_draft-p",
        "parent",
        "ifc_draft-i",
        "uses:\n  device: ckt_draft-va\n",
        "include \"shared.scs\"\nsubckt parent (a)\nx (a) device\ny (a) local_model\nends parent\n",
    );
    write(&root.join("models/shared.scs"), b"model local_model diode\n");
    let output = cli(&root, &["export", "rnl", "--json"], 0);
    assert!(output.contains("Verilog"));
    let m = read(&root);
    assert_eq!(m["searchPaths"], json!(["models"]));
    assert_eq!(m["leaves"], json!(["device"]));
    assert_eq!(m["units"].as_object().unwrap().len(), 1);
    fs::hard_link(root.join("models/shared.scs"), root.join("other.scs")).unwrap();
    cli(&root, &["export", "rnl", "-n"], 1);
}
