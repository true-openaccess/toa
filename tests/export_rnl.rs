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
    let bytes = fs::read(dir.join("library.rnl.json")).unwrap();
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
    write(&lib.join("ifc_draft-face/symbol.rnl"), b"@RNL(type=\"header\") { @PACKAGE(name=\"face\", version=\"1.0\") }\n@RNL { $FACE = @DEFINE-SYMBOL(box=[-1,-1,1,1]) { (-1,0) @PIN(terminal=\"a\",direction=\"left\"); (1,0) @PIN(terminal=\"b\",direction=\"right\") } }\n");
    write(
        &lib.join("ifc_draft-rule/symbol.rnl"),
        br#"@RNL(type="header") { @PACKAGE(name="rule", version="1.0") }
/* $FAKE = @DEFINE-SYMBOL { }; */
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
    assert_eq!(m["format"], 3);
    assert_eq!(m["kind"], "library");
    assert_eq!(m["config"]["autoInclude"], false);
    assert!(m.get("units").is_none());
    assert_eq!(m["entries"], json!(["ckt_draft-top/main.scs"]));
    assert_eq!(m["leaves"], json!(["nch_mac", "nfet"]));
    assert_eq!(
        m["paths"],
        json!([{"path":"ifc_draft-face","for":["package"]},{"path":"ifc_draft-rule","for":["package"]}])
    );
    let u = &m["files"];
    let mid = &u["ckt_draft-mid/main.scs"];
    assert_eq!(u["ckt_draft-top/main.scs"]["redirects"]["subckt"]["mid"]["to"], "ckt_draft-mid/main.scs");
    assert_eq!(mid["redirects"]["subckt"]["local"], json!({"to":"ckt_draft-child/main.scs","definition":"cell"}));
    assert_eq!(mid["definitions"], json!(["mid"]));
    assert_eq!(u["ckt_draft-mid/parts.scs"]["definitions"], json!(["inner"]));
    assert!(mid.get("symbol").is_none());
    assert_eq!(u["ifc_draft-rule/symbol.rnl"]["format"], "rnl");
    assert_eq!(u["ckt_draft-child/main.scs"]["symbol"], "ifc_draft-face/symbol.rnl");
    assert_eq!(u["ckt_draft-child/main.scs"]["definitions"], json!(["cell", "extra"]));
    let original = fs::read(lib.join("library.rnl.json")).unwrap();
    cli(&lib, &["export", "rnl"], 0);
    assert_eq!(original, fs::read(lib.join("library.rnl.json")).unwrap());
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
    assert_eq!(custom["entries"], json!(["ckt_draft-mid/main.scs", "ckt_draft-child/main.scs"]));
    assert_eq!(custom["name"], "Test library");
    assert_eq!(custom["leaves"], json!(["nch_mac", "nfet", "z"]));
    fs::remove_file(lib.join("library.rnl.json")).unwrap();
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
    assert_eq!(first["entries"], json!(["ckt_draft-a/main.scs", "tbn_draft-tb/tb.scs"]));
    assert_eq!(first["files"]["tbn_draft-tb/tb.scs"]["redirects"]["subckt"]["dut"]["to"], "ckt_draft-a/main.scs");
    circuit(&root, "ckt_draft-b", "cell", "ifc_draft-i", "", "subckt cell (a b)\nends cell\n");
    let unbound = cli(&root, &["export", "rnl", "--json"], 0);
    assert!(unbound.contains("no unique DUT"));
    assert_eq!(read(&root)["leaves"], json!(["dut"]));
    plan(&root, "tpl_draft-one", "ckt_draft-a");
    cli(&root, &["export", "rnl"], 0);
    assert_eq!(read(&root)["files"]["tbn_draft-tb/tb.scs"]["redirects"]["subckt"]["dut"]["to"], "ckt_draft-a/main.scs");
    write(&root.join("tbn_draft-tb/tb.scs"), b"include \"dir/level.scs\"\n");
    write(&root.join("tbn_draft-tb/dir/level.scs"), b"include \"call.scs\"\n");
    write(&root.join("tbn_draft-tb/dir/call.scs"), b"I1 (a b) dut\n");
    plan(&root, "tpl_draft-two", "ckt_draft-b");
    cli(&root, &["export", "rnl"], 0);
    let m = read(&root);
    assert_eq!(m["entries"].as_array().unwrap().len(), 4);
    for c in ["a", "b"] {
        let alias = format!("tbn_draft-tb@ckt_draft-{c}");
        let unit = &m["files"][format!("{alias}/tb.scs")];
        assert_eq!(unit["src"], "tbn_draft-tb/tb.scs");
        assert_eq!(unit["redirects"]["include"]["dir/level.scs"], format!("{alias}/dir/level.scs"));
        assert!(unit.get("symbol").is_none());
        let middle = &m["files"][format!("{alias}/dir/level.scs")];
        assert_eq!(middle["redirects"]["include"]["call.scs"], format!("{alias}/dir/call.scs"));
        let call = &m["files"][format!("{alias}/dir/call.scs")];
        assert_eq!(call["src"], "tbn_draft-tb/dir/call.scs");
        assert_eq!(
            call["redirects"]["subckt"]["dut"],
            json!({"to":format!("ckt_draft-{c}/main.scs"),"definition":"cell"})
        );
    }
    cli(&root, &["export", "rnl", "--entry", "tpl_draft-two"], 0);
    assert_eq!(read(&root)["entries"], json!(["tbn_draft-tb@ckt_draft-b/tb.scs"]));
    cli(&root, &["export", "rnl", "tpl_draft-one"], 0);
    let selected = read(&root);
    assert_eq!(selected["entries"], json!(["tbn_draft-tb/tb.scs"]));
    assert_eq!(selected["files"].as_object().unwrap().values().filter(|f| f.get("label").is_some()).count(), 2);
}

#[test]
fn failures_leave_the_old_manifest_and_objects_intact() {
    let root = temp("rnl-errors");
    cli(&root, &["export"], 2);
    cli(&root, &["export", "rnl", "--format", "2"], 2);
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
    write(&root.join("library.rnl.json"), b"old\n");
    let msg = cli(&root, &["export", "rnl", "--json"], 1);
    assert!(msg.contains("ckt_draft-a -> ckt_draft-b -> ckt_draft-a"), "{msg}");
    write(&root.join("ckt_draft-a/main.scs"), b"include \"inside.scs\"\n");
    write(&root.join("ckt_draft-a/inside.scs"), b"subckt cell (a b)\nends cell\n");
    assert!(cli(&root, &["export", "rnl"], 1).contains("subckt cell"));
    assert_eq!(fs::read(root.join("library.rnl.json")).unwrap(), b"old\n");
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
        let id = format!("{dir}/tbn_draft-tb/tb.scs");
        assert_eq!(m["files"][id]["redirects"]["subckt"]["dut"]["to"], format!("{dir}/ckt_draft-a/main.scs"));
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
    let units = m["files"].as_object().unwrap();
    assert_eq!(units.values().filter(|f| f.get("label").is_some()).count(), 6);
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
    assert_eq!(selected["files"].as_object().unwrap().values().filter(|f| f.get("label").is_some()).count(), 2);
    assert_eq!(selected["entries"].as_array().unwrap().len(), 1);
    assert!(selected["entries"][0].as_str().unwrap().starts_with("tbn_"));
    let lee = examples.join("lee");
    let list = lee.join("library.source.jsonl");
    cli(&root, &["export", "rnl", list.to_str().unwrap()], 0);
    let m = read(&root);
    let id = m["entries"][0].as_str().unwrap();
    assert_eq!(m["files"][id]["definitions"], json!(["dyn_latch_cmp"]));
    cli(
        &root,
        &[
            "--no-workspace",
            "-w",
            lee.to_str().unwrap(),
            "export",
            "rnl",
            id.split_once('/').unwrap().0,
            id.split_once('/').unwrap().0,
        ],
        0,
    );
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
    assert_eq!(m["files"]["ckt_draft-top/main.scs"]["redirects"]["subckt"]["a-b"]["definition"], "Amp");
    assert_eq!(m["files"]["ckt_draft-amp/amp.sp"]["definitions"], json!(["Amp"]));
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
    let (_, bench) = m["files"].as_object().unwrap().iter().find(|(id, _)| id.starts_with("tbn_")).unwrap();
    let rule = &bench["redirects"]["subckt"]["strongarm_comp"];
    assert_eq!(rule["definition"], "strongarm_comp");
    assert!(rule["to"].as_str().unwrap().starts_with(&format!("{chosen}/")));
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
    assert_eq!(m["paths"], json!([{"path":"models","for":["include"]}]));
    assert_eq!(m["leaves"], json!(["device"]));
    assert_eq!(m["files"].as_object().unwrap().len(), 2);
    let key = m["files"]["ckt_draft-p/main.scs"]["redirects"]["include"]["shared.scs"].as_str().unwrap();
    assert_eq!(m["files"][key]["src"], "models/shared.scs");
    cli(&root, &["export", "rnl", "-o", "models/shared.scs"], 1);
    fs::hard_link(root.join("models/shared.scs"), root.join("other.scs")).unwrap();
    cli(&root, &["export", "rnl", "-n"], 1);
}

#[test]
fn rejects_duplicate_definitions_ambiguous_bindings_and_recursive_includes() {
    let root = temp("rnl-conflicts");
    bench(&root);
    let main = root.join("ckt_draft-a/main.scs");
    write(&main, b"subckt cell (a b)\nends cell\nsubckt cell (x y)\nends cell\n");
    assert!(cli(&root, &["export", "rnl"], 1).contains("duplicate definition"));
    write(&main, b"include \"more.scs\"\nsubckt cell (a b)\nends cell\n");
    write(&root.join("ckt_draft-a/more.scs"), b"include \"main.scs\"\n");
    assert!(cli(&root, &["export", "rnl"], 1).contains("include cycle"));
    write(&root.join("ckt_draft-a/more.scs"), b"// ok\n");
    circuit(
        &root,
        "ckt_draft-top",
        "top",
        "ifc_draft-i",
        "uses:\n  Foo: ckt_draft-a\n  foo: ckt_draft-a\n",
        "subckt top (a b)\nx (a b) Foo\ny (a b) foo\nends top\n",
    );
    assert!(cli(&root, &["export", "rnl"], 1).contains("case-colliding"));
}

#[test]
fn named_and_explicit_packages_follow_dependencies() {
    let root = temp("rnl-package");
    bench(&root);
    let symbol = root.join("ifc_draft-i/symbol.rnl");
    write(&symbol, b"// @RNL(type=\"header\") { @PACKAGE(name=\"ignored\") }\n$S = @DEFINE-SYMBOL { };\n");
    assert!(cli(&root, &["export", "rnl"], 1).contains("missing @PACKAGE"));
    write(
        &symbol,
        br#"@RNL(type="header") { @PACKAGE(name="sym",version="1.0") }
@RNL {
  $A = @DEFINE-SYMBOL(box=[-1,-1,1,1]) {
    (-1,0) @PIN(terminal="a",direction="left");
    (1,0) @PIN(terminal="b",direction="right")
  };
  $B = @DEFINE-SYMBOL(box=[-1,-1,1,1]) { (-1,0) @PIN(terminal="x",direction="left") }
}
"#,
    );
    assert!(cli(&root, &["export", "rnl"], 1).contains("ambiguous symbol"));
    write(
        &symbol,
        br#"@RNL(type="header") { @PACKAGE(name="sym",version="1.0") }
@RNL {
  $cell = @DEFINE-SYMBOL(box=[-1,-1,1,1]) {
    (-1,0) @PIN(terminal="a",direction="left");
    (1,0) @PIN(terminal="b",direction="right")
  };
  $B = @DEFINE-SYMBOL(box=[-1,-1,1,1]) { (-1,0) @PIN(terminal="x",direction="left") }
}
"#,
    );
    write(
        &root.join("ckt_draft-a/main.scs"),
        br#"simulator lang=spectre
// @RNL(type="header") { @USE-PACKAGE(name="sym",version="1.0");
// @USE-PACKAGE(name="styles",path="style.rnl") }
subckt cell (a b)
ends cell
"#,
    );
    write(&root.join("ckt_draft-a/style.rnl"),br#"@RNL(type="header") { @PACKAGE(name="styles",version="1.0"); @USE-ALIASES(name="base",version="2.0",path="sub/base.rnl") }
@RNL { $STYLE = @DEFINE-SYMBOL(box=[-1,-1,1,1]) { (-1,0) @PIN(terminal="x",direction="left") } }
"#);
    write(&root.join("ckt_draft-a/sub/base.rnl"), br#"@RNL(type="header") { @PACKAGE(name="base",version="2.0") }"#);
    cli(&root, &["export", "rnl", "--entry", "ckt_draft-a/main.scs"], 0);
    let m = read(&root);
    let file = &m["files"]["ckt_draft-a/main.scs"];
    assert_eq!(file["symbol"], "ifc_draft-i/symbol.rnl");
    assert_eq!(file["redirects"]["package"]["sym"]["versions"]["1.0"], file["symbol"]);
    assert_eq!(file["redirects"]["package"]["styles"]["versions"]["*"], "ckt_draft-a/style.rnl");
    assert_eq!(
        m["files"]["ckt_draft-a/style.rnl"]["redirects"]["package"]["base"]["versions"]["2.0"],
        "ckt_draft-a/sub/base.rnl"
    );
    assert_eq!(m["files"]["ckt_draft-a/sub/base.rnl"]["format"], "rnl");
}

#[test]
fn drafts_do_not_bind_to_another_library() {
    let root = temp("rnl-local-drafts");
    for dir in ["one", "two"] {
        bench(&root.join(dir));
    }
    plan(&root.join("two"), "tpl_draft-plan", "ckt_draft-a");
    fs::rename(root.join("two/ckt_draft-a"), root.join("two/ckt_draft-b")).unwrap();
    assert!(cli(&root, &["export", "rnl"], 1).contains("missing local DUT"));
}

#[test]
fn mixed_include_and_package_protection() {
    let root = temp("rnl-mixed");
    bench(&root);
    write(&root.join("tbn_draft-tb/tb.scs"), b"simulator lang=spectre\ninclude \"stage.inc\"\n");
    write(
        &root.join("models/stage.inc"),
        br#"simulator lang=spectre
// @RNL(type="header") { @USE-ALIASES("name"="p", "path"="p." "rnl",version="01.0") }
I1 (a b) dut
"#,
    );
    let pkg = root.join("models/p.rnl");
    let content = br#"@RNL(type="header") { @PACKAGE(name="p",version="1.1") }"#;
    write(&pkg, content);
    cli(&root, &["export", "rnl"], 0);
    let m = read(&root);
    let stage = &m["files"]["tbn_draft-tb/_shared/stage.inc"];
    assert_eq!(stage["format"], "spectre");
    assert_eq!(stage["redirects"]["subckt"]["dut"]["definition"], "cell");
    let key = stage["redirects"]["package"]["p"]["versions"]["01.0"].as_str().unwrap();
    assert_eq!(m["files"][key]["src"], "models/p.rnl");
    cli(&root, &["export", "rnl", "-o", "models/p.rnl"], 1);
    assert_eq!(fs::read(pkg).unwrap(), content);
}

#[test]
fn spice_title_is_not_a_statement() {
    let root = temp("rnl-title");
    draft(&root, "ckt_draft-a", "Amp", "subckt: cell\nfiles:\n  netlist: [amp.sp]\n");
    for first in [".subckt cell a b", ".include more.sp", "X1 a b dut"] {
        write(&root.join("ckt_draft-a/amp.sp"), format!("{first}\n.subckt cell a b\n.ends cell\n").as_bytes());
        assert!(cli(&root, &["export", "rnl"], 1).contains("title"));
    }
}

#[test]
fn package_versions_and_conflicts_are_scoped() {
    let root = temp("rnl-versions");
    bench(&root);
    let package = |dir: &str, version: &str, extra: &str| {
        draft(&root, dir, dir, "module: demo\n");
        write(&root.join(dir).join("symbol.rnl"),format!("@RNL(type=\"header\") {{ @VERSION(\"0.4\"); @PACKAGE(name=\"demo\",version=\"{version}\") }}\n/* {extra} */\n").as_bytes());
    };
    package("ifc_draft-v1", "1.2", "one");
    package("ifc_draft-v2", "1.10", "two");
    let main = root.join("ckt_draft-a/main.scs");
    let net = |args: &str| {
        write(&main,format!("simulator lang=spectre\n// @RNL(type=\"header\") {{ @USE-ALIASES(name=\"demo\"{args}) }}\nsubckt cell (a b)\nends cell\n").as_bytes())
    };
    for (v, selected) in [("01.02", "v1"), ("1.0", "v1"), ("", "v2")] {
        if v.is_empty() {
            net("")
        } else {
            net(&format!(",version=\"{v}\""))
        }
        cli(&root, &["export", "rnl"], 0);
        let m = read(&root);
        let key = if v.is_empty() { "*" } else { v };
        assert_eq!(
            m["files"]["ckt_draft-a/main.scs"]["redirects"]["package"]["demo"]["versions"][key],
            format!("ifc_draft-{selected}/symbol.rnl")
        );
    }
    package("ifc_draft-v3", "1.010", "other");
    assert!(cli(&root, &["export", "rnl"], 1).contains("ambiguous named package"));
    write(&main, b"simulator lang=spectre\nsubckt cell (a b)\nends cell\n");
    cli(&root, &["export", "rnl"], 0);
    let sym = root.join("ifc_draft-v3/symbol.rnl");
    for body in [
        r#"@RNL(type="header") { @PACKAGE(name="p",version="1") }"#,
        r#"@RNL(type="header") { @PACKAGE(name="p") }"#,
        "@RNL { }\n@RNL(type=\"header\") { @PACKAGE(name=\"p\",version=\"1.0\") }",
        r#"@RNL(type="header") { @PACKAGE(name="p",version="1.0"); @PACKAGE(name="q",version="1.0") }"#,
    ] {
        write(&sym, body.as_bytes());
        cli(&root, &["export", "rnl"], 1);
    }
}
